//! Knowledge queries and note writes on top of the index: link resolution, backlinks,
//! unlinked mentions, completion, atomic note saves and note creation.

use std::collections::HashSet;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use core_domain::{
    Backlink, CompletionItem, CompletionKind, CompletionQuery, LinkKind, NoteContent, NoteCreate,
    NoteId, NoteSaved, NoteWrite, UnlinkedMention,
};
use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};
use rayon::prelude::*;
use rusqlite::{Connection, params};
use unicode_normalization::UnicodeNormalization;

use crate::index::{Index, is_skipped_dir_name, mtime_ms};
use crate::note::{self, context_around};
use crate::{Result, StorageError};

/// Names shorter than this are never searched for as unlinked mentions.
const MIN_MENTION_CHARS: usize = 3;
/// Most candidate notes an unlinked-mention query looks into.
const MAX_MENTION_CANDIDATES: usize = 500;
/// Longest slug in a generated note file name, in chars.
const MAX_SLUG_CHARS: usize = 80;

pub(crate) fn resolve_key(conn: &Connection, key: &str) -> Result<Option<NoteId>> {
    let mut stmt = conn.prepare_cached(
        "SELECT note_id FROM note_keys WHERE key = ?1
         ORDER BY rank, length(note_id), note_id LIMIT 1",
    )?;
    match stmt.query_row(params![key], |r| r.get::<_, String>(0)) {
        Ok(id) => Ok(NoteId::try_from(id).ok()),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Keys of `id` that resolve to `id` itself (no better-ranked note owns the same key).
fn owned_keys(conn: &Connection, id: &str) -> Result<Vec<String>> {
    let mut stmt = conn.prepare_cached(
        "SELECT k.key FROM note_keys k WHERE k.note_id = ?1 AND NOT EXISTS (
           SELECT 1 FROM note_keys o WHERE o.key = k.key AND o.note_id <> k.note_id AND (
             o.rank < k.rank OR (o.rank = k.rank AND (
               length(o.note_id) < length(k.note_id) OR
               (length(o.note_id) = length(k.note_id) AND o.note_id < k.note_id)))))",
    )?;
    let rows = stmt.query_map(params![id], |r| r.get::<_, String>(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

struct BacklinkRow {
    source: String,
    title: String,
    kind: LinkKind,
    line: u32,
    col: u32,
    context: String,
}

fn backlink_rows(conn: &Connection, id: &str) -> Result<Vec<BacklinkRow>> {
    let mut out = Vec::new();
    let mut stmt = conn.prepare_cached(
        "SELECT n.id, n.title, l.kind, l.line, l.col, l.context
         FROM links l JOIN notes n ON n.path = l.src
         WHERE l.dst_key = ?1 AND l.kind IN ('wikilink', 'transclude') AND n.id <> ?2",
    )?;
    for key in owned_keys(conn, id)? {
        let rows = stmt.query_map(params![key, id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, u32>(3)?,
                r.get::<_, u32>(4)?,
                r.get::<_, String>(5)?,
            ))
        })?;
        for row in rows {
            let (source, title, kind, line, col, context) = row?;
            if let Ok(kind) = kind.parse::<LinkKind>() {
                out.push(BacklinkRow {
                    source,
                    title,
                    kind,
                    line,
                    col,
                    context,
                });
            }
        }
    }
    out.sort_by(|a, b| {
        a.title
            .to_lowercase()
            .cmp(&b.title.to_lowercase())
            .then_with(|| a.source.cmp(&b.source))
            .then(a.line.cmp(&b.line))
            .then(a.col.cmp(&b.col))
    });
    Ok(out)
}

// ---------------------------------------------------------------------------------------
// Unlinked mention scanning
// ---------------------------------------------------------------------------------------

/// Chars of `line` inside `[[...]]` / `![[...]]` or between backticks.
fn masked_chars(chars: &[char]) -> Vec<bool> {
    let mut mask = vec![false; chars.len()];
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '[' && chars.get(i + 1) == Some(&'[') {
            let start = if i > 0 && chars[i - 1] == '!' {
                i - 1
            } else {
                i
            };
            if let Some(rel) = (i + 2..chars.len().saturating_sub(1))
                .find(|&k| chars[k] == ']' && chars[k + 1] == ']')
            {
                mask[start..rel + 2].fill(true);
                i = rel + 2;
                continue;
            }
        } else if chars[i] == '`'
            && let Some(rel) = chars[i + 1..].iter().position(|&c| c == '`')
        {
            mask[i..i + 2 + rel].fill(true);
            i += rel + 2;
            continue;
        }
        i += 1;
    }
    mask
}

/// Case-insensitive, word-bounded occurrences of any of `names` (pre-lowercased chars, longest
/// first) in `line`, outside masked spans. Returns char ranges `(start, end)` into the line.
fn find_mentions(line: &str, names: &[Vec<char>]) -> Vec<(usize, usize)> {
    let chars: Vec<char> = line.chars().collect();
    let mut lowered: Vec<char> = Vec::with_capacity(chars.len());
    let mut origin: Vec<usize> = Vec::with_capacity(chars.len());
    for (i, c) in chars.iter().enumerate() {
        for lc in c.to_lowercase() {
            lowered.push(lc);
            origin.push(i);
        }
    }
    let mask = masked_chars(&chars);
    let mut taken = vec![false; chars.len()];
    let mut found = Vec::new();
    for name in names {
        let n = name.len();
        if n == 0 || n > lowered.len() {
            continue;
        }
        let mut k = 0;
        while k + n <= lowered.len() {
            if lowered[k..k + n] == name[..] {
                let (s, e) = (origin[k], origin[k + n - 1] + 1);
                let bounded = (s == 0 || !chars[s - 1].is_alphanumeric())
                    && (e >= chars.len() || !chars[e].is_alphanumeric());
                if bounded && !(s..e).any(|i| mask[i] || taken[i]) {
                    taken[s..e].fill(true);
                    found.push((s, e));
                    k += n;
                    continue;
                }
            }
            k += 1;
        }
    }
    found.sort_unstable();
    found
}

fn is_fence(line: &str) -> bool {
    let t = line.trim_start();
    t.starts_with("```") || t.starts_with("~~~")
}

// ---------------------------------------------------------------------------------------
// Note creation helpers
// ---------------------------------------------------------------------------------------

fn fold_special(c: char) -> Option<&'static str> {
    Some(match c {
        'ß' => "ss",
        'ø' => "o",
        'æ' => "ae",
        'œ' => "oe",
        'đ' | 'ð' => "d",
        'ł' => "l",
        'ı' => "i",
        'þ' => "th",
        _ => return None,
    })
}

