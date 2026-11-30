//! Workspace-scoped literature files, viewer handles, and reconciliation.
mod citation;
mod pdf;
mod sota;

use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, SyncSender},
    },
};

use core_domain::{CiteKey, EntityRef, IndexEvent, Paper, PaperImportResult, PaperPage};
use parking_lot::Mutex;
use rusqlite::{Connection, OptionalExtension};
use serde::{Serialize, de::DeserializeOwned};
use uuid::Uuid;

use crate::{Index, Result, StorageError, index::paper_search_body};

const MAX_BIB_BYTES: u64 = 8 * 1024 * 1024;
const MAX_JSON_BYTES: u64 = 16 * 1024 * 1024;
const MISSING_REVISION: &str = "missing";

#[derive(Debug)]
pub struct Literature {
    index: Arc<Index>,
    root: PathBuf,
    mutations: Mutex<()>,
    ready: AtomicBool,
    cancelled: AtomicBool,
    handles: Mutex<HashMap<String, pdf::OpenPdf>>,
    matrices: Mutex<HashMap<String, sota::MatrixSnapshot>>,
    wake: SyncSender<()>,
}

impl Literature {
    pub fn start(
        index: Arc<Index>,
        emit: impl Fn(IndexEvent) + Send + 'static,
    ) -> Result<Arc<Self>> {
        let (wake, receiver) = mpsc::sync_channel(1);
        let root = index.root.canonicalize()?;
        let lit = Arc::new(Self {
            index,
            root,
            wake,
            mutations: Mutex::new(()),
            ready: AtomicBool::new(false),
            cancelled: AtomicBool::new(false),
            handles: Mutex::default(),
            matrices: Mutex::default(),
        });
        let weak = Arc::downgrade(&lit);
        std::thread::Builder::new()
            .name("ros-literature".into())
            .spawn(move || {
                while receiver.recv().is_ok() {
                    let Some(lit) = weak.upgrade() else { break };
                    if lit.cancelled.load(Ordering::Acquire) {
                        break;
                    }
                    if !lit.ready.load(Ordering::Acquire) {
                        continue;
                    }
                    let emit = |event| {
                        if !lit.cancelled.load(Ordering::Acquire) {
                            emit(event);
                        }
                    };
                    for result in [
                        lit.reconcile_sota(&emit),
                        lit.reconcile_citations(&emit),
                        lit.reconcile_pdfs(&emit),
                    ] {
                        if let Err(err) = result {
                            emit(IndexEvent::Error {
                                message: err.to_string(),
                            });
                        }
                    }
                }
            })?;
        Ok(lit)
    }

    pub fn finish_initial_scan(&self) {
        self.ready.store(true, Ordering::Release);
        self.request_scan();
    }

    pub fn request_scan(&self) {
        let _ = self.wake.try_send(());
    }

    pub fn close(&self) {
        self.cancelled.store(true, Ordering::Release);
        self.handles.lock().clear();
        self.request_scan();
    }

    fn check_active(&self) -> Result<()> {
        if self.cancelled.load(Ordering::Acquire) {
            return Err(StorageError::Conflict("Workspace changed".into()));
        }
        Ok(())
    }

    fn check_ready(&self) -> Result<()> {
        self.check_active()?;
        if !self.ready.load(Ordering::Acquire) {
            return Err(StorageError::Conflict(
                "The workspace scan is still running. Try again shortly.".into(),
            ));
        }
        Ok(())
    }

    fn papers(&self) -> Result<Vec<Paper>> {
        let reader = self.index.reader.lock();
        let mut query = reader.prepare_cached("SELECT json FROM papers ORDER BY cite_key")?;
        query
            .query_map([], |row| row.get::<_, String>(0))?
            .map(|row| Ok(serde_json::from_str(&row?)?))
            .collect()
    }

    pub fn paper(&self, key: &CiteKey) -> Result<Paper> {
        let mut paper = paper_from(&self.index.reader.lock(), key)?;
        if paper.arxiv_id.is_none() {
            paper.arxiv_id = self.supplemental_arxiv(key);
        }
        Ok(paper)
    }

