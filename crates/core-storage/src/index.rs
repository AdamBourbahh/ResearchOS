//! SQLite cache index: incremental Markdown indexing, note listing and reading.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};

use core_domain::{
    CommandEntry, IndexStats, NoteContent, NoteId, NoteSummary, SCHEMA_VERSION, UnixMillis,
};
use nucleo_matcher::{Config, Matcher};
use parking_lot::{Mutex, RwLock};
use rayon::prelude::*;
use rusqlite::{Connection, OpenFlags, params};
use walkdir::WalkDir;

use crate::note::{self, ParsedNote};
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

/// A note in the in-memory title cache used for fuzzy matching.
pub(crate) struct NoteEntry {
    pub id: String,
    pub title: String,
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
    fn upsert(&mut self, id: String, title: String, updated: UnixMillis) {
        match self.by_id.get(&id) {
            Some(&i) => {
                self.entries[i].title = title;
                self.entries[i].updated = updated;
            }
            None => {
                self.by_id.insert(id.clone(), self.entries.len());
                self.entries.push(NoteEntry { id, title, updated });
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

pub struct Index {
    pub(crate) root: PathBuf,
    /// Root as a `/`-separated string without trailing slash (for prefix matching).
    root_norm: String,
    writer: Mutex<Connection>,
    pub(crate) reader: Mutex<Connection>,
    pub(crate) titles: RwLock<TitleCache>,
    pub(crate) commands: RwLock<Vec<CommandEntry>>,
    pub(crate) matcher: Mutex<Matcher>,
}

impl fmt::Debug for Index {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Index").field("root", &self.root).finish()
    }
}

fn mtime_ms(meta: &fs::Metadata) -> i64 {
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

impl Index {
    /// Open (or create/rebuild) the cache for the workspace at `root`.
    pub fn open(root: &Path) -> Result<Self> {
        let root = canonical_path(root);
        let cache_dir = root.join(".researchos").join("cache");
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
                cache.upsert(id, title, updated);
            }
        }
        let root_norm = strip_verbatim(&root.to_string_lossy())
            .replace('\\', "/")
            .trim_end_matches('/')
            .to_owned();
        Ok(Self {
            root,
            root_norm,
            writer: Mutex::new(writer),
            reader: Mutex::new(reader),
            titles: RwLock::new(cache),
            commands: RwLock::new(Vec::new()),
            matcher: Mutex::new(Matcher::new(Config::DEFAULT)),
        })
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

    /// Scan the whole workspace: index new/changed notes, drop vanished ones.
    pub fn full_scan(&self, progress: &mut dyn FnMut(u32, u32)) -> Result<IndexStats> {
        let started = Instant::now();
        let mut writer = self.writer.lock();
        let known: HashMap<String, (i64, i64)> = {
            let mut stmt = writer
                .prepare_cached("SELECT path, mtime_ms, size FROM files WHERE kind = 'note'")?;
            stmt.query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?
                .collect::<rusqlite::Result<_>>()?
        };

        let walker = WalkDir::new(&self.root).into_iter().filter_entry(|e| {
            e.depth() == 0
                || !(e.file_type().is_dir()
                    && is_skipped_dir_name(&e.file_name().to_string_lossy()))
        });
        let mut seen: HashSet<String> = HashSet::new();
        let mut changed: Vec<(PathBuf, String, i64, u64)> = Vec::new();
        for entry in walker.filter_map(std::result::Result::ok) {
            if !entry.file_type().is_file() {
                continue;
            }
            let Some(rel) = self.relativise(entry.path()) else {
                continue;
            };
            if note::id_for_rel(&rel).is_none() {
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            let (mtime, size) = (mtime_ms(&meta), meta.len());
            let unchanged = known
                .get(&rel)
                .is_some_and(|&(m, s)| m == mtime && u64::try_from(s).is_ok_and(|s| s == size));
            seen.insert(rel.clone());
            if !unchanged {
                changed.push((entry.into_path(), rel, mtime, size));
            }
        }
        let removals: Vec<String> = known
            .keys()
            .filter(|p| !seen.contains(*p))
            .cloned()
            .collect();

        let total = u32::try_from(changed.len()).unwrap_or(u32::MAX);
        let tx = writer.transaction()?;
        let mut applied: Vec<(String, String, i64)> = Vec::new();
        let mut indexed = 0_u32;
        let mut done = 0_usize;
        for chunk in changed.chunks(PROGRESS_EVERY) {
            let parsed: Vec<ParsedNote> = chunk
                .par_iter()
                .filter_map(|(abs, rel, m, s)| note::load(abs, rel, *m, *s))
                .collect();
            for n in &parsed {
                write_note(&tx, n)?;
                applied.push((n.id.clone(), n.title.clone(), n.mtime_ms));
            }
            indexed += u32::try_from(parsed.len()).unwrap_or(u32::MAX);
            done += chunk.len();
            progress(u32::try_from(done).unwrap_or(u32::MAX), total);
        }
        let mut removed = 0_u32;
        let mut gone_ids = Vec::new();
        for rel in &removals {
            if remove_note(&tx, rel)? {
                removed += 1;
            }
            if let Some(id) = note::id_for_rel(rel) {
                gone_ids.push(id);
            }
        }
        tx.commit()?;
        if changed.is_empty() {
            progress(0, 0);
        }
        drop(writer);

        {
            let mut cache = self.titles.write();
            for (id, title, updated) in applied {
                cache.upsert(id, title, updated);
            }
            for id in gone_ids {
                cache.remove(&id);
            }
        }
        let mut stats = self.stats()?;
        stats.indexed = indexed;
        stats.removed = removed;
        stats.elapsed_ms = u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX);
        Ok(stats)
    }

    /// Re-index the given absolute paths (from the watcher): existing notes are
    /// re-read, missing ones removed, directories expanded.
    pub fn apply_changes(&self, paths: &[PathBuf]) -> Result<IndexStats> {
        let started = Instant::now();
        let mut upserts: Vec<ParsedNote> = Vec::new();
        let mut removals: Vec<String> = Vec::new();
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
                            && let Some(n) = self.load_file(entry.path(), &r)
                        {
                            upserts.push(n);
                        }
                    }
                }
                Ok(_) => {
                    if note::id_for_rel(&rel).is_some() {
                        match self.load_file(p, &rel) {
                            Some(n) => upserts.push(n),
                            None => removals.push(rel),
                        }
                    }
                }
                Err(_) => {
                    if note::id_for_rel(&rel).is_some() {
                        removals.push(rel);
                    } else {
                        removals.extend(self.paths_under(&rel)?);
                    }
                }
            }
        }

