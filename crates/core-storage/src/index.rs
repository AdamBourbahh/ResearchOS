//! SQLite cache index: incremental indexing of notes (`.md`) and bibliographies (`.bib`),
//! note listing and reading. Knowledge queries live in `knowledge.rs` / `graph.rs`.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};

use core_domain::{
    CommandEntry, IndexStats, NoteContent, NoteId, NoteSummary, Paper, SCHEMA_VERSION, UnixMillis,
};
use nucleo_matcher::{Config, Matcher};
use parking_lot::{Mutex, RwLock};
use rayon::prelude::*;
use rusqlite::{Connection, OpenFlags, params};
use walkdir::WalkDir;

use crate::bib::{self, BibRow};
use crate::extract::DocRow;
use crate::note::{self, NoteRow};
use crate::workspace::{canonical_path, strip_verbatim};
use crate::{Result, StorageError};

const SCHEMA_SQL: &str = include_str!("../../../schema/schema.sql");
const PROGRESS_EVERY: usize = 200;

/// Directory names that are never indexed or watched (besides any name starting with '.').
const SKIPPED_DIRS: [&str; 2] = ["node_modules", "target"];

pub(crate) fn is_skipped_dir_name(name: &str) -> bool {
    name.starts_with('.') || SKIPPED_DIRS.contains(&name)
}

/// True when any directory component of a workspace-relative path is skipped.
pub(crate) fn rel_is_ignored(rel: &str) -> bool {
    let mut parts = rel.split('/').peekable();
    while let Some(p) = parts.next() {
        if parts.peek().is_some() && is_skipped_dir_name(p) {
            return true;
        }
    }
    false
}

/// What an indexed file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FileKind {
    Note,
    Bib,
    /// Text, code or office file indexed for full-text search only (`files.kind = 'other'`,
    /// `search_docs.kind = 'file'`).
    Doc,
}

/// Top-level folders whose files belong to other indexers (their `files` rows carry their own
/// kinds), so they never become [`FileKind::Doc`].
const OWNED_FOLDERS: [&str; 3] = ["hypotheses/", "experiments/", "sota/"];

pub(crate) fn file_kind(rel: &str) -> Option<FileKind> {
    if rel.starts_with("hypotheses/") {
        return None;
    }
    if note::id_for_rel(rel).is_some() {
        Some(FileKind::Note)
    } else if bib::is_bib(rel) {
        Some(FileKind::Bib)
    } else if !OWNED_FOLDERS.iter().any(|f| rel.starts_with(f))
        && crate::extract::is_indexable_text(rel.rsplit('/').next().unwrap_or(rel))
    {
        Some(FileKind::Doc)
    } else {
        None
    }
}

enum Loaded {
    Note(NoteRow),
    Bib(BibRow),
    Doc(DocRow),
}

fn load_any(kind: FileKind, abs: &Path, rel: &str, mtime: i64, size: u64) -> Option<Loaded> {
    match kind {
        FileKind::Note => note::load(abs, rel, mtime, size).map(Loaded::Note),
        FileKind::Bib => bib::load(abs, rel, mtime, size).map(Loaded::Bib),
        FileKind::Doc => crate::extract::load_doc(abs, rel, mtime, size).map(Loaded::Doc),
    }
}

/// A note in the in-memory title cache used for fuzzy matching and completion.
pub(crate) struct NoteEntry {
    pub id: String,
    pub title: String,
    /// Lowercased frontmatter aliases.
    pub aliases: Vec<String>,
    pub updated: UnixMillis,
}

impl AsRef<str> for NoteEntry {
    fn as_ref(&self) -> &str {
        &self.title
    }
}

#[derive(Default)]
pub(crate) struct TitleCache {
    pub entries: Vec<NoteEntry>,
    by_id: HashMap<String, usize>,
}

impl TitleCache {
    fn upsert(&mut self, id: String, title: String, aliases: Vec<String>, updated: UnixMillis) {
        match self.by_id.get(&id) {
            Some(&i) => {
                let e = &mut self.entries[i];
                e.title = title;
                e.aliases = aliases;
                e.updated = updated;
            }
            None => {
                self.by_id.insert(id.clone(), self.entries.len());
                self.entries.push(NoteEntry {
                    id,
                    title,
                    aliases,
                    updated,
                });
            }
        }
    }

    fn remove(&mut self, id: &str) {
        if let Some(i) = self.by_id.remove(id) {
            self.entries.swap_remove(i);
            if let Some(moved) = self.entries.get(i) {
                self.by_id.insert(moved.id.clone(), i);
            }
        }
    }
}

/// A paper in the in-memory completion cache (most recently updated `.bib` first).
pub(crate) struct PaperEntry {
    pub cite_key: String,
    pub title: String,
    /// `Paper::label()`, e.g. "Vaswani et al. (2017)".
    pub label: String,
    pub first_author: String,
}

pub struct Index {
    pub(crate) root: PathBuf,
    /// Root as a `/`-separated string without trailing slash (for prefix matching).
    root_norm: String,
    pub(crate) writer: Mutex<Connection>,
    pub(crate) reader: Mutex<Connection>,
    pub(crate) note_file_operations: Mutex<()>,
    pub(crate) titles: RwLock<TitleCache>,
    pub(crate) papers: RwLock<Vec<PaperEntry>>,
    pub(crate) commands: RwLock<Vec<CommandEntry>>,
    pub(crate) matcher: Mutex<Matcher>,
}