/// File-name slug: lowercase, Latin diacritics folded to ASCII, other letters kept,
/// everything else collapsed into single `-`, at most `max_chars` chars and `max_bytes` bytes.
pub(crate) fn slugify(title: &str, max_chars: usize, max_bytes: usize) -> String {
    let mut out = String::new();
    let mut pending_dash = false;
    for c in title.nfd() {
        if ('\u{300}'..='\u{36f}').contains(&c) {
            continue;
        }
        if !c.is_alphanumeric() {
            pending_dash = true;
            continue;
        }
        if pending_dash && !out.is_empty() {
            out.push('-');
        }
        pending_dash = false;
        for lc in c.to_lowercase() {
            match fold_special(lc) {
                Some(s) => out.push_str(s),
                None => out.push(lc),
            }
        }
    }
    let mut slug: String = out.nfc().collect();
    while slug.chars().count() > max_chars || slug.len() > max_bytes {
        slug.pop();
    }
    let slug = slug.trim_matches('-');
    if slug.is_empty() {
        "untitled".to_owned()
    } else {
        slug.to_owned()
    }
}

/// Validate and normalise a workspace-relative folder (`/`-separated, no leading/trailing
/// slash). Blank means the default `notes`.
fn normalise_folder(raw: &str) -> Result<String> {
    let f = raw.trim().replace('\\', "/");
    let f = f.trim_matches('/');
    if f.is_empty() {
        return Ok("notes".to_owned());
    }
    for seg in f.split('/') {
        if !valid_folder_segment(seg) {
            return Err(StorageError::Invalid(format!(
                "folder {raw:?} is not allowed (segment {seg:?})"
            )));
        }
    }
    Ok(f.to_owned())
}

