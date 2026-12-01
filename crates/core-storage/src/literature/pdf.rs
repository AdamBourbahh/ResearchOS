use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    panic::AssertUnwindSafe,
    path::{Path, PathBuf},
    sync::atomic::Ordering,
    time::UNIX_EPOCH,
};

use core_domain::{
    AnchoredHighlight, CiteKey, EntityRef, Highlight, HighlightEdit, HighlightPage, IndexEvent,
    Paper, PaperDetail, PaperImportResult, PdfAsset, PdfMatch, PdfStatus,
};
use core_parse::pdf::{self, MAX_PDF_BYTES};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;

use super::{Literature, disk_key, event, invalid, managed_bib, read_json, save_json, single};
use crate::{Result, StorageError};

const MAX_RANGE: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Stamp {
    pub(super) size: u64,
    pub(super) modified: String,
}

impl Stamp {
    pub(super) fn read(meta: fs::Metadata) -> Result<Self> {
        let modified = meta.modified()?.duration_since(UNIX_EPOCH).map_or_else(
            |error| format!("-{}", error.duration().as_nanos()),
            |time| time.as_nanos().to_string(),
        );
        Ok(Self {
            size: meta.len(),
            modified,
        })
    }
}

#[derive(Debug)]
pub(super) struct OpenPdf {
    file: File,
    path: PathBuf,
    stamp: Stamp,
}

/// `pdf_index.status` written before extraction starts.
const ATTEMPTING: &str = "attempting";
const INTERRUPTED: &str = "PDF text extraction did not finish (the app closed or crashed while \
     reading this file). Replace the file to try again.";
/// Suffix of the `search_docs.ref_id` of a paper's PDF text document.
pub(super) const PDF_DOC_SUFFIX: &str = "#pdf";
/// Stack of the PDF parser thread: lopdf recurses on nested objects.
const PARSER_STACK: usize = 64 * 1024 * 1024;

/// PDF text extractor signature (a seam so tests can inject crashing extractors).
pub(super) type Extractor =
    fn(&Path, &dyn Fn() -> bool) -> std::result::Result<pdf::ExtractedPdf, String>;

/// The production [`Extractor`].
pub(super) fn extract_text(
    path: &Path,
    cancelled: &dyn Fn() -> bool,
) -> std::result::Result<pdf::ExtractedPdf, String> {
    pdf::extract(path, cancelled)
}

/// Run PDF parsing on a dedicated thread with a large stack; a panic becomes an error.
fn isolated<T: Send>(
    work: impl FnOnce() -> std::result::Result<T, String> + Send,
) -> std::result::Result<T, String> {
    std::thread::scope(|scope| {
        let worker = std::thread::Builder::new()
            .name("ros-pdf-parse".into())
            .stack_size(PARSER_STACK)
            .spawn_scoped(scope, || {
                std::panic::catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|panic| {
                    Err(format!(
                        "PDF parser crashed: {}",
                        super::panic_message(panic.as_ref())
                    ))
                })
            })
            .map_err(|err| format!("Unable to start the PDF parser: {err}"))?;
        worker
            .join()
            .unwrap_or_else(|_| Err("PDF parser crashed".into()))
    })
}

/// Outcome of indexing one PDF file, as stored in `pdf_index` / `pdf_pages`.
struct Record {
    digest: String,
    status: &'static str,
    message: Option<String>,
    page_count: Option<u32>,
    pages: Vec<(u32, String)>,
}

impl Record {
    fn failed(digest: String, message: String) -> Self {
        Self {
            digest,
            status: "failed",
            message: Some(message),
            page_count: None,
            pages: Vec::new(),
        }
    }
}

fn fingerprint(file: &mut File) -> Result<String> {
    file.seek(SeekFrom::Start(0))?;
    let mut hash = blake3::Hasher::new();
    let size = std::io::copy(&mut file.take(MAX_PDF_BYTES + 1), &mut hash)?;
    if size > MAX_PDF_BYTES {
        return Err(invalid("PDF exceeds the 100 MiB limit"));
    }
    Ok(hash.finalize().to_hex().to_string())
}