impl fmt::Debug for Index {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Index").field("root", &self.root).finish()
    }
}

pub(crate) fn mtime_ms(meta: &fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

fn apply_pragmas(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "PRAGMA synchronous = NORMAL;
         PRAGMA foreign_keys = ON;
         PRAGMA temp_store = MEMORY;
         PRAGMA mmap_size = 268435456;
         PRAGMA cache_size = -16000;",
    )
}

fn remove_db_files(db: &Path) {
    for suffix in ["", "-wal", "-shm"] {
        let mut p = db.as_os_str().to_owned();
        p.push(suffix);
        // Best effort: a stale file that cannot be removed will make the next open fail loudly.
        let _ = fs::remove_file(PathBuf::from(p));
    }
}

/// True when `db` exists and holds the current schema version.
fn db_is_current(db: &Path) -> bool {
    if !db.exists() {
        return false;
    }
    Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .and_then(|c| c.query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0)))
        .is_ok_and(|v| v == SCHEMA_VERSION)
}

fn open_writer(db: &Path) -> Result<Connection> {
    let conn = Connection::open(db)?;
    conn.execute_batch(SCHEMA_SQL)?;
    apply_pragmas(&conn)?;
    Ok(conn)
}

/// Outcome of looking at one changed path.
enum Probe {
    Unchanged,
    Load(Box<Loaded>),
    Remove,
}