    pub fn list(&self, query: &str, offset: u32, limit: u32) -> Result<PaperPage> {
        let limit = limit.clamp(1, 100);
        let reader = self.index.reader.lock();
        if !query.trim().is_empty() {
            if query.len() > 512 {
                return Err(invalid("Search text is too long"));
            }
            let Some(query) = crate::search::fts_expression(query, 1) else {
                return Ok(PaperPage {
                    items: Vec::new(),
                    total: 0,
                });
            };
            let total = reader
                .prepare_cached(
                    "SELECT count(*) FROM search_fts JOIN search_docs d ON d.id=search_fts.rowid
                 WHERE search_fts MATCH ?1 AND d.kind='paper'",
                )?
                .query_row([&query], |row| row.get(0))?;
            let mut statement = reader.prepare_cached(
                "SELECT p.json FROM search_fts JOIN search_docs d ON d.id=search_fts.rowid
                 JOIN papers p ON p.cite_key=d.ref_id WHERE search_fts MATCH ?1 AND d.kind='paper'
                 ORDER BY bm25(search_fts,10.0,1.0), p.title COLLATE NOCASE, p.cite_key LIMIT ?2 OFFSET ?3",
            )?;
            let items = statement
                .query_map(rusqlite::params![query, limit, offset], |row| {
                    row.get::<_, String>(0)
                })?
                .map(|row| Ok(serde_json::from_str(&row?)?))
                .collect::<Result<_>>()?;
            return Ok(PaperPage { items, total });
        }
        let total = reader
            .prepare_cached("SELECT count(*) FROM papers")?
            .query_row([], |r| r.get(0))?;
        let mut statement = reader.prepare_cached(
            "SELECT json FROM papers ORDER BY title COLLATE NOCASE, cite_key LIMIT ?1 OFFSET ?2",
        )?;
        let items = statement
            .query_map([limit, offset], |row| row.get::<_, String>(0))?
            .map(|row| Ok(serde_json::from_str(&row?)?))
            .collect::<Result<_>>()?;
        Ok(PaperPage { items, total })
    }

    pub fn import_bibtex(&self, picked: &Path) -> Result<PaperImportResult> {
        let _guard = self.mutations.lock();
        self.check_ready()?;
        let bytes = read_bounded(picked, MAX_BIB_BYTES)?;
        let text = std::str::from_utf8(&bytes).map_err(invalid)?;
        let parsed = core_parse::parse_bibtex(text.trim_start_matches('\u{feff}'));
        if let Some(issue) = parsed.errors.first() {
            return Err(invalid(format!(
                "BibTeX line {}: {}",
                issue.line, issue.message
            )));
        }
        if parsed.entries.is_empty() {
            return Err(invalid("The bibliography contains no papers"));
        }
        let existing = self.papers()?;
        let mut seen = Vec::new();
        for paper in &parsed.entries {
            if let Some(prior) = existing
                .iter()
                .chain(&seen)
                .find(|prior| same_paper(prior, paper) || prior.cite_key == paper.cite_key)
            {
                return Err(StorageError::Conflict(format!(
                    "{} matches existing key {}",
                    paper.cite_key, prior.cite_key
                )));
            }
            seen.push(paper.clone());
        }
        let folder = self.folder("library")?;
        let path = folder.join(format!("import-{}.bib", Uuid::new_v4()));
        install_new(&path, &bytes)?;
        self.index.apply(std::slice::from_ref(&path), true)?;
        self.request_scan();
        Ok(PaperImportResult {
            papers: parsed.entries.into_iter().map(|p| p.cite_key).collect(),
            reused: false,
            pdf_warning: None,
        })
    }

    pub fn import_metadata(
        &self,
        mut paper: Paper,
        reference_dois: Vec<String>,
    ) -> Result<PaperImportResult> {
        let _guard = self.mutations.lock();
        self.check_ready()?;
        let existing = self.papers()?;
        if let Some(prior) = existing.iter().find(|prior| {
            same_paper(prior, &paper)
                || (prior.arxiv_id.is_none()
                    && paper.arxiv_id.as_deref().is_some_and(|arxiv| {
                        self.supplemental_arxiv(&prior.cite_key)
                            .is_some_and(|known| {
                                base_arxiv(&known).eq_ignore_ascii_case(base_arxiv(arxiv))
                            })
                    }))
        }) {
            let arxiv = if prior.arxiv_id.is_none() {
                paper.arxiv_id.as_deref()
            } else {
                None
            };
            if !reference_dois.is_empty() || arxiv.is_some() {
                self.merge_provider(&prior.cite_key, reference_dois, arxiv)?;
            }
            self.request_scan();
            return Ok(single(prior.cite_key.clone(), true));
        }
        self.assign_key(&mut paper, &existing)?;
        let folder = self.folder("library")?;
        let path = folder.join(format!("managed-{}.bib", disk_key(&paper.cite_key)));
        if !reference_dois.is_empty() {
            self.merge_provider(&paper.cite_key, reference_dois, None)?;
        }
        install_new(&path, managed_bib(&paper).as_bytes())?;
        self.index.apply(std::slice::from_ref(&path), true)?;
        self.request_scan();
        Ok(single(paper.cite_key, false))
    }