impl Literature {
    fn pdf_path(&self, paper: &Paper) -> Option<PathBuf> {
        let fallback = format!("library/pdf/{}.pdf", disk_key(&paper.cite_key));
        paper
            .pdf_path
            .iter()
            .chain(std::iter::once(&fallback))
            .find_map(|path| {
                let relative = Path::new(path);
                if !relative
                    .components()
                    .all(|component| matches!(component, std::path::Component::Normal(_)))
                    || !relative
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
                {
                    return None;
                }
                self.existing_file(&self.root.join(relative)).ok()
            })
    }

    pub fn paper_detail(&self, key: &CiteKey) -> Result<PaperDetail> {
        let mut paper = self.paper(key)?;
        let Some(path) = self.pdf_path(&paper) else {
            paper.pdf_path = None;
            return Ok(PaperDetail {
                paper,
                pdf_status: PdfStatus::Missing,
                pdf_message: None,
                pdf_revision: None,
            });
        };
        let relative = path
            .strip_prefix(&self.root)
            .map_err(invalid)?
            .to_string_lossy()
            .replace('\\', "/");
        paper.pdf_path = Some(relative.clone());
        let stamp = Stamp::read(fs::metadata(&path)?)?;
        let reader = self.index.reader.lock();
        let row: Option<(String, Option<String>)> = reader.prepare_cached(
            "SELECT status, message FROM pdf_index WHERE cite_key=?1 AND path=?2 AND size=?3 AND mtime_ns=?4",
        )?.query_row(params![key.as_str(), relative, stamp.size as i64, stamp.modified], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        let (pdf_status, pdf_message) = match row {
            Some((status, _)) if status == ATTEMPTING => (PdfStatus::Pending, None),
            Some((status, message)) => (
                match status.as_str() {
                    "indexed" => PdfStatus::Indexed,
                    "noText" => PdfStatus::NoText,
                    _ => PdfStatus::Failed,
                },
                message,
            ),
            None => (PdfStatus::Pending, None),
        };
        let pdf_revision = Some(format!("{}:{}:{}", relative, stamp.modified, stamp.size));
        Ok(PaperDetail {
            paper,
            pdf_status,
            pdf_message,
            pdf_revision,
        })
    }

    pub(super) fn reconcile_pdfs(&self, emit: &dyn Fn(IndexEvent)) -> Result<()> {
        for paper in self.papers()? {
            self.check_active()?;
            let key = &paper.cite_key;
            let Some(path) = self.pdf_path(&paper) else {
                // The pdf_index_ad trigger drops the PDF text search document as well.
                let removed = self
                    .index
                    .writer
                    .lock()
                    .prepare_cached("DELETE FROM pdf_index WHERE cite_key=?1")?
                    .execute([key.as_str()])?;
                if removed > 0 {
                    event(emit, EntityRef::Paper { key: key.clone() });
                }
                continue;
            };
            let relative = path
                .strip_prefix(&self.root)
                .map_err(invalid)?
                .to_string_lossy()
                .replace('\\', "/");
            let stamp = Stamp::read(fs::metadata(&path)?)?;
            let known: Option<String> = self.index.reader.lock().prepare_cached(
                "SELECT status FROM pdf_index WHERE cite_key=?1 AND path=?2 AND size=?3 AND mtime_ns=?4",
            )?.query_row(params![key.as_str(), relative, stamp.size as i64, stamp.modified], |row| row.get(0)).optional()?;
            match known.as_deref() {
                Some(ATTEMPTING) => {
                    // The previous process ended while extracting this exact file.
                    let updated = self
                        .index
                        .writer
                        .lock()
                        .prepare_cached(
                            "UPDATE pdf_index SET status='failed', message=?2
                             WHERE cite_key=?1 AND status='attempting'",
                        )?
                        .execute(params![key.as_str(), INTERRUPTED])?;
                    if updated > 0 {
                        event(emit, EntityRef::Paper { key: key.clone() });
                    }
                    continue;
                }
                Some(_) => continue,
                None => {}
            }
            let digest = File::open(&path)
                .map_err(StorageError::from)
                .and_then(|mut file| fingerprint(&mut file));
            let record = match digest {
                Err(error) => Record::failed(String::new(), error.to_string()),
                Ok(digest) => {
                    // Written first so a crash that takes the process down is recorded
                    // and the same file is not retried at every launch.
                    let marker = Record {
                        digest: digest.clone(),
                        status: ATTEMPTING,
                        message: None,
                        page_count: None,
                        pages: Vec::new(),
                    };
                    if !self.write_pdf_record(key, &path, &relative, &stamp, &marker)? {
                        continue;
                    }
                    let extract = self.extract;
                    let cancelled = || self.cancelled.load(Ordering::Acquire);
                    let outcome = isolated(|| extract(&path, &cancelled));
                    if cancelled() {
                        // Closing the workspace interrupts extraction; that is not a crash.
                        self.index
                            .writer
                            .lock()
                            .prepare_cached(
                                "DELETE FROM pdf_index WHERE cite_key=?1 AND status='attempting'",
                            )?
                            .execute([key.as_str()])?;
                        return self.check_active();
                    }
                    match outcome {
                        Ok(extracted) => Record {
                            digest,
                            status: if extracted.pages.is_empty() {
                                "noText"
                            } else {
                                "indexed"
                            },
                            message: extracted.message,
                            page_count: Some(extracted.page_count),
                            pages: extracted.pages,
                        },
                        Err(message) => Record::failed(digest, message),
                    }
                }
            };
            if !fs::metadata(&path)
                .ok()
                .and_then(|meta| Stamp::read(meta).ok())
                .is_some_and(|now| now == stamp)
            {
                self.request_scan();
                continue;
            }
            if self.write_pdf_record(key, &path, &relative, &stamp, &record)? {
                event(emit, EntityRef::Paper { key: key.clone() });
            }
        }
        Ok(())
    }

    /// Replace the `pdf_index` row of `key` (and its pages and PDF text search document)
    /// when the paper still resolves to `path`. Returns whether it was written.
    fn write_pdf_record(
        &self,
        key: &CiteKey,
        path: &Path,
        relative: &str,
        stamp: &Stamp,
        record: &Record,
    ) -> Result<bool> {
        let mut writer = self.index.writer.lock();
        let tx = writer.transaction()?;
        let Ok(live) = super::paper_from(&tx, key) else {
            return Ok(false);
        };
        if self.pdf_path(&live).as_deref() != Some(path) {
            return Ok(false);
        }
        tx.prepare_cached("DELETE FROM pdf_index WHERE cite_key=?1")?
            .execute([key.as_str()])?;
        tx.prepare_cached(
            "INSERT INTO pdf_index(cite_key, path, size, mtime_ns, fingerprint, status, message, pages)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
        )?
        .execute(params![
            key.as_str(),
            relative,
            stamp.size as i64,
            stamp.modified,
            record.digest,
            record.status,
            record.message,
            record.page_count
        ])?;
        if !record.pages.is_empty() {
            let mut insert = tx.prepare_cached("INSERT INTO pdf_pages VALUES(?1,?2,?3)")?;
            let mut body = String::new();
            for (page, text) in &record.pages {
                insert.execute(params![key.as_str(), page, text])?;
                if !body.is_empty() {
                    body.push('\n');
                }
                body.push_str(text);
            }
            // PDF text is its own search document so .bib edits never re-tokenise it.
            tx.prepare_cached(
                "INSERT INTO search_docs(kind, ref_id, title, body) VALUES ('paper', ?1, '', ?2)
                 ON CONFLICT(kind, ref_id) DO UPDATE SET title = excluded.title, body = excluded.body",
            )?
            .execute(params![format!("{key}{PDF_DOC_SUFFIX}"), body])?;
        }
        tx.commit()?;
        Ok(true)
    }

    pub fn pdf_find(&self, key: &CiteKey, query: &str) -> Result<Vec<PdfMatch>> {
        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            return Ok(Vec::new());
        }
        if needle.len() > 512 {
            return Err(invalid("Search text is too long"));
        }
        if !matches!(self.paper_detail(key)?.pdf_status, PdfStatus::Indexed) {
            return Ok(Vec::new());
        }
        let reader = self.index.reader.lock();
        let mut statement = reader
            .prepare_cached("SELECT page,body FROM pdf_pages WHERE cite_key=?1 ORDER BY page")?;
        let mut rows = statement.query([key.as_str()])?;
        let mut matches = Vec::new();
        while let Some(row) = rows.next()? {
            let body: String = row.get(1)?;
            let lower = body.to_lowercase();
            if let Some(at) = lower.find(&needle) {
                let start = lower[..at].chars().count().saturating_sub(42);
                let snippet = body.chars().skip(start).take(160).collect();
                matches.push(PdfMatch {
                    page: row.get(0)?,
                    snippet,
                });
                if matches.len() == 100 {
                    break;
                }
            }
        }
        Ok(matches)
    }