impl Index {
    /// Open (or create/rebuild) the cache for the workspace at `root`.
    pub fn open(root: &Path) -> Result<Self> {
        let root = canonical_path(root);
        let cache_dir = crate::cache::cache_dir(&root);
        let legacy = root.join(".researchos").join("cache");
        if cache_dir != legacy && legacy.is_dir() {
            // A cache from before caches moved per device; inside a synced folder it would
            // travel to other devices. It is rebuildable, so it just goes.
            let _ = fs::remove_dir_all(&legacy);
        }
        fs::create_dir_all(&cache_dir)?;
        let db = cache_dir.join("index.db");
        if db.exists() && !db_is_current(&db) {
            remove_db_files(&db);
        }
        let writer = if db.exists() {
            let conn = Connection::open(&db)?;
            apply_pragmas(&conn)?;
            conn
        } else {
            open_writer(&db)?
        };
        let reader = Connection::open_with_flags(
            &db,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        apply_pragmas(&reader)?;

        let mut cache = TitleCache::default();
        {
            let mut aliases: HashMap<String, Vec<String>> = HashMap::new();
            let mut stmt =
                reader.prepare("SELECT note_id, key FROM note_keys WHERE rank = 3 ORDER BY key")?;
            for row in
                stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            {
                let (id, key) = row?;
                aliases.entry(id).or_default().push(key);
            }
            let mut stmt = reader.prepare("SELECT id, title, updated_ms FROM notes")?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            })?;
            for row in rows {
                let (id, title, updated) = row?;
                let a = aliases.remove(&id).unwrap_or_default();
                cache.upsert(id, title, a, updated);
            }
        }
        let root_norm = strip_verbatim(&root.to_string_lossy())
            .replace('\\', "/")
            .trim_end_matches('/')
            .to_owned();
        let index = Self {
            root,
            root_norm,
            writer: Mutex::new(writer),
            reader: Mutex::new(reader),
            note_file_operations: Mutex::new(()),
            titles: RwLock::new(cache),
            papers: RwLock::new(Vec::new()),
            commands: RwLock::new(Vec::new()),
            matcher: Mutex::new(Matcher::new(Config::DEFAULT)),
        };
        index.reload_papers()?;
        Ok(index)
    }

    /// Workspace-relative `/`-separated path of `p`, or `None` when outside the root.
    pub(crate) fn relativise(&self, p: &Path) -> Option<String> {
        let s = strip_verbatim(&p.to_string_lossy()).replace('\\', "/");
        let n = self.root_norm.len();
        let head = s.get(..n)?;
        let same = if cfg!(windows) {
            head.eq_ignore_ascii_case(&self.root_norm)
        } else {
            head == self.root_norm
        };
        if !same {
            return None;
        }
        let rest = s[n..].strip_prefix('/')?;
        (!rest.is_empty()).then(|| rest.to_owned())
    }

    /// Rebuild the in-memory paper cache from the `papers` table.
    fn reload_papers(&self) -> Result<()> {
        let rows: Vec<(String, i64)> = {
            let reader = self.reader.lock();
            let mut stmt = reader.prepare_cached(
                "SELECT p.json, f.mtime_ms FROM papers p JOIN files f ON f.path = p.bib_path",
            )?;
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?
        };
        let mut entries: Vec<(i64, PaperEntry)> = Vec::with_capacity(rows.len());
        for (json, updated) in rows {
            let Ok(p) = serde_json::from_str::<Paper>(&json) else {
                continue;
            };
            entries.push((
                updated,
                PaperEntry {
                    cite_key: p.cite_key.to_string(),
                    title: p.title.clone(),
                    label: p.label(),
                    first_author: p
                        .authors
                        .first()
                        .map(|a| a.family.clone())
                        .unwrap_or_default(),
                },
            ));
        }
        entries.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cite_key.cmp(&b.1.cite_key)));
        *self.papers.write() = entries.into_iter().map(|(_, e)| e).collect();
        Ok(())
    }

    /// Scan the whole workspace: index new/changed notes and `.bib` files, drop vanished ones.
    pub fn full_scan(&self, progress: &mut dyn FnMut(u32, u32)) -> Result<IndexStats> {
        let _files = self.note_file_operations.lock();
        let started = Instant::now();
        let mut writer = self.writer.lock();
        let known: HashMap<String, (i64, i64)> = {
            let mut stmt = writer.prepare_cached(
                "SELECT path, mtime_ms, size FROM files WHERE kind IN ('note', 'bib', 'other')",
            )?;
            stmt.query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?
                .collect::<rusqlite::Result<_>>()?
        };

        let walker = WalkDir::new(&self.root).into_iter().filter_entry(|e| {
            e.depth() == 0
                || !(e.file_type().is_dir()
                    && is_skipped_dir_name(&e.file_name().to_string_lossy()))
        });
        let mut seen: HashSet<String> = HashSet::new();
        let mut changed: Vec<(PathBuf, String, FileKind, i64, u64)> = Vec::new();
        for entry in walker.filter_map(std::result::Result::ok) {
            if !entry.file_type().is_file() {
                continue;
            }
            let Some(rel) = self.relativise(entry.path()) else {
                continue;
            };
            let Some(kind) = file_kind(&rel) else {
                continue;
            };
            let Ok(meta) = entry.metadata() else { continue };
            let (mtime, size) = (mtime_ms(&meta), meta.len());
            let unchanged = known
                .get(&rel)
                .is_some_and(|&(m, s)| m == mtime && u64::try_from(s).is_ok_and(|s| s == size));
            seen.insert(rel.clone());
            if !unchanged {
                changed.push((entry.into_path(), rel, kind, mtime, size));
            }
        }
        let removals: Vec<String> = known
            .keys()
            .filter(|p| !seen.contains(*p))
            .cloned()
            .collect();

        let total = u32::try_from(changed.len()).unwrap_or(u32::MAX);
        let tx = writer.transaction()?;
        let mut applied: Vec<(String, String, Vec<String>, i64)> = Vec::new();
        let mut papers_dirty = false;
        let mut indexed = 0_u32;
        let mut done = 0_usize;
        for chunk in changed.chunks(PROGRESS_EVERY) {
            let parsed: Vec<Loaded> = chunk
                .par_iter()
                .filter_map(|(abs, rel, kind, m, s)| load_any(*kind, abs, rel, *m, *s))
                .collect();
            for l in &parsed {
                write_loaded(&tx, l)?;
                match l {
                    Loaded::Note(n) => {
                        applied.push((n.id.clone(), n.title.clone(), alias_keys(n), n.mtime_ms))
                    }
                    Loaded::Bib(_) => papers_dirty = true,
                    Loaded::Doc(_) => {}
                }
            }
            indexed += u32::try_from(parsed.len()).unwrap_or(u32::MAX);
            done += chunk.len();
            progress(u32::try_from(done).unwrap_or(u32::MAX), total);
        }
        let mut removed = 0_u32;
        let mut gone_ids = Vec::new();
        for rel in &removals {
            match remove_file(&tx, rel)? {
                Some(FileKind::Note) => {
                    removed += 1;
                    gone_ids.extend(note::id_for_rel(rel));
                }
                Some(FileKind::Bib) => {
                    removed += 1;
                    papers_dirty = true;
                }
                Some(FileKind::Doc) => removed += 1,
                None => {}
            }
        }
        crate::planner::resolve_pending_links(&tx)?;
        tx.commit()?;
        if changed.is_empty() {
            progress(0, 0);
        }
        drop(writer);
        // Best-effort housekeeping: a damaged tag file is reported where tags are used.
        let _ = crate::file_tags::prune(&self.root);

        {
            let mut cache = self.titles.write();
            for (id, title, aliases, updated) in applied {
                cache.upsert(id, title, aliases, updated);
            }
            for id in gone_ids {
                cache.remove(&id);
            }
        }
        if papers_dirty {
            self.reload_papers()?;
        }
        let mut stats = self.stats()?;
        stats.indexed = indexed;
        stats.removed = removed;
        stats.elapsed_ms = u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX);
        Ok(stats)
    }

    /// Re-index the given absolute paths (from the watcher or after an in-app write):
    /// existing notes / `.bib` files are re-read unless their mtime and size match the index,
    /// missing ones removed, directories expanded.
    pub fn apply_changes(&self, paths: &[PathBuf]) -> Result<IndexStats> {
        let _files = self.note_file_operations.lock();
        #[cfg(windows)]
        {
            // A case-only rename leaves both spellings addressable while notify reports both.
            let mut observed = Vec::with_capacity(paths.len());
            let mut removed = Vec::new();
            for path in paths {
                if let Ok(actual) = fs::canonicalize(path)
                    && let (Some(old), Some(new)) =
                        (self.relativise(path), self.relativise(&actual))
                    && old != new
                    && old.to_lowercase() == new.to_lowercase()
                {
                    if actual.is_dir() {
                        removed.extend(self.paths_under(&old)?);
                    } else {
                        removed.push(old);
                    }
                    observed.push(actual);
                } else {
                    observed.push(path.clone());
                }
            }
            self.apply_with_removals(&observed, false, removed)
        }
        #[cfg(not(windows))]
        self.apply(paths, false)
    }

    /// [`Index::apply_changes`]; with `force`, files whose mtime and size match the index are
    /// re-read anyway (used right after this process wrote them).
    pub(crate) fn apply(&self, paths: &[PathBuf], force: bool) -> Result<IndexStats> {
        self.apply_with_removals(paths, force, Vec::new())
    }

    pub(crate) fn apply_with_removals(
        &self,
        paths: &[PathBuf],
        force: bool,
        mut removals: Vec<String>,
    ) -> Result<IndexStats> {
        let started = Instant::now();
        let mut upserts: Vec<Loaded> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();

        for p in paths {
            let Some(rel) = self.relativise(p) else {
                continue;
            };
            if rel_is_ignored(&rel) || !seen.insert(rel.clone()) {
                continue;
            }
            match fs::metadata(p) {
                Ok(meta) if meta.is_dir() => {
                    if rel.rsplit('/').next().is_some_and(is_skipped_dir_name) {
                        continue;
                    }
                    let walker = WalkDir::new(p).into_iter().filter_entry(|e| {
                        e.depth() == 0
                            || !(e.file_type().is_dir()
                                && is_skipped_dir_name(&e.file_name().to_string_lossy()))
                    });
                    for entry in walker.filter_map(std::result::Result::ok) {
                        if !entry.file_type().is_file() {
                            continue;
                        }
                        if let Some(r) = self.relativise(entry.path())
                            && seen.insert(r.clone())
                        {
                            match self.probe(entry.path(), &r, force)? {
                                Probe::Load(l) => upserts.push(*l),
                                Probe::Unchanged | Probe::Remove => {}
                            }
                        }
                    }
                }
                Ok(_) => match self.probe(p, &rel, force)? {
                    Probe::Load(l) => upserts.push(*l),
                    Probe::Remove => removals.push(rel),
                    Probe::Unchanged => {}
                },
                Err(_) => {
                    if file_kind(&rel).is_some() {
                        removals.push(rel);
                    } else {
                        removals.extend(self.paths_under(&rel)?);
                    }
                }
            }
        }

        let mut writer = self.writer.lock();
        let tx = writer.transaction()?;
        for l in &upserts {
            write_loaded(&tx, l)?;
        }
        let mut removed = 0_u32;
        let mut gone_ids = Vec::new();
        let mut papers_dirty = upserts.iter().any(|l| matches!(l, Loaded::Bib(_)));
        for rel in &removals {
            match remove_file(&tx, rel)? {
                Some(FileKind::Note) => {
                    removed += 1;
                    gone_ids.extend(note::id_for_rel(rel));
                }
                Some(FileKind::Bib) => {
                    removed += 1;
                    papers_dirty = true;
                }
                Some(FileKind::Doc) => removed += 1,
                None => {}
            }
        }
        crate::planner::resolve_pending_links(&tx)?;
        tx.commit()?;
        drop(writer);

        {
            let mut cache = self.titles.write();
            for l in &upserts {
                if let Loaded::Note(n) = l {
                    cache.upsert(n.id.clone(), n.title.clone(), alias_keys(n), n.mtime_ms);
                }
            }
            for id in gone_ids {
                cache.remove(&id);
            }
        }
        if papers_dirty {
            self.reload_papers()?;
        }
        let mut stats = self.stats()?;
        stats.indexed = u32::try_from(upserts.len()).unwrap_or(u32::MAX);
        stats.removed = removed;
        stats.elapsed_ms = u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX);
        Ok(stats)
    }

    /// Decide what to do with the file at `abs` (workspace path `rel`).
    fn probe(&self, abs: &Path, rel: &str, force: bool) -> Result<Probe> {
        let Some(kind) = file_kind(rel) else {
            return Ok(Probe::Unchanged);
        };
        let Ok(meta) = fs::metadata(abs) else {
            return Ok(Probe::Remove);
        };
        let (mtime, size) = (mtime_ms(&meta), meta.len());
        if !force && self.is_unchanged(rel, mtime, size)? {
            return Ok(Probe::Unchanged);
        }
        Ok(load_any(kind, abs, rel, mtime, size)
            .map_or(Probe::Remove, |loaded| Probe::Load(Box::new(loaded))))
    }

    /// True when the index already holds `rel` with exactly this mtime and size.
    fn is_unchanged(&self, rel: &str, mtime: i64, size: u64) -> Result<bool> {
        let reader = self.reader.lock();
        let mut stmt = reader.prepare_cached("SELECT mtime_ms, size FROM files WHERE path = ?1")?;
        let row = stmt.query_row(params![rel], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
        });
        match row {
            Ok((m, s)) => Ok(m == mtime && u64::try_from(s).is_ok_and(|s| s == size)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(false),
            Err(e) => Err(e.into()),
        }
    }

    /// Indexed note / bib paths below the (possibly vanished) directory `rel`.
    pub(crate) fn paths_under(&self, rel: &str) -> Result<Vec<String>> {
        let reader = self.reader.lock();
        let mut stmt = reader.prepare_cached(
            "SELECT path FROM files WHERE kind IN ('note', 'bib', 'other') AND path >= ?1 AND path < ?2",
        )?;
        let lo = format!("{rel}/");
        let hi = format!("{rel}0"); // '0' is the char after '/'
        let rows = stmt.query_map(params![lo, hi], |r| r.get::<_, String>(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Replace the palette commands ranked together with entities.
    pub fn set_commands(&self, cmds: Vec<CommandEntry>) {
        *self.commands.write() = cmds;
    }

    /// All indexed notes sorted by path.
    pub fn list_notes(&self) -> Result<Vec<NoteSummary>> {
        let reader = self.reader.lock();
        let mut stmt =
            reader.prepare_cached("SELECT id, title, path, updated_ms FROM notes ORDER BY path")?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, title, path, updated) = row?;
            if let Ok(id) = NoteId::try_from(id) {
                out.push(NoteSummary {
                    id,
                    title,
                    path,
                    updated,
                });
            }
        }
        Ok(out)
    }

    /// Workspace-relative path of an indexed note.
    pub(crate) fn note_path(&self, id: &NoteId) -> Result<String> {
        let reader = self.reader.lock();
        let mut stmt = reader.prepare_cached("SELECT path FROM notes WHERE id = ?1")?;
        match stmt.query_row(params![id.as_str()], |r| r.get(0)) {
            Ok(p) => Ok(p),
            Err(rusqlite::Error::QueryReturnedNoRows) => {
                Err(StorageError::NotFound(format!("note {id}")))
            }
            Err(e) => Err(e.into()),
        }
    }

    /// Read a note from disk now.
    pub fn read_note(&self, id: &NoteId) -> Result<NoteContent> {
        let path = self.note_path(id)?;
        let abs = self.root.join(&path);
        let gone = |e: std::io::Error| {
            if e.kind() == std::io::ErrorKind::NotFound {
                StorageError::NotFound(format!("note {id} (file gone)"))
            } else {
                e.into()
            }
        };
        let bytes = fs::read(&abs).map_err(gone)?;
        let mtime = mtime_ms(&fs::metadata(&abs).map_err(gone)?);
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let title = core_parse::parse_note(&text)
            .title
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| note::stem_of(id.as_str()).to_owned());
        Ok(NoteContent {
            id: id.clone(),
            title,
            path,
            text,
            mtime,
        })
    }

    /// Counts of indexed files and notes (`indexed`/`removed`/`elapsed_ms` are zero).
    pub fn stats(&self) -> Result<IndexStats> {
        let reader = self.reader.lock();
        let files: u32 = reader.query_row("SELECT count(*) FROM files", [], |r| r.get(0))?;
        let notes: u32 = reader.query_row("SELECT count(*) FROM notes", [], |r| r.get(0))?;
        Ok(IndexStats {
            files,
            notes,
            ..IndexStats::default()
        })
    }
}