    fn assign_key(&self, paper: &mut Paper, existing: &[Paper]) -> Result<()> {
        let base: String = paper.cite_key.as_str().chars().take(80).collect();
        let keys: HashSet<_> = existing
            .iter()
            .map(|p| p.cite_key.as_str().to_ascii_lowercase())
            .collect();
        for suffix in 1..=10_000 {
            self.check_active()?;
            let candidate = if suffix == 1 {
                base.clone()
            } else {
                format!("{base}-{suffix}")
            };
            if !keys.contains(&candidate.to_ascii_lowercase()) {
                paper.cite_key = candidate.parse()?;
                return Ok(());
            }
        }
        Err(invalid("Unable to assign a unique cite key"))
    }

    fn existing_file(&self, path: &Path) -> Result<PathBuf> {
        let target = path.canonicalize()?;
        if !target.starts_with(&self.root) || !target.is_file() {
            return Err(invalid("Expected a file inside the open workspace"));
        }
        Ok(target)
    }

    fn folder(&self, relative: &str) -> Result<PathBuf> {
        let mut path = self.root.clone();
        for part in relative.split('/') {
            path.push(part);
            match fs::create_dir(&path) {
                Ok(()) => {}
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(err) => return Err(err.into()),
            }
            path = path.canonicalize()?;
            if !path.is_dir() || !path.starts_with(&self.root) {
                return Err(invalid("Library directory resolves outside the workspace"));
            }
        }
        Ok(path)
    }

    fn refresh_paper_search(connection: &Connection, key: &CiteKey) -> Result<()> {
        let paper = paper_from(connection, key)?;
        connection
            .prepare_cached("UPDATE search_docs SET body=?1 WHERE kind='paper' AND ref_id=?2")?
            .execute(rusqlite::params![
                paper_search_body(connection, &paper)?,
                key.as_str()
            ])?;
        Ok(())
    }
}

fn paper_from(connection: &Connection, key: &CiteKey) -> Result<Paper> {
    let json: Option<String> = connection
        .prepare_cached("SELECT json FROM papers WHERE cite_key=?1")?
        .query_row([key.as_str()], |row| row.get(0))
        .optional()?;
    Ok(serde_json::from_str(&json.ok_or_else(|| {
        StorageError::NotFound(format!("Paper @{key}"))
    })?)?)
}

fn invalid(err: impl std::fmt::Display) -> StorageError {
    StorageError::Invalid(err.to_string())
}
fn event(emit: &dyn Fn(IndexEvent), entity: EntityRef) {
    emit(IndexEvent::EntityChanged { entity });
}
fn revision(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

fn read_bounded(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let file = File::open(path)?;
    if file.metadata()?.len() > limit {
        return Err(invalid("File exceeds size limit"));
    }
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(invalid("File exceeds size limit"));
    }
    Ok(bytes)
}

fn read_json<T: DeserializeOwned + Default>(path: &Path) -> Result<(String, T)> {
    if fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink()) {
        return Err(invalid("Sidecar cannot be a symbolic link"));
    }
    match read_bounded(path, MAX_JSON_BYTES) {
        Ok(bytes) => Ok((revision(&bytes), serde_json::from_slice(&bytes)?)),
        Err(StorageError::Io(err)) if err.kind() == std::io::ErrorKind::NotFound => {
            Ok((MISSING_REVISION.into(), T::default()))
        }
        Err(err) => Err(err),
    }
}

fn stage(path: &Path, bytes: &[u8]) -> Result<tempfile::NamedTempFile> {
    let folder = path
        .parent()
        .ok_or_else(|| invalid("Expected a parent directory"))?;
    let mut temp = tempfile::Builder::new()
        .prefix(".ros-")
        .tempfile_in(folder)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    Ok(temp)
}

fn install_new(path: &Path, bytes: &[u8]) -> Result<()> {
    stage(path, bytes)?
        .persist_noclobber(path)
        .map_err(|err| err.error)?;
    Ok(())
}

fn save_json<T: Serialize>(path: &Path, value: &T, expected: &str) -> Result<String> {
    let mut bytes = serde_json::to_vec_pretty(value)?;
    bytes.push(b'\n');
    if bytes.len() as u64 > MAX_JSON_BYTES {
        return Err(invalid("Saved data exceeds size limit"));
    }
    let temp = stage(path, &bytes)?;
    let current = match read_bounded(path, MAX_JSON_BYTES) {
        Ok(bytes) => revision(&bytes),
        Err(StorageError::Io(err)) if err.kind() == std::io::ErrorKind::NotFound => {
            MISSING_REVISION.into()
        }
        Err(err) => return Err(err),
    };
    if current != expected {
        return Err(StorageError::Conflict(
            "The file changed on disk. Reload and try again.".into(),
        ));
    }
    if current == MISSING_REVISION {
        temp.persist_noclobber(path).map_err(|err| err.error)?;
    } else {
        temp.persist(path).map_err(|err| err.error)?;
    }
    Ok(revision(&bytes))
}