    pub fn pdf_open(&self, key: &CiteKey) -> Result<PdfAsset> {
        self.check_active()?;
        let paper = self.paper(key)?;
        let path = self
            .pdf_path(&paper)
            .ok_or_else(|| StorageError::NotFound(format!("PDF for @{key}")))?;
        self.open_pdf_handle(path)
    }

    /// Open any workspace PDF (not only library papers) for the reader, by its
    /// workspace-relative path. Resolution follows the file manager's rules.
    pub fn pdf_open_file(&self, rel: &str) -> Result<PdfAsset> {
        self.check_active()?;
        let raw = self.index.raw_file(rel)?;
        if raw.mime != "application/pdf" {
            return Err(invalid(format!("{rel:?} is not a PDF")));
        }
        self.open_pdf_handle(raw.abs)
    }

    fn open_pdf_handle(&self, path: PathBuf) -> Result<PdfAsset> {
        let mut file = File::open(&path)?;
        let stamp = Stamp::read(file.metadata()?)?;
        if stamp.size == 0 {
            return Err(invalid("The PDF is empty"));
        }
        let fingerprint = fingerprint(&mut file)?;
        if Stamp::read(fs::metadata(&path)?)? != stamp {
            return Err(pdf_changed());
        }
        let handle = uuid::Uuid::new_v4().to_string();
        let length = stamp.size;
        let mut handles = self.handles.lock();
        self.check_active()?;
        if handles.len() >= 16 {
            return Err(invalid("Close another PDF before opening this one"));
        }
        handles.insert(handle.clone(), OpenPdf { file, path, stamp });
        Ok(PdfAsset {
            handle,
            fingerprint,
            length,
        })
    }