/// Lowercased aliases of a note as stored in `note_keys` (rank 3 only).
fn alias_keys(n: &NoteRow) -> Vec<String> {
    note::note_keys(&n.id, &n.title, &n.aliases)
        .into_iter()
        .filter_map(|(k, rank)| (rank == 3).then_some(k))
        .collect()
}

fn write_loaded(tx: &Connection, l: &Loaded) -> Result<()> {
    match l {
        Loaded::Note(n) => write_note(tx, n),
        Loaded::Bib(b) => write_bib(tx, b),
        Loaded::Doc(d) => write_doc(tx, d),
    }
}

fn write_doc(tx: &Connection, d: &DocRow) -> Result<()> {
    upsert_file(
        tx,
        &d.rel,
        "other",
        d.mtime_ms,
        i64::try_from(d.size).unwrap_or(i64::MAX),
    )?;
    tx.prepare_cached(
        "INSERT INTO search_docs(kind, ref_id, title, body) VALUES ('file', ?1, ?2, ?3)
         ON CONFLICT(kind, ref_id) DO UPDATE SET title = excluded.title, body = excluded.body",
    )?
    .execute(params![d.rel, d.title, d.body])?;
    Ok(())
}

fn upsert_file(tx: &Connection, rel: &str, kind: &str, mtime_ms: i64, size: i64) -> Result<()> {
    tx.prepare_cached(
        "INSERT INTO files(path, kind, mtime_ms, size, hash) VALUES (?1, ?2, ?3, ?4, NULL)
         ON CONFLICT(path) DO UPDATE SET kind = excluded.kind, mtime_ms = excluded.mtime_ms,
           size = excluded.size, hash = NULL",
    )?
    .execute(params![rel, kind, mtime_ms, size])?;
    Ok(())
}