pub(crate) fn valid_folder_segment(name: &str) -> bool {
    let device = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    let numbered_device = device
        .strip_prefix("COM")
        .or_else(|| device.strip_prefix("LPT"))
        .is_some_and(|n| {
            matches!(
                n,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        });
    !name.is_empty()
        && !is_skipped_dir_name(&name.to_ascii_lowercase())
        && !name.ends_with('.')
        && !matches!(
            device.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        )
        && !numbered_device
        && !name
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || "<>:\"|?*/\\#[]".contains(c))
}

pub(crate) fn is_real_directory(meta: &fs::Metadata) -> bool {
    meta.is_dir() && !is_link(meta)
}

pub(crate) fn is_link(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return true; // reparse point, including junctions
        }
    }
    meta.file_type().is_symlink()
}

pub(crate) fn note_slug_budget(folder: &str) -> Result<usize> {
    // NoteId permits 128 bytes, including the folder and a collision suffix.
    let budget = 124_usize.saturating_sub(folder.len() + 1);
    if budget < 8 {
        return Err(StorageError::Invalid(format!(
            "folder {folder:?} is too long"
        )));
    }
    Ok(budget)
}

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Write `bytes` to a temp file next to `abs`, then rename it over `abs`.
pub(crate) fn atomic_write(abs: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = abs
        .parent()
        .ok_or_else(|| std::io::Error::other("note path has no parent directory"))?;
    fs::create_dir_all(dir)?;
    let name = abs
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = dir.join(format!(
        ".{name}.ros-tmp-{}-{}",
        std::process::id(),
        TMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let result = (|| {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, abs)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

impl Index {
    /// Include empty folders. Skip internal, unsupported and linked directories.
    pub fn note_folders(&self) -> Result<Vec<String>> {
        let mut pending = vec![(self.root.clone(), String::new())];
        let mut folders = Vec::new();
        while let Some((directory, prefix)) = pending.pop() {
            let entries = match fs::read_dir(&directory) {
                Ok(entries) => entries,
                Err(e) if prefix.is_empty() => return Err(e.into()),
                Err(_) => continue,
            };
            for entry in entries.flatten() {
                let Some(name) = entry.file_name().into_string().ok() else {
                    continue;
                };
                if !valid_folder_segment(&name)
                    || !entry.file_type().is_ok_and(|t| t.is_dir())
                    || !fs::symlink_metadata(entry.path()).is_ok_and(|m| is_real_directory(&m))
                {
                    continue;
                }
                let rel = if prefix.is_empty() {
                    name
                } else {
                    format!("{prefix}/{name}")
                };
                if note_slug_budget(&rel).is_ok() {
                    pending.push((entry.path(), rel.clone()));
                    folders.push(rel);
                }
            }
        }
        folders.sort_unstable();
        Ok(folders)
    }

    /// Create a single child under an existing workspace folder.
    pub fn create_note_folder(&self, parent: Option<&str>, name: &str) -> Result<String> {
        let _files = self.note_file_operations.lock();
        let name = name.split_whitespace().collect::<Vec<_>>().join("-");
        if !valid_folder_segment(&name) {
            return Err(StorageError::Invalid("enter a valid folder name".into()));
        }
        let parent = parent.map(normalise_folder).transpose()?;
        let rel = parent
            .as_ref()
            .map_or_else(|| name.clone(), |p| format!("{p}/{name}"));
        note_slug_budget(&rel)?;
        let dir = match parent.as_deref() {
            Some(p) => self.note_directory(p, false)?,
            None => self.root.clone(),
        };
        fs::create_dir(dir.join(name)).map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                StorageError::Invalid(format!("{rel:?} already exists"))
            } else {
                e.into()
            }
        })?;
        Ok(rel)
    }

    pub(crate) fn note_directory(&self, folder: &str, create: bool) -> Result<PathBuf> {
        let mut dir = self.root.clone();
        for segment in folder.split('/') {
            dir.push(segment);
            if create {
                match fs::create_dir(&dir) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                    Err(e) => return Err(e.into()),
                }
            }
            if !is_real_directory(&fs::symlink_metadata(&dir)?) {
                return Err(StorageError::Invalid(format!(
                    "{folder:?} is not a workspace folder"
                )));
            }
        }
        Ok(dir)
    }

    /// Resolve a link target (`#heading` and `|alias` are ignored, matching is case-insensitive)
    /// to a note: id, then file stem, then title, then alias; ties go to the shortest path.
    pub fn resolve(&self, target: &str) -> Result<Option<NoteId>> {
        let key = note::target_key(target);
        if key.is_empty() {
            return Ok(None);
        }
        resolve_key(&self.reader.lock(), &key)
    }

    /// Wikilinks and transclusions that resolve to `id`, sorted by source title, then line.
    pub fn backlinks(&self, id: &NoteId) -> Result<Vec<Backlink>> {
        let rows = backlink_rows(&self.reader.lock(), id.as_str())?;
        Ok(rows
            .into_iter()
            .filter_map(|r| {
                Some(Backlink {
                    source: NoteId::try_from(r.source).ok()?,
                    source_title: r.title,
                    kind: r.kind,
                    line: r.line,
                    context: r.context,
                    workspace: None,
                })
            })
            .collect())
    }

    /// Keys of `id` that resolve to it in this workspace (id, stem, title, aliases).
    pub fn owned_note_keys(&self, id: &NoteId) -> Result<Vec<String>> {
        owned_keys(&self.reader.lock(), id.as_str())
    }

    /// Wikilinks and transclusions whose lowercased target is one of `keys`, sorted like
    /// [`Index::backlinks`]. Used for links that point into another workspace.
    pub fn links_to_keys(&self, keys: &[String]) -> Result<Vec<Backlink>> {
        let reader = self.reader.lock();
        let mut stmt = reader.prepare_cached(
            "SELECT n.id, n.title, l.kind, l.line, l.col, l.context
             FROM links l JOIN notes n ON n.path = l.src
             WHERE l.dst_key = ?1 AND l.kind IN ('wikilink', 'transclude')",
        )?;
        let mut rows: Vec<(BacklinkRow, NoteId)> = Vec::new();
        for key in keys {
            let found = stmt.query_map(params![key], |r| {
                Ok(BacklinkRow {
                    source: r.get(0)?,
                    title: r.get(1)?,
                    kind: r.get::<_, String>(2)?.parse().unwrap_or(LinkKind::Wikilink),
                    line: r.get(3)?,
                    col: r.get(4)?,
                    context: r.get(5)?,
                })
            })?;
            for row in found {
                let row = row?;
                if let Ok(id) = NoteId::try_from(row.source.clone()) {
                    rows.push((row, id));
                }
            }
        }
        rows.sort_by(|(a, _), (b, _)| {
            a.title
                .to_lowercase()
                .cmp(&b.title.to_lowercase())
                .then_with(|| a.source.cmp(&b.source))
                .then(a.line.cmp(&b.line))
                .then(a.col.cmp(&b.col))
        });
        rows.dedup_by(|(a, _), (b, _)| a.source == b.source && a.line == b.line && a.col == b.col);
        Ok(rows
            .into_iter()
            .map(|(r, source)| Backlink {
                source,
                source_title: r.title,
                kind: r.kind,
                line: r.line,
                context: r.context,
                workspace: None,
            })
            .collect())
    }

    /// Plain-text mentions of the note's title or aliases in other notes that do not link to it.
    pub fn unlinked_mentions(&self, id: &NoteId, limit: usize) -> Result<Vec<UnlinkedMention>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let (names, linking, candidates) = {
            let reader = self.reader.lock();
            let title: String = match reader
                .prepare_cached("SELECT title FROM notes WHERE id = ?1")?
                .query_row(params![id.as_str()], |r| r.get(0))
            {
                Ok(t) => t,
                Err(rusqlite::Error::QueryReturnedNoRows) => {
                    return Err(StorageError::NotFound(format!("note {id}")));
                }
                Err(e) => return Err(e.into()),
            };
            let mut names = vec![title];
            {
                let mut stmt = reader
                    .prepare_cached("SELECT key FROM note_keys WHERE note_id = ?1 AND rank = 3")?;
                for row in stmt.query_map(params![id.as_str()], |r| r.get::<_, String>(0))? {
                    names.push(row?);
                }
            }
            let mut seen = HashSet::new();
            names.retain(|n| {
                n.chars().count() >= MIN_MENTION_CHARS && seen.insert(n.to_lowercase())
            });
            names.sort_by(|a, b| {
                b.chars()
                    .count()
                    .cmp(&a.chars().count())
                    .then_with(|| a.cmp(b))
            });

            let phrases: Vec<String> = names
                .iter()
                .filter_map(|n| {
                    let toks: Vec<&str> = n
                        .split(|c: char| !c.is_alphanumeric())
                        .filter(|t| !t.is_empty())
                        .collect();
                    (!toks.is_empty()).then(|| format!("\"{}\"", toks.join(" ")))
                })
                .collect();
            if phrases.is_empty() {
                return Ok(Vec::new());
            }
            let linking: HashSet<String> = backlink_rows(&reader, id.as_str())?
                .into_iter()
                .map(|r| r.source)
                .collect();
            let expr = format!("{{body}} : ({})", phrases.join(" OR "));
            let cap = (limit.saturating_mul(3)).clamp(50, MAX_MENTION_CANDIDATES);
            let mut stmt = reader.prepare_cached(
                "SELECT n.id, n.title, n.path
                 FROM search_fts JOIN search_docs d ON d.id = search_fts.rowid
                 JOIN notes n ON n.id = d.ref_id
                 WHERE search_fts MATCH ?1 AND d.kind = 'note'
                 ORDER BY bm25(search_fts, 10.0, 1.0) LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![expr, cap as i64], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })?;
            let candidates: Vec<(String, String, String)> =
                rows.collect::<rusqlite::Result<_>>()?;
            (names, linking, candidates)
        };

        let needles: Vec<Vec<char>> = names
            .iter()
            .map(|n| n.chars().flat_map(char::to_lowercase).collect())
            .collect();
        let mut out: Vec<(String, u32, UnlinkedMention)> = Vec::new();
        for (src_id, src_title, path) in candidates {
            if src_id == id.as_str() || linking.contains(&src_id) {
                continue;
            }
            let Ok(bytes) = fs::read(self.root.join(&path)) else {
                continue;
            };
            let text = String::from_utf8_lossy(&bytes);
            let Ok(source) = NoteId::try_from(src_id.clone()) else {
                continue;
            };
            let skip = core_parse::frontmatter_lines(&text);
            let mut in_fence = false;
            for (n, line) in text
                .strip_prefix('\u{feff}')
                .unwrap_or(&text)
                .split('\n')
                .enumerate()
                .skip(skip)
            {
                if is_fence(line) {
                    in_fence = !in_fence;
                    continue;
                }
                if in_fence {
                    continue;
                }
                let line = line.trim_end_matches('\r');
                for (s, e) in find_mentions(line, &needles) {
                    let line_no = u32::try_from(n + 1).unwrap_or(u32::MAX);
                    out.push((
                        src_title.to_lowercase(),
                        line_no,
                        UnlinkedMention {
                            source: source.clone(),
                            source_title: src_title.clone(),
                            line: line_no,
                            matched: line.chars().skip(s).take(e - s).collect(),
                            context: context_around(
                                line,
                                u32::try_from(s + 1).unwrap_or(u32::MAX),
                                u32::try_from(e - s).unwrap_or(u32::MAX),
                            ),
                        },
                    ));
                }
            }
            if out.len() >= limit {
                break;
            }
        }
        out.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| a.2.source.cmp(&b.2.source))
                .then(a.1.cmp(&b.1))
        });
        out.truncate(limit);
        Ok(out.into_iter().map(|(_, _, m)| m).collect())
    }

    /// Completion for `[[` (notes) or `[@` (papers). Empty prefix lists the most recently
    /// updated entries.
    pub fn complete(&self, q: &CompletionQuery) -> Result<Vec<CompletionItem>> {
        let limit = q.effective_limit();
        let prefix = q.prefix.trim();
        match q.kind {
            CompletionKind::Note => self.complete_notes(prefix, limit),
            CompletionKind::Paper => Ok(self.complete_papers(prefix, limit)),
        }
    }

    fn complete_notes(&self, prefix: &str, limit: usize) -> Result<Vec<CompletionItem>> {
        // (score, index into the title cache), best first.
        let ranked: Vec<(f32, String, String)> = {
            let cache = self.titles.read();
            let entries = &cache.entries;
            let mut scored: Vec<(u32, usize)> = if prefix.is_empty() {
                let mut idx: Vec<usize> = (0..entries.len()).collect();
                let order = |a: &usize, b: &usize| {
                    entries[*b]
                        .updated
                        .cmp(&entries[*a].updated)
                        .then_with(|| entries[*a].id.cmp(&entries[*b].id))
                };
                if idx.len() > limit {
                    idx.select_nth_unstable_by(limit, order);
                    idx.truncate(limit);
                }
                idx.sort_by(order);
                let n = idx.len();
                idx.into_iter()
                    .enumerate()
                    .map(|(r, i)| ((n - r) as u32, i))
                    .collect()
            } else {
                let pattern = Pattern::parse(prefix, CaseMatching::Ignore, Normalization::Smart);
                let mut scored: Vec<(u32, usize)> = entries
                    .par_iter()
                    .enumerate()
                    .map_init(
                        || (Matcher::new(Config::DEFAULT), Vec::<char>::new()),
                        |(matcher, buf), (i, e)| {
                            let mut best = pattern.score(Utf32Str::new(&e.title, buf), matcher);
                            let others = std::iter::once(e.id.as_str())
                                .chain(e.aliases.iter().map(String::as_str));
                            for cand in others {
                                best = best.max(pattern.score(Utf32Str::new(cand, buf), matcher));
                            }
                            best.map(|s| (s, i))
                        },
                    )
                    .flatten()
                    .collect();
                let order = |a: &(u32, usize), b: &(u32, usize)| {
                    b.0.cmp(&a.0)
                        .then_with(|| entries[a.1].title.cmp(&entries[b.1].title))
                        .then_with(|| entries[a.1].id.cmp(&entries[b.1].id))
                };
                if scored.len() > limit {
                    scored.select_nth_unstable_by(limit, order);
                    scored.truncate(limit);
                }
                scored.sort_by(order);
                scored
            };
            let top = scored.first().map_or(1, |s| s.0.max(1)) as f32;
            scored
                .drain(..)
                .map(|(s, i)| {
                    (
                        s as f32 / top,
                        entries[i].id.clone(),
                        entries[i].title.clone(),
                    )
                })
                .collect()
        };

        let reader = self.reader.lock();
        let mut path_stmt = reader.prepare_cached("SELECT path FROM notes WHERE id = ?1")?;
        let mut count_stmt =
            reader.prepare_cached("SELECT count(*) FROM note_keys WHERE key = ?1")?;
        let mut items = Vec::with_capacity(ranked.len());
        for (score, id, title) in ranked {
            let path: Option<String> = path_stmt.query_row(params![id], |r| r.get(0)).ok();
            let title_key = title.trim().to_lowercase();
            let unique: i64 = count_stmt.query_row(params![title_key], |r| r.get(0))?;
            let safe = !title.contains(['[', ']', '|', '#', '^', '\n']) && !title.trim().is_empty();
            let insert = if unique == 1 && safe {
                title.trim().to_owned()
            } else {
                id
            };
            items.push(CompletionItem {
                kind: CompletionKind::Note,
                label: title,
                detail: path,
                insert,
                score,
            });
        }
        Ok(items)
    }

    fn complete_papers(&self, prefix: &str, limit: usize) -> Vec<CompletionItem> {
        let papers = self.papers.read();
        let item = |p: &crate::index::PaperEntry, score: f32| CompletionItem {
            kind: CompletionKind::Paper,
            label: p.label.clone(),
            detail: Some(p.title.clone()),
            insert: p.cite_key.clone(),
            score,
        };
        if prefix.is_empty() {
            let n = papers.len().min(limit).max(1) as f32;
            return papers
                .iter()
                .take(limit)
                .enumerate()
                .map(|(i, p)| item(p, 1.0 - i as f32 / n))
                .collect();
        }
        let pattern = Pattern::parse(prefix, CaseMatching::Ignore, Normalization::Smart);
        let mut scored: Vec<(u32, usize)> = papers
            .par_iter()
            .enumerate()
            .map_init(
                || (Matcher::new(Config::DEFAULT), Vec::<char>::new()),
                |(matcher, buf), (i, p)| {
                    [
                        p.cite_key.as_str(),
                        p.title.as_str(),
                        p.first_author.as_str(),
                    ]
                    .into_iter()
                    .filter_map(|c| pattern.score(Utf32Str::new(c, buf), matcher))
                    .max()
                    .map(|s| (s, i))
                },
            )
            .flatten()
            .collect();
        let order = |a: &(u32, usize), b: &(u32, usize)| {
            b.0.cmp(&a.0)
                .then_with(|| papers[a.1].cite_key.cmp(&papers[b.1].cite_key))
        };
        if scored.len() > limit {
            scored.select_nth_unstable_by(limit, order);
            scored.truncate(limit);
        }
        scored.sort_by(order);
        let top = scored.first().map_or(1, |s| s.0.max(1)) as f32;
        scored
            .into_iter()
            .map(|(s, i)| item(&papers[i], s as f32 / top))
            .collect()
    }

    /// Save a note atomically (temp file + rename) and re-index it immediately.
    /// `Conflict` when `base_mtime` is set and the file changed (or vanished) since.
    pub fn write_note(&self, w: &NoteWrite) -> Result<NoteSaved> {
        let _files = self.note_file_operations.lock();
        let path = self.note_path(&w.id)?;
        let abs = self.root.join(&path);
        if let Some(base) = w.base_mtime {
            match fs::metadata(&abs) {
                Ok(meta) if mtime_ms(&meta) == base => {}
                Ok(meta) => {
                    return Err(StorageError::Conflict(format!(
                        "note {} changed on disk (editor based on mtime {base}, file is {})",
                        w.id,
                        mtime_ms(&meta)
                    )));
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    return Err(StorageError::Conflict(format!(
                        "note {} was deleted on disk",
                        w.id
                    )));
                }
                Err(e) => return Err(e.into()),
            }
        }
        atomic_write(&abs, w.text.as_bytes())?;
        self.apply(std::slice::from_ref(&abs), true)?;
        let mtime = mtime_ms(&fs::metadata(&abs)?);
        let title = self.indexed_title(&w.id)?;
        Ok(NoteSaved {
            id: w.id.clone(),
            title,
            mtime,
        })
    }

    fn indexed_title(&self, id: &NoteId) -> Result<String> {
        let reader = self.reader.lock();
        let mut stmt = reader.prepare_cached("SELECT title FROM notes WHERE id = ?1")?;
        match stmt.query_row(params![id.as_str()], |r| r.get(0)) {
            Ok(t) => Ok(t),
            Err(rusqlite::Error::QueryReturnedNoRows) => {
                Err(StorageError::NotFound(format!("note {id}")))
            }
            Err(e) => Err(e.into()),
        }
    }

    /// Create `<folder>/<slug of title>.md` (`-2`, `-3`, ... when taken) containing
    /// `# {title}`, index it and return it.
    pub fn create_note(&self, c: &NoteCreate) -> Result<NoteContent> {
        let _files = self.note_file_operations.lock();
        let title = c.title.split_whitespace().collect::<Vec<_>>().join(" ");
        if title.is_empty() {
            return Err(StorageError::Invalid("note title is empty".into()));
        }
        let folder = normalise_folder(c.folder.as_deref().unwrap_or("notes"))?;
        let budget = note_slug_budget(&folder)?;
        let slug = slugify(&title, MAX_SLUG_CHARS, budget);
        let dir = self.note_directory(&folder, true)?;
        let content = format!("# {title}\n\n");
        for n in 1_u32.. {
            let stem = if n == 1 {
                slug.clone()
            } else {
                format!("{slug}-{n}")
            };
            let id: NoteId = format!("{folder}/{stem}").parse()?;
            let abs = dir.join(format!("{stem}.md"));
            let file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&abs);
            match file {
                Ok(mut f) => {
                    f.write_all(content.as_bytes())?;
                    f.sync_all()?;
                    drop(f);
                    self.apply(std::slice::from_ref(&abs), true)?;
                    return self.read_note(&id);
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e.into()),
            }
        }
        Err(StorageError::Invalid("no free file name".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn needles(names: &[&str]) -> Vec<Vec<char>> {
        names
            .iter()
            .map(|n| n.chars().flat_map(char::to_lowercase).collect())
            .collect()
    }

    fn found(line: &str, names: &[&str]) -> Vec<String> {
        find_mentions(line, &needles(names))
            .into_iter()
            .map(|(s, e)| line.chars().skip(s).take(e - s).collect())
            .collect()
    }

    #[test]
    fn slugs() {
        let s = |t: &str| slugify(t, 80, 100);
        assert_eq!(s("Hello World"), "hello-world");
        assert_eq!(s("  Héllo,  Wörld: Ñandú!  "), "hello-world-nandu");
        assert_eq!(s("Straße & Øresund"), "strasse-oresund");
        assert_eq!(s("日本語 の ノート"), "日本語-の-ノート");
        assert_eq!(s("Привет мир"), "привет-мир");
        assert_eq!(s("???"), "untitled");
        assert_eq!(s("a_b.c/d"), "a-b-c-d");
        assert_eq!(s(&"x".repeat(200)).chars().count(), 80);
        assert_eq!(
            slugify("日本語日本語日本語", 80, 10).len(),
            9,
            "byte budget respected"
        );
        assert!(!slugify(&format!("{} y", "x".repeat(79)), 80, 100).ends_with('-'));
    }

    #[test]
    fn folders() {
        assert_eq!(normalise_folder("").expect("ok"), "notes");
        assert_eq!(normalise_folder(" /a\\b/ ").expect("ok"), "a/b");
        for bad in [
            "../x",
            "a/../b",
            "a//b",
            "./a",
            "C:/x",
            ".hidden",
            "a/.git",
            "node_modules",
            "my folder",
            "a/target",
        ] {
            assert!(
                matches!(normalise_folder(bad), Err(StorageError::Invalid(_))),
                "{bad}"
            );
        }
    }

    #[test]
    fn mentions_respect_word_boundaries_case_and_masks() {
        assert_eq!(
            found("Attention is all, ATTENTION!", &["attention"]),
            ["Attention", "ATTENTION"]
        );
        assert!(found("attentional", &["attention"]).is_empty());
        assert!(found("preattention", &["attention"]).is_empty());
        assert!(found("see [[Attention]] and ![[attention]]", &["attention"]).is_empty());
        assert!(found("use `attention` here", &["attention"]).is_empty());
        assert_eq!(found("[[x]] attention", &["attention"]), ["attention"]);
        assert_eq!(found("Café au lait, café", &["café"]), ["Café", "café"]);
        // Longest name wins, overlapping shorter name is not reported twice.
        assert_eq!(
            found(
                "Attention Is All You Need",
                &["attention is all you need", "attention"]
            ),
            ["Attention Is All You Need"]
        );
        assert_eq!(
            found("Ünïcode ÜNÏCODE", &["ünïcode"]),
            ["Ünïcode", "ÜNÏCODE"]
        );
    }

    #[test]
    fn atomic_write_replaces_and_leaves_no_temp_files() {
        let dir = tempfile::tempdir().expect("tmp");
        let f = dir.path().join("sub/n.md");
        atomic_write(&f, b"one").expect("write");
        atomic_write(&f, b"two").expect("overwrite");
        assert_eq!(fs::read_to_string(&f).expect("read"), "two");
        let names: Vec<_> = fs::read_dir(dir.path().join("sub"))
            .expect("ls")
            .map(|e| e.expect("e").file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["n.md"]);
    }
}