    pub fn pdf_range(&self, handle: &str, offset: u64, length: u32) -> Result<Vec<u8>> {
        self.check_active()?;
        let mut handles = self.handles.lock();
        let pdf = handles
            .get_mut(handle)
            .ok_or_else(|| StorageError::NotFound("PDF reader is closed".into()))?;
        if length == 0
            || u64::from(length) > MAX_RANGE
            || offset
                .checked_add(u64::from(length))
                .is_none_or(|end| end > pdf.stamp.size)
        {
            return Err(invalid("Requested PDF range is out of bounds"));
        }
        if Stamp::read(fs::metadata(&pdf.path)?)? != pdf.stamp {
            return Err(pdf_changed());
        }
        let mut bytes = vec![0; length as usize];
        pdf.file.seek(SeekFrom::Start(offset))?;
        pdf.file.read_exact(&mut bytes)?;
        if Stamp::read(pdf.file.metadata()?)? != pdf.stamp {
            return Err(pdf_changed());
        }
        Ok(bytes)
    }

    pub fn pdf_close(&self, handle: &str) {
        self.handles.lock().remove(handle);
    }

    pub fn import_pdf(&self, picked: &Path, key: Option<&CiteKey>) -> Result<PaperImportResult> {
        let _guard = self.mutations.lock();
        self.check_ready()?;
        let input = File::open(picked)?;
        let folder = self.folder("library/pdf")?;
        let mut temp = tempfile::Builder::new()
            .prefix(".ros-")
            .tempfile_in(&folder)?;
        let copied = std::io::copy(&mut input.take(MAX_PDF_BYTES + 1), &mut temp)?;
        if copied > MAX_PDF_BYTES {
            return Err(invalid("PDF exceeds the 100 MiB limit"));
        }
        temp.flush()?;
        let temp_path = temp.path().to_path_buf();
        let title = isolated(|| pdf::open(&temp_path).map(|document| pdf::title(&document)))
            .map_err(invalid)?;
        let digest = fingerprint(temp.as_file_mut())?;
        if let Some(key) = key {
            let paper = self.paper(key)?;
            if let Some(existing) = self.pdf_path(&paper) {
                if fingerprint(&mut File::open(existing)?)? == digest {
                    return Ok(single(key.clone(), true));
                }
                return Err(StorageError::Conflict(format!(
                    "@{key} already has a different PDF"
                )));
            }
            self.check_active()?;
            temp.as_file().sync_all()?;
            let destination = folder.join(format!("{}.pdf", disk_key(key)));
            temp.persist_noclobber(destination)
                .map_err(|err| err.error)?;
            self.request_scan();
            return Ok(single(key.clone(), true));
        }
        let existing = self.papers()?;
        for paper in &existing {
            let Some(path) = self.pdf_path(paper) else {
                continue;
            };
            if fs::metadata(&path).is_ok_and(|meta| meta.len() == copied)
                && File::open(path)
                    .ok()
                    .and_then(|mut file| fingerprint(&mut file).ok())
                    .is_some_and(|known| known == digest)
            {
                return Ok(single(paper.cite_key.clone(), true));
            }
        }
        let stem = picked
            .file_stem()
            .and_then(|p| p.to_str())
            .unwrap_or("Paper");
        let candidate: String = stem
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .take(80)
            .collect();
        let key: CiteKey = if candidate.trim_matches('-').is_empty() {
            "paper"
        } else {
            candidate.trim_matches('-')
        }
        .parse()?;
        let mut paper = Paper {
            cite_key: key,
            title: title.unwrap_or_else(|| stem.chars().take(500).collect()),
            authors: Vec::new(),
            year: None,
            venue: None,
            doi: None,
            arxiv_id: None,
            pdf_path: None,
            abstract_text: None,
            tags: Vec::new(),
            added: crate::now_ms(),
        };
        self.assign_key(&mut paper, &existing)?;
        let dest = folder.join(format!("{}.pdf", disk_key(&paper.cite_key)));
        let bib = self
            .folder("library")?
            .join(format!("managed-{}.bib", disk_key(&paper.cite_key)));
        let bib_temp = super::stage(&bib, managed_bib(&paper).as_bytes())?;
        temp.as_file().sync_all()?;
        self.check_active()?;
        temp.persist_noclobber(&dest).map_err(|err| err.error)?;
        if let Err(error) = bib_temp.persist_noclobber(&bib) {
            let _ = fs::remove_file(&dest);
            return Err(error.error.into());
        }
        self.index.apply(std::slice::from_ref(&bib), true)?;
        self.request_scan();
        Ok(single(paper.cite_key, false))
    }