        let mut writer = self.writer.lock();
        let tx = writer.transaction()?;
        for n in &upserts {
            write_note(&tx, n)?;
        }
        let mut removed = 0_u32;
        let mut gone_ids = Vec::new();
        for rel in &removals {
            if remove_note(&tx, rel)? {
                removed += 1;
                if let Some(id) = note::id_for_rel(rel) {
                    gone_ids.push(id);
                }
            }
        }
        tx.commit()?;
        drop(writer);

        {
            let mut cache = self.titles.write();
            for n in &upserts {
                cache.upsert(n.id.clone(), n.title.clone(), n.mtime_ms);
            }
            for id in gone_ids {
                cache.remove(&id);
            }
        }
        let mut stats = self.stats()?;
        stats.indexed = u32::try_from(upserts.len()).unwrap_or(u32::MAX);
        stats.removed = removed;
        stats.elapsed_ms = u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX);
        Ok(stats)
    }

    fn load_file(&self, abs: &Path, rel: &str) -> Option<ParsedNote> {
        note::id_for_rel(rel)?;
        let meta = fs::metadata(abs).ok()?;
        note::load(abs, rel, mtime_ms(&meta), meta.len())
    }

    /// Indexed note paths below the (possibly vanished) directory `rel`.
    fn paths_under(&self, rel: &str) -> Result<Vec<String>> {
        let reader = self.reader.lock();
        let mut stmt = reader.prepare_cached(
            "SELECT path FROM files WHERE kind = 'note' AND path >= ?1 AND path < ?2",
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

    /// Read a note from disk now.
    pub fn read_note(&self, id: &NoteId) -> Result<NoteContent> {
        let path: String = {
            let reader = self.reader.lock();
            let mut stmt = reader.prepare_cached("SELECT path FROM notes WHERE id = ?1")?;
            match stmt.query_row(params![id.as_str()], |r| r.get(0)) {
                Ok(p) => p,
                Err(rusqlite::Error::QueryReturnedNoRows) => {
                    return Err(StorageError::NotFound(format!("note {id}")));
                }
                Err(e) => return Err(e.into()),
            }
        };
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
        let stem = id.as_str().rsplit('/').next().unwrap_or(id.as_str());
        let title = note::title_and_body(stem, &text).0;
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

fn write_note(tx: &Connection, n: &ParsedNote) -> Result<()> {
    tx.prepare_cached(
        "INSERT INTO files(path, kind, mtime_ms, size, hash) VALUES (?1, 'note', ?2, ?3, NULL)
         ON CONFLICT(path) DO UPDATE SET kind = 'note', mtime_ms = excluded.mtime_ms,
           size = excluded.size, hash = NULL",
    )?
    .execute(params![n.rel, n.mtime_ms, n.size])?;
    tx.prepare_cached(
        "INSERT INTO notes(id, path, title, updated_ms) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(id) DO UPDATE SET path = excluded.path, title = excluded.title,
           updated_ms = excluded.updated_ms",
    )?
    .execute(params![n.id, n.rel, n.title, n.mtime_ms])?;
    tx.prepare_cached(
        "INSERT INTO search_docs(kind, ref_id, title, body) VALUES ('note', ?1, ?2, ?3)
         ON CONFLICT(kind, ref_id) DO UPDATE SET title = excluded.title, body = excluded.body",
    )?
    .execute(params![n.id, n.title, n.body])?;
    Ok(())
}

/// Remove a note by relative path; returns whether a file row existed.
fn remove_note(tx: &Connection, rel: &str) -> Result<bool> {
    if let Some(id) = note::id_for_rel(rel) {
        tx.prepare_cached("DELETE FROM search_docs WHERE kind = 'note' AND ref_id = ?1")?
            .execute(params![id])?;
    }
    let n = tx
        .prepare_cached("DELETE FROM files WHERE path = ?1")?
        .execute(params![rel])?;
    Ok(n > 0)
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
        write(r, "readme.txt", "not a note");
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
        write(r, "t.txt", "x");
        write(outside.path(), "o.md", "# o");
        let s = idx
            .apply_changes(&[
                idx.root.join(".git/x.md"),
                idx.root.join("t.txt"),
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
            c.upsert(format!("n{i}"), format!("T{i}"), i);
        }
        c.remove("n1");
        c.upsert("n3".into(), "T3b".into(), 9);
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