fn write_note(tx: &Connection, n: &NoteRow) -> Result<()> {
    upsert_file(tx, &n.rel, "note", n.mtime_ms, n.size)?;
    tx.prepare_cached(
        "INSERT INTO notes(id, path, title, updated_ms) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(id) DO UPDATE SET path = excluded.path, title = excluded.title,
           updated_ms = excluded.updated_ms",
    )?
    .execute(params![n.id, n.rel, n.title, n.mtime_ms])?;
    crate::study::write_cards(tx, n)?;
    crate::note_views::write_properties(tx, n)?;
    crate::planner::write_task(tx, n)?;

    tx.prepare_cached("DELETE FROM links WHERE src = ?1")?
        .execute(params![n.rel])?;
    tx.prepare_cached("DELETE FROM note_keys WHERE note_id = ?1")?
        .execute(params![n.id])?;
    tx.prepare_cached("DELETE FROM tags WHERE note_id = ?1")?
        .execute(params![n.id])?;

    if !n.links.is_empty() {
        let mut stmt = tx.prepare_cached(
            "INSERT OR IGNORE INTO links(src, dst, dst_key, kind, line, col, heading, context)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        )?;
        for l in &n.links {
            stmt.execute(params![
                n.rel,
                l.dst,
                note::target_key(&l.dst),
                l.kind.as_str(),
                l.line,
                l.col,
                l.heading,
                l.context
            ])?;
        }
    }
    {
        let mut stmt = tx.prepare_cached(
            "INSERT OR IGNORE INTO note_keys(key, note_id, rank) VALUES (?1, ?2, ?3)",
        )?;
        for (key, rank) in note::note_keys(&n.id, &n.title, &n.aliases) {
            stmt.execute(params![key, n.id, rank])?;
        }
    }
    if !n.tags.is_empty() {
        let mut stmt =
            tx.prepare_cached("INSERT OR IGNORE INTO tags(note_id, tag) VALUES (?1, ?2)")?;
        for t in &n.tags {
            stmt.execute(params![n.id, t.to_lowercase()])?;
        }
    }
    tx.prepare_cached(
        "INSERT INTO search_docs(kind, ref_id, title, body) VALUES ('note', ?1, ?2, ?3)
         ON CONFLICT(kind, ref_id) DO UPDATE SET title = excluded.title, body = excluded.body",
    )?
    .execute(params![n.id, n.title, n.body])?;
    Ok(())
}

/// Searchable text of a paper: authors, venue and abstract.
pub(crate) fn paper_body(p: &Paper) -> String {
    let mut body = String::new();
    for a in &p.authors {
        if !body.is_empty() {
            body.push_str(", ");
        }
        if let Some(g) = &a.given {
            body.push_str(g);
            body.push(' ');
        }
        body.push_str(&a.family);
    }
    for extra in [
        Some(p.cite_key.as_str()),
        p.doi.as_deref(),
        p.arxiv_id.as_deref(),
        p.venue.as_deref(),
        p.abstract_text.as_deref(),
    ]
    .into_iter()
    .flatten()
    {
        if !body.is_empty() {
            body.push('\n');
        }
        body.push_str(extra);
    }
    body
}

fn write_bib(tx: &Connection, b: &BibRow) -> Result<()> {
    upsert_file(tx, &b.rel, "bib", b.mtime_ms, b.size)?;
    let old: Vec<String> = {
        let mut stmt = tx.prepare_cached("SELECT cite_key FROM papers WHERE bib_path = ?1")?;
        stmt.query_map(params![b.rel], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?
    };
    let mut keep: HashSet<&str> = HashSet::with_capacity(b.papers.len());
    for p in &b.papers {
        let key = p.cite_key.as_str();
        keep.insert(key);
        let json = serde_json::to_string(p)?;
        // Unchanged entries are skipped entirely: an FTS row update re-tokenises the
        // document, and saving one entry of a large .bib must stay cheap.
        let unchanged = tx
            .prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM papers WHERE cite_key = ?1 AND bib_path = ?2 AND json = ?3)",
            )?
            .query_row(params![key, b.rel, json], |r| r.get::<_, bool>(0))?;
        if unchanged {
            continue;
        }
        tx.prepare_cached(
            "INSERT INTO papers(cite_key, title, year, venue, doi, arxiv_id, pdf_path, bib_path, json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(cite_key) DO UPDATE SET title = excluded.title, year = excluded.year,
               venue = excluded.venue, doi = excluded.doi, arxiv_id = excluded.arxiv_id,
               pdf_path = excluded.pdf_path, bib_path = excluded.bib_path, json = excluded.json",
        )?
        .execute(params![
            key,
            p.title,
            p.year,
            p.venue,
            p.doi,
            p.arxiv_id,
            p.pdf_path,
            b.rel,
            json
        ])?;
        // Metadata only: PDF full text is a separate document owned by the PDF indexer.
        tx.prepare_cached(
            "INSERT INTO search_docs(kind, ref_id, title, body) VALUES ('paper', ?1, ?2, ?3)
             ON CONFLICT(kind, ref_id) DO UPDATE SET title = excluded.title, body = excluded.body",
        )?
        .execute(params![key, p.title, paper_body(p)])?;
    }
    for key in old.iter().filter(|k| !keep.contains(k.as_str())) {
        let deleted = tx
            .prepare_cached("DELETE FROM papers WHERE cite_key = ?1 AND bib_path = ?2")?
            .execute(params![key, b.rel])?;
        if deleted > 0 {
            tx.prepare_cached("DELETE FROM search_docs WHERE kind = 'paper' AND ref_id = ?1")?
                .execute(params![key])?;
        }
    }
    Ok(())
}