    fn highlight_path(&self, key: &CiteKey) -> PathBuf {
        self.root
            .join("library/highlights")
            .join(format!("{}.json", disk_key(key)))
    }

    pub fn highlights(&self, key: &CiteKey) -> Result<HighlightPage> {
        self.paper(key)?;
        let (revision, input) = self.read_highlights(key)?;
        Ok(HighlightPage {
            revision,
            items: input,
        })
    }

    fn read_highlights(&self, key: &CiteKey) -> Result<(String, Vec<AnchoredHighlight>)> {
        let path = self.highlight_path(key);
        if path.exists() {
            self.existing_file(&path)?;
        }
        let (revision, input): (_, Vec<SavedHighlight>) = read_json(&path)?;
        let items: Vec<_> = input
            .into_iter()
            .map(|item| match item {
                SavedHighlight::Anchored(item) => item,
                SavedHighlight::Plain(highlight) => AnchoredHighlight {
                    highlight,
                    fingerprint: None,
                },
            })
            .collect();
        if items
            .iter()
            .any(|item| &item.highlight.paper != key || !valid_anchor(&item.highlight))
        {
            return Err(invalid("Invalid highlight sidecar"));
        }
        Ok((revision, items))
    }

    /// Check a new highlight's PDF fingerprint and page against the index entry of the
    /// paper's current PDF. Only a file whose stamp is not indexed (changed or still
    /// pending) is hashed and parsed. Returns the validated file and its stamp.
    fn validate_anchor_pdf(
        &self,
        key: &CiteKey,
        expected: &str,
        page: u32,
    ) -> Result<(PathBuf, Stamp)> {
        let paper = self.paper(key)?;
        let path = self
            .pdf_path(&paper)
            .ok_or_else(|| StorageError::NotFound(format!("PDF for @{key}")))?;
        let relative = path
            .strip_prefix(&self.root)
            .map_err(invalid)?
            .to_string_lossy()
            .replace('\\', "/");
        let stamp = Stamp::read(fs::metadata(&path)?)?;
        let stored: Option<(String, u32)> = self
            .index
            .reader
            .lock()
            .prepare_cached(
                "SELECT fingerprint, pages FROM pdf_index
                 WHERE cite_key=?1 AND path=?2 AND size=?3 AND mtime_ns=?4
                   AND status IN ('indexed','noText') AND pages IS NOT NULL AND fingerprint<>''",
            )?
            .query_row(
                params![key.as_str(), relative, stamp.size as i64, stamp.modified],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let (digest, pages) = match stored {
            Some(known) => known,
            None => {
                let digest = fingerprint(&mut File::open(&path)?)?;
                let pages =
                    isolated(|| pdf::open(&path).map(|document| document.get_pages().len()))
                        .map_err(invalid)?;
                if Stamp::read(fs::metadata(&path)?)? != stamp {
                    return Err(pdf_changed());
                }
                (digest, u32::try_from(pages).unwrap_or(u32::MAX))
            }
        };
        if expected != digest {
            return Err(pdf_changed());
        }
        if page == 0 || page > pages {
            return Err(invalid("Invalid PDF page"));
        }
        Ok((path, stamp))
    }

    pub fn edit_highlight(
        &self,
        key: &CiteKey,
        expected: &str,
        edit: HighlightEdit,
    ) -> Result<HighlightPage> {
        // Anchor validation (possibly hashing and parsing the PDF) happens before taking
        // the mutation lock; under the lock only the cheap file stamp is re-checked.
        let anchor = match &edit {
            HighlightEdit::Add {
                fingerprint, page, ..
            } => Some(self.validate_anchor_pdf(key, fingerprint, *page)?),
            _ => None,
        };
        let _guard = self.mutations.lock();
        self.check_ready()?;
        let paper = self.paper(key)?;
        let (revision, mut items) = self.read_highlights(key)?;
        if revision != expected {
            return Err(stale_highlight());
        }
        match edit {
            HighlightEdit::Add {
                fingerprint: expected_pdf,
                page,
                rects,
                text,
            } => {
                let still_valid = anchor.is_some_and(|(path, stamp)| {
                    self.pdf_path(&paper).as_ref() == Some(&path)
                        && fs::metadata(&path)
                            .ok()
                            .and_then(|meta| Stamp::read(meta).ok())
                            .is_some_and(|now| now == stamp)
                });
                if !still_valid {
                    return Err(pdf_changed());
                }
                let highlight = Highlight {
                    id: uuid::Uuid::new_v4().to_string(),
                    paper: key.clone(),
                    page,
                    rects,
                    text,
                    note: None,
                    links: Vec::new(),
                    created: crate::now_ms(),
                };
                if !valid_anchor(&highlight) || items.len() >= 10_000 {
                    return Err(invalid(
                        "Invalid highlight selection or highlight limit reached",
                    ));
                }
                items.push(AnchoredHighlight {
                    highlight,
                    fingerprint: Some(expected_pdf),
                });
            }
            HighlightEdit::Update { id, note, links } => {
                if note.as_ref().is_some_and(|note| note.len() > 8_192) || links.len() > 32 {
                    return Err(invalid("Highlight note or links exceed limits"));
                }
                let item = items
                    .iter_mut()
                    .find(|item| item.highlight.id == id)
                    .ok_or_else(stale_highlight)?;
                item.highlight.note = note;
                item.highlight.links = links;
            }
            HighlightEdit::Delete { id } => {
                let pos = items
                    .iter()
                    .position(|item| item.highlight.id == id)
                    .ok_or_else(stale_highlight)?;
                items.remove(pos);
            }
        }
        self.folder("library/highlights")?;
        self.check_active()?;
        let revision = save_json(&self.highlight_path(key), &items, expected)?;
        self.request_scan();
        Ok(HighlightPage { revision, items })
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum SavedHighlight {
    Anchored(AnchoredHighlight),
    Plain(Highlight),
}

fn valid_anchor(anchor: &Highlight) -> bool {
    anchor.page > 0
        && !anchor.id.is_empty()
        && anchor.id.len() <= 128
        && anchor
            .id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
        && !anchor.rects.is_empty()
        && anchor.rects.len() <= 256
        && anchor.rects.iter().all(core_domain::Rect::is_normalised)
        && !anchor.text.trim().is_empty()
        && anchor.text.len() <= 16_384
}
fn stale_highlight() -> StorageError {
    StorageError::Conflict("Highlights changed. Reload and try again.".into())
}
fn pdf_changed() -> StorageError {
    StorageError::Conflict("The PDF changed on disk. Reopen the paper.".into())
}