fn disk_key(key: &CiteKey) -> String {
    let raw = key.as_str();
    if !reserved_windows_name(raw)
        && !raw.starts_with('.')
        && !raw.ends_with('.')
        && raw
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_.-".contains(&b))
    {
        return raw.into();
    }
    // Base32 is short enough for any valid CiteKey and stays unique on Windows.
    const DIGITS: &[u8] = b"abcdefghijklmnopqrstuvwxyz234567";
    let mut out = String::from("~");
    let mut bits = 0;
    let mut acc = 0_u16;
    for byte in raw.bytes() {
        acc = (acc << 8) | u16::from(byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(char::from(DIGITS[((acc >> bits) & 31) as usize]));
        }
    }
    if bits > 0 {
        out.push(char::from(DIGITS[((acc << (5 - bits)) & 31) as usize]));
    }
    out
}

fn reserved_windows_name(name: &str) -> bool {
    let first = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    ["CON", "PRN", "AUX", "NUL"].contains(&first.as_str())
        || (first.len() == 4
            && (first.starts_with("COM") || first.starts_with("LPT"))
            && first.as_bytes()[3].is_ascii_digit())
}

fn single(key: CiteKey, reused: bool) -> PaperImportResult {
    PaperImportResult {
        papers: vec![key],
        reused,
        pdf_warning: None,
    }
}

fn canonical_doi(value: &str) -> String {
    let value = value.trim().to_ascii_lowercase();
    for prefix in ["https://doi.org/", "http://doi.org/", "doi:"] {
        if let Some(rest) = value.strip_prefix(prefix) {
            return rest.trim().to_owned();
        }
    }
    value
}

fn base_arxiv(value: &str) -> &str {
    match value.rsplit_once('v') {
        Some((base, n)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => base,
        _ => value,
    }
}

fn same_paper(a: &Paper, b: &Paper) -> bool {
    a.doi
        .as_deref()
        .zip(b.doi.as_deref())
        .is_some_and(|(a, b)| canonical_doi(a) == canonical_doi(b))
        || a.arxiv_id
            .as_deref()
            .zip(b.arxiv_id.as_deref())
            .is_some_and(|(a, b)| base_arxiv(a).eq_ignore_ascii_case(base_arxiv(b)))
}

fn managed_bib(paper: &Paper) -> String {
    let mut out = format!("@misc{{{},\n", paper.cite_key);
    let mut field = |name: &str, value: &str| {
        let escaped = bib_value(value);
        out.push_str(&format!("  {name} = {{{escaped}}},\n"));
    };
    field("title", &paper.title);
    if !paper.authors.is_empty() {
        let authors = paper
            .authors
            .iter()
            .map(|a| match &a.given {
                Some(given) => format!("{}, {given}", a.family),
                None => a.family.clone(),
            })
            .collect::<Vec<_>>()
            .join(" and ");
        field("author", &authors);
    }
    if let Some(value) = paper.year {
        field("year", &value.to_string());
    }
    for (name, value) in [
        ("journal", &paper.venue),
        ("doi", &paper.doi),
        ("eprint", &paper.arxiv_id),
        ("abstract", &paper.abstract_text),
    ] {
        if let Some(value) = value {
            field(name, value);
        }
    }
    if paper.arxiv_id.is_some() {
        field("archivePrefix", "arXiv");
    }
    if !paper.tags.is_empty() {
        field("keywords", &paper.tags.join(", "));
    }
    out.push_str("}\n");
    out
}

fn bib_value(mut value: &str) -> String {
    fn literal(out: &mut String, value: &str) {
        for c in value.chars() {
            match c {
                '{' => out.push_str("\\{"),
                '}' => out.push_str("\\}"),
                '\\' => out.push_str("\\textbackslash{}"),
                '~' => out.push_str("\\textasciitilde{}"),
                c if c.is_control() => out.push(' '),
                c => out.push(c),
            }
        }
    }
    let mut out = String::with_capacity(value.len());
    while let Some(begin) = value.find('$')
        && let Some(end) = value[begin + 1..].find('$').map(|end| begin + 1 + end)
    {
        literal(&mut out, &value[..begin]);
        let math = &value[begin..=end];
        let mut depth = 0_i32;
        let mut escaped = false;
        let balanced = math.chars().all(|c| {
            if std::mem::take(&mut escaped) {
                return true;
            }
            match c {
                '\\' => escaped = true,
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
            depth >= 0
        }) && depth == 0;
        if balanced {
            out.push_str(math);
        } else {
            literal(&mut out, math);
        }
        value = &value[end + 1..];
    }
    literal(&mut out, value);
    out
}