/// Remove an indexed file by relative path; returns its kind when a file row existed.
fn remove_file(tx: &Connection, rel: &str) -> Result<Option<FileKind>> {
    let kind = file_kind(rel);
    match kind {
        Some(FileKind::Note) => {
            if let Some(id) = note::id_for_rel(rel) {
                tx.prepare_cached("DELETE FROM search_docs WHERE kind = 'note' AND ref_id = ?1")?
                    .execute(params![id])?;
            }
        }
        Some(FileKind::Bib) => {
            tx.prepare_cached(
                "DELETE FROM search_docs WHERE kind = 'paper' AND ref_id IN
                 (SELECT cite_key FROM papers WHERE bib_path = ?1)",
            )?
            .execute(params![rel])?;
        }
        Some(FileKind::Doc) => {
            tx.prepare_cached("DELETE FROM search_docs WHERE kind = 'file' AND ref_id = ?1")?
                .execute(params![rel])?;
        }
        None => {}
    }
    let n = tx
        .prepare_cached("DELETE FROM files WHERE path = ?1")?
        .execute(params![rel])?;
    Ok((n > 0).then_some(kind).flatten())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    pub(crate) fn write(root: &Path, rel: &str, text: &str) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().expect("parent")).expect("mkdir");
        fs::write(p, text).expect("write");
    }

    fn scan(idx: &Index) -> IndexStats {
        idx.full_scan(&mut |_, _| {}).expect("scan")
    }

    #[test]
    fn full_scan_indexes_and_skips_ignored() {
        let dir = tempfile::tempdir().expect("tmp");
        let r = dir.path();
        write(r, "notes/attention.md", "---\ntitle: Attention\n---\nbody");
        write(r, "deep/er/x.MD", "# Upper ext");
        write(r, "readme.dat", "not a note");
        write(r, ".git/hidden.md", "# git");
        write(r, ".researchos/cache/x.md", "# cache");
        write(r, ".obsidian/n.md", "# dot");
        write(r, "node_modules/p/n.md", "# nm");
        write(r, "target/t.md", "# target");
        write(r, "bad name.md", "# invalid id");
        let idx = Index::open(r).expect("open");
        let stats = scan(&idx);
        assert_eq!((stats.notes, stats.files, stats.indexed), (2, 2, 2));
        let notes = idx.list_notes().expect("list");
        let ids: Vec<_> = notes.iter().map(|n| n.id.as_str()).collect();
        assert_eq!(ids, ["deep/er/x", "notes/attention"]);
        assert_eq!(notes[1].title, "Attention");
        assert_eq!(notes[1].path, "notes/attention.md");
    }

    #[test]
    fn rescan_skips_unchanged_and_removes_deleted() {
        let dir = tempfile::tempdir().expect("tmp");
        let r = dir.path();
        write(r, "a.md", "# A");
        write(r, "b.md", "# B");
        let idx = Index::open(r).expect("open");
        assert_eq!(scan(&idx).indexed, 2);
        let again = scan(&idx);
        assert_eq!((again.indexed, again.removed, again.notes), (0, 0, 2));
        fs::remove_file(r.join("a.md")).expect("rm");
        let after = scan(&idx);
        assert_eq!((after.indexed, after.removed, after.notes), (0, 1, 1));
        assert_eq!(idx.list_notes().expect("list").len(), 1);
        let hits = idx
            .search(&core_domain::SearchQuery::new("A"))
            .expect("search");
        assert!(hits.iter().all(|h| h.ref_id != "a"));
    }

    #[test]
    fn rescan_picks_up_modification() {
        let dir = tempfile::tempdir().expect("tmp");
        let r = dir.path();
        write(r, "a.md", "# Old");
        let idx = Index::open(r).expect("open");
        scan(&idx);
        write(r, "a.md", "# Brand New Title, longer");
        let s = scan(&idx);
        assert_eq!(s.indexed, 1);
        assert_eq!(
            idx.list_notes().expect("list")[0].title,
            "Brand New Title, longer"
        );
    }

    #[test]
    fn progress_is_reported() {
        let dir = tempfile::tempdir().expect("tmp");
        for i in 0..450 {
            write(dir.path(), &format!("n{i}.md"), "# x");
        }
        let idx = Index::open(dir.path()).expect("open");
        let mut calls = Vec::new();
        idx.full_scan(&mut |d, t| calls.push((d, t))).expect("scan");
        assert_eq!(calls.last(), Some(&(450, 450)));
        assert!(calls.len() <= 4, "{calls:?}");
        let mut empty = Vec::new();
        idx.full_scan(&mut |d, t| empty.push((d, t))).expect("scan");
        assert_eq!(empty, [(0, 0)]);
    }

    #[test]
    fn apply_changes_add_modify_delete() {
        let dir = tempfile::tempdir().expect("tmp");
        let r = dir.path();
        let idx = Index::open(r).expect("open");
        write(r, "a.md", "# First");
        let abs = idx.root.join("a.md");
        let s = idx.apply_changes(std::slice::from_ref(&abs)).expect("add");
        assert_eq!((s.indexed, s.removed, s.notes), (1, 0, 1));
        write(r, "a.md", "# Second");
        idx.apply_changes(std::slice::from_ref(&abs))
            .expect("modify");
        assert_eq!(idx.list_notes().expect("list")[0].title, "Second");
        fs::remove_file(&abs).expect("rm");
        let s = idx.apply_changes(&[abs]).expect("delete");
        assert_eq!((s.indexed, s.removed, s.notes), (0, 1, 0));
    }

    #[test]
    fn apply_changes_ignores_outside_ignored_and_non_md() {
        let dir = tempfile::tempdir().expect("tmp");
        let outside = tempfile::tempdir().expect("tmp2");
        let r = dir.path();
        let idx = Index::open(r).expect("open");
        write(r, ".git/x.md", "# x");
        write(r, "node_modules/n.md", "# nm");
        write(r, "t.dat", "x");
        write(outside.path(), "o.md", "# o");
        let s = idx
            .apply_changes(&[
                idx.root.join(".git/x.md"),
                idx.root.join("t.dat"),
                idx.root.join(".git"),
                idx.root.join("node_modules"),
                outside.path().join("o.md"),
            ])
            .expect("apply");
        assert_eq!((s.indexed, s.removed, s.notes), (0, 0, 0));
    }

    #[test]
    fn apply_changes_handles_directories() {
        let dir = tempfile::tempdir().expect("tmp");
        let r = dir.path();
        let idx = Index::open(r).expect("open");
        write(r, "d/a.md", "# A");
        write(r, "d/sub/b.md", "# B");
        let s = idx.apply_changes(&[idx.root.join("d")]).expect("dir add");
        assert_eq!(s.indexed, 2);
        fs::remove_dir_all(r.join("d")).expect("rm");
        let s = idx.apply_changes(&[idx.root.join("d")]).expect("dir rm");
        assert_eq!((s.removed, s.notes), (2, 0));
        assert!(idx.list_notes().expect("list").is_empty());
    }

    #[test]
    fn read_note_reads_disk_and_reports_missing() {
        let dir = tempfile::tempdir().expect("tmp");
        let r = dir.path();
        write(r, "n/x.md", "# Title X\nhello");
        let idx = Index::open(r).expect("open");
        scan(&idx);
        let id: NoteId = "n/x".parse().expect("id");
        let c = idx.read_note(&id).expect("read");
        assert_eq!((c.title.as_str(), c.path.as_str()), ("Title X", "n/x.md"));
        assert_eq!(c.text, "# Title X\nhello");
        write(r, "n/x.md", "# Edited\nlive");
        assert_eq!(idx.read_note(&id).expect("read").text, "# Edited\nlive");
        let unknown: NoteId = "nope".parse().expect("id");
        assert!(matches!(
            idx.read_note(&unknown),
            Err(StorageError::NotFound(_))
        ));
        fs::remove_file(r.join("n/x.md")).expect("rm");
        assert!(matches!(idx.read_note(&id), Err(StorageError::NotFound(_))));
    }

    #[test]
    fn persisted_cache_survives_reopen_and_loads_titles() {
        let dir = tempfile::tempdir().expect("tmp");
        write(dir.path(), "a.md", "# Persisted");
        {
            let idx = Index::open(dir.path()).expect("open");
            scan(&idx);
        }
        let idx = Index::open(dir.path()).expect("reopen");
        assert_eq!(idx.stats().expect("stats").notes, 1);
        assert_eq!(scan(&idx).indexed, 0);
        let hits = idx
            .search(&core_domain::SearchQuery::new("persist"))
            .expect("search");
        assert_eq!(hits[0].ref_id, "a");
    }

    #[test]
    fn schema_version_mismatch_rebuilds() {
        let dir = tempfile::tempdir().expect("tmp");
        write(dir.path(), "a.md", "# A");
        {
            let idx = Index::open(dir.path()).expect("open");
            scan(&idx);
        }
        let db = dir.path().join(".researchos/cache/index.db");
        {
            let c = Connection::open(&db).expect("raw");
            c.execute_batch("PRAGMA user_version = 999;").expect("set");
        }
        let idx = Index::open(dir.path()).expect("reopen");
        assert_eq!(
            idx.stats().expect("stats").notes,
            0,
            "cache was rebuilt empty"
        );
        let v: u32 = Connection::open(&db)
            .expect("raw")
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .expect("v");
        assert_eq!(v, SCHEMA_VERSION);
        assert_eq!(scan(&idx).indexed, 1);
    }

    #[test]
    fn garbage_db_file_is_recreated() {
        let dir = tempfile::tempdir().expect("tmp");
        let cache = dir.path().join(".researchos/cache");
        fs::create_dir_all(&cache).expect("mkdir");
        fs::write(cache.join("index.db"), vec![7_u8; 4096]).expect("garbage");
        let idx = Index::open(dir.path()).expect("open");
        assert_eq!(idx.stats().expect("stats").notes, 0);
    }

    #[test]
    fn index_is_send_and_sync() {
        fn check<T: Send + Sync>() {}
        check::<Index>();
    }

    #[test]
    fn ignored_rel_paths() {
        assert!(rel_is_ignored(".git/x.md"));
        assert!(rel_is_ignored("a/node_modules/x.md"));
        assert!(!rel_is_ignored("a/b.md"));
        assert!(
            !rel_is_ignored(".hidden.md"),
            "only directories are skipped"
        );
    }

    #[test]
    fn title_cache_swap_remove_keeps_index_consistent() {
        let mut c = TitleCache::default();
        for i in 0..4 {
            c.upsert(format!("n{i}"), format!("T{i}"), Vec::new(), i);
        }
        c.remove("n1");
        c.upsert("n3".into(), "T3b".into(), Vec::new(), 9);
        c.remove("n0");
        let mut ids: Vec<_> = c
            .entries
            .iter()
            .map(|e| (e.id.as_str(), e.title.as_str()))
            .collect();
        ids.sort_unstable();
        assert_eq!(ids, [("n2", "T2"), ("n3", "T3b")]);
    }
}
