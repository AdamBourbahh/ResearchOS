//! File operations from the note tree, including updates to indexed wiki references.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use core_domain::{LinkKind, NoteFileOperation, NoteFileResult, NoteId};
use rusqlite::params;
use walkdir::WalkDir;

use crate::graph::is_typed_target;
use crate::index::Index;
use crate::knowledge::{
    atomic_write, is_link, note_slug_budget, resolve_key, valid_folder_segment,
};
use crate::note::{id_for_rel, target_key};
use crate::{Result, StorageError};

fn invalid(message: impl Into<String>) -> StorageError {
    StorageError::Invalid(message.into())
}

fn join(base: Option<&str>, name: &str) -> String {
    base.map_or_else(|| name.to_owned(), |base| format!("{base}/{name}"))
}

fn parts(path: &str) -> (Option<&str>, &str) {
    path.rsplit_once('/')
        .map_or((None, path), |(dir, name)| (Some(dir), name))
}

fn checked_path(path: &str) -> Result<()> {
    if path.split('/').all(valid_folder_segment) {
        Ok(())
    } else {
        Err(invalid(format!("{path:?} is not a workspace path")))
    }
}

fn same_path(a: &str, b: &str) -> bool {
    a == b || (cfg!(windows) && a.to_lowercase() == b.to_lowercase())
}

fn rename_item(source: &Path, destination: &Path, case_only: bool) -> io::Result<()> {
    if !case_only {
        return fs::rename(source, destination);
    }
    let parent = source
        .parent()
        .ok_or_else(|| io::Error::other("missing parent directory"))?;
    let stage = tempfile::Builder::new()
        .prefix(".ros-rename-")
        .tempdir_in(parent)?;
    let intermediate = stage.path().join("entry");
    fs::rename(source, &intermediate)?;
    if let Err(error) = fs::rename(&intermediate, destination) {
        if let Err(restore) = fs::rename(&intermediate, source) {
            let recovery = stage.keep();
            return Err(io::Error::other(format!(
                "{error}; restore failed ({restore}); original at {}",
                recovery.display()
            )));
        }
        return Err(error);
    }
    Ok(())
}

fn exists(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err),
    }
}

struct Entry<'a> {
    rel: &'a str,
    abs: PathBuf,
    directory: bool,
}

struct LinkEdit {
    before_path: PathBuf,
    after_path: PathBuf,
    before: String,
    after: String,
    count: u32,
}

impl Index {
    pub fn note_file_operation(&self, operation: NoteFileOperation) -> Result<NoteFileResult> {
        let _files = self.note_file_operations.lock();
        match operation {
            NoteFileOperation::Move { path, folder, name } => {
                self.move_entry(self.note_entry(&path)?, folder.as_deref(), name.as_deref())
            }
            NoteFileOperation::Copy { path, folder } => {
                self.copy_entry(self.note_entry(&path)?, folder.as_deref())
            }
            NoteFileOperation::Trash { path } => {
                let entry = self.note_entry(&path)?;
                let removed = self.entry_index_paths(&entry)?;
                trash::delete(&entry.abs).map_err(|error| io::Error::other(error.to_string()))?;
                self.apply_with_removals(&[], false, removed)?;
                Ok(NoteFileResult {
                    destination: None,
                    links_updated: 0,
                })
            }
        }
    }

    fn note_entry<'a>(&self, rel: &'a str) -> Result<Entry<'a>> {
        checked_path(rel)?;
        let (parent, name) = parts(rel);
        let abs = self.explorer_parent(parent)?.join(name);
        let meta = fs::symlink_metadata(&abs)?;
        if is_link(&meta) || !(meta.is_dir() || (meta.is_file() && id_for_rel(rel).is_some())) {
            return Err(invalid("Choose a Markdown note or workspace folder"));
        }
        Ok(Entry {
            rel,
            abs,
            directory: meta.is_dir(),
        })
    }

    fn explorer_parent(&self, folder: Option<&str>) -> Result<PathBuf> {
        if let Some(folder) = folder {
            checked_path(folder)?;
            self.note_directory(folder, false)
        } else {
            Ok(self.root.clone())
        }
    }

    fn entry_index_paths(&self, entry: &Entry<'_>) -> Result<Vec<String>> {
        if entry.directory {
            self.paths_under(entry.rel)
        } else {
            Ok(vec![entry.rel.to_owned()])
        }
    }

    fn validate_destination(&self, entry: &Entry<'_>, folder: Option<&str>) -> Result<PathBuf> {
        let dir = self.explorer_parent(folder)?;
        if entry.directory
            && folder.is_some_and(|folder| {
                let mut parent = Some(folder);
                while let Some(path) = parent {
                    if same_path(path, entry.rel) {
                        return true;
                    }
                    parent = parts(path).0;
                }
                false
            })
        {
            return Err(invalid("Choose a destination outside the folder"));
        }
        Ok(dir)
    }

    fn move_entry(
        &self,
        entry: Entry<'_>,
        folder: Option<&str>,
        name: Option<&str>,
    ) -> Result<NoteFileResult> {
        let dir = self.validate_destination(&entry, folder)?;
        let current = parts(entry.rel).1;
        let name = match name {
            None => current.to_owned(),
            Some(name) => {
                let cleaned = name.split_whitespace().collect::<Vec<_>>().join("-");
                let (stem, extension) = if entry.directory {
                    (cleaned.as_str(), "")
                } else {
                    let suffix = &current[current.len() - 3..];
                    (
                        cleaned
                            .get(..cleaned.len().saturating_sub(3))
                            .filter(|_| id_for_rel(&cleaned).is_some())
                            .unwrap_or(&cleaned),
                        suffix,
                    )
                };
                if !valid_folder_segment(stem) {
                    return Err(invalid("Enter a valid name"));
                }
                format!("{stem}{extension}")
            }
        };
        let rel = join(folder, &name);
        let dest = dir.join(name);
        if rel == entry.rel {
            return Ok(NoteFileResult {
                destination: Some(rel),
                links_updated: 0,
            });
        }
        let case_only = same_path(entry.rel, &rel);
        if exists(&dest)?
            && (!case_only || fs::canonicalize(&dest)? != fs::canonicalize(&entry.abs)?)
        {
            return Err(StorageError::Conflict(format!("{rel:?} already exists")));
        }
        let old_paths = self.entry_index_paths(&entry)?;
        validate_new_paths(entry.rel, &rel, entry.directory, &old_paths)?;
        let edits = self.link_edits(&entry, &rel, &old_paths)?;

        rename_item(&entry.abs, &dest, case_only)?;
        let mut written = 0;
        let outcome = (|| {
            for edit in &edits {
                if fs::read(&edit.after_path)? != edit.before.as_bytes() {
                    return Err(StorageError::Conflict(format!(
                        "{} changed on disk",
                        edit.after_path.display()
                    )));
                }
                atomic_write(&edit.after_path, edit.after.as_bytes())?;
                written += 1;
            }
            let paths = std::iter::once(dest.clone())
                .chain(edits.iter().map(|edit| edit.after_path.clone()))
                .collect::<Vec<_>>();
            self.apply_with_removals(&paths, true, old_paths.clone())?;
            Ok(NoteFileResult {
                destination: Some(rel.clone()),
                links_updated: edits.iter().map(|e| e.count).sum(),
            })
        })();
        if let Err(error) = outcome {
            for edit in edits[..written].iter().rev() {
                if let Err(restore) = atomic_write(&edit.after_path, edit.before.as_bytes()) {
                    return Err(io::Error::other(format!(
                        "{error}; could not restore {} ({restore})",
                        edit.after_path.display()
                    ))
                    .into());
                }
            }
            rename_item(&dest, &entry.abs, case_only).map_err(|restore| {
                io::Error::other(format!(
                    "{error}; could not restore {:?} ({restore})",
                    entry.rel
                ))
            })?;
            let path_list: Vec<_> = std::iter::once(entry.abs)
                .chain(edits.into_iter().map(|edit| edit.before_path))
                .collect();
            let moved_paths = old_paths
                .into_iter()
                .map(|p| replaced_path(&p, entry.rel, &rel))
                .collect();
            let _ = self.apply_with_removals(&path_list, true, moved_paths);
            return Err(error);
        }
        outcome
    }

    fn copy_entry(&self, entry: Entry<'_>, folder: Option<&str>) -> Result<NoteFileResult> {
        let dir = self.validate_destination(&entry, folder)?;
        let name = parts(entry.rel).1;
        let (stem, extension) = if entry.directory {
            (name, "")
        } else {
            name.split_at(name.len() - 3)
        };
        let mut dest = dir.join(name);
        let mut name = name.to_owned();
        let mut next = 1;
        while exists(&dest)? {
            let suffix = if next == 1 {
                "-copy".to_owned()
            } else {
                format!("-copy-{next}")
            };
            name = format!("{stem}{suffix}{extension}");
            dest = dir.join(&name);
            next += 1;
        }
        let rel = join(folder, &name);
        let old_paths = self.entry_index_paths(&entry)?;
        validate_new_paths(entry.rel, &rel, entry.directory, &old_paths)?;
        let staging = tempfile::Builder::new()
            .prefix(".ros-copy-")
            .tempdir_in(dir)?;
        let copy = staging.path().join("entry");
        if entry.directory {
            for item in WalkDir::new(&entry.abs) {
                let item = item.map_err(io::Error::other)?;
                let metadata = fs::symlink_metadata(item.path())?;
                if is_link(&metadata) || !(metadata.is_dir() || metadata.is_file()) {
                    return Err(invalid("This folder contains a linked or unsupported file"));
                }
                let tail = item
                    .path()
                    .strip_prefix(&entry.abs)
                    .map_err(io::Error::other)?;
                let out = copy.join(tail);
                if metadata.is_dir() {
                    fs::create_dir(out)?;
                } else {
                    fs::copy(item.path(), out)?;
                }
            }
        } else {
            fs::copy(&entry.abs, &copy)?;
        }
        if exists(&dest)? {
            return Err(StorageError::Conflict(format!("{rel:?} already exists")));
        }
        fs::rename(&copy, &dest)?;
        if let Err(error) = self.apply(std::slice::from_ref(&dest), true) {
            fs::rename(&dest, &copy).map_err(|restore| {
                io::Error::other(format!(
                    "{error}; could not undo copy to {rel:?} ({restore})"
                ))
            })?;
            let _ = self.apply(&[dest], true);
            return Err(error);
        }
        Ok(NoteFileResult {
            destination: Some(rel),
            links_updated: 0,
        })
    }

    fn link_edits(&self, entry: &Entry<'_>, dest: &str, moved: &[String]) -> Result<Vec<LinkEdit>> {
        let map: HashMap<_, _> = moved
            .iter()
            .filter_map(|path| {
                Some((
                    id_for_rel(path)?,
                    id_for_rel(&replaced_path(path, entry.rel, dest))?,
                ))
            })
            .collect();
        if map.is_empty() {
            return Ok(Vec::new());
        }
        let (candidates, replacements) = {
            let reader = self.reader.lock();
            let mut stmt = reader.prepare_cached(
                "SELECT DISTINCT l.src, k.key FROM note_keys k
                 JOIN links l ON l.dst_key = k.key AND l.kind IN ('wikilink','transclude')
                 WHERE k.note_id = ?1 OR (k.note_id >= ?2 AND k.note_id < ?3)",
            )?;
            let exact = if entry.directory {
                String::new()
            } else {
                id_for_rel(entry.rel).unwrap_or_default()
            };
            let lo = if entry.directory {
                format!("{}/", entry.rel)
            } else {
                String::new()
            };
            let hi = if entry.directory {
                format!("{}0", entry.rel)
            } else {
                String::new()
            };
            let mut candidates = HashSet::new();
            let mut replacements = HashMap::new();
            let mut rows = stmt.query(params![exact, lo, hi])?;
            while let Some(row) = rows.next()? {
                let key: String = row.get(1)?;
                let dest = match replacements.entry(key) {
                    std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                    std::collections::hash_map::Entry::Vacant(entry) => {
                        let dest =
                            resolve_key(&reader, entry.key())?.and_then(|id| map.get(id.as_str()));
                        entry.insert(dest)
                    }
                };
                if dest.is_some() {
                    candidates.insert(row.get::<_, String>(0)?);
                }
            }
            (candidates, replacements)
        };
        let mut edits = Vec::new();
        for path in candidates {
            let before_path = self.note_entry(&path)?.abs;
            let before = fs::read_to_string(&before_path)?;
            if let Some((after, count)) = rewrite_links(&before, &replacements) {
                let after_path = self.root.join(replaced_path(&path, entry.rel, dest));
                edits.push(LinkEdit {
                    before_path,
                    after_path,
                    before,
                    after,
                    count,
                });
            }
        }
        Ok(edits)
    }
}

fn replaced_path(path: &str, source: &str, destination: &str) -> String {
    if let Some(rest) = path.strip_prefix(source)
        && (rest.is_empty() || rest.starts_with('/'))
    {
        return format!("{destination}{rest}");
    }
    path.to_owned()
}

fn validate_new_paths(
    source: &str,
    dest: &str,
    directory: bool,
    old_paths: &[String],
) -> Result<()> {
    if directory {
        note_slug_budget(dest)?;
    }
    for path in old_paths {
        if let Some(id) = id_for_rel(&replaced_path(path, source, dest)) {
            let _: NoteId = id.parse()?;
        }
    }
    Ok(())
}

fn rewrite_links(
    text: &str,
    replacements: &HashMap<String, Option<&String>>,
) -> Option<(String, u32)> {
    let bom = if text.starts_with('\u{feff}') {
        '\u{feff}'.len_utf8()
    } else {
        0
    };
    let mut output = String::new();
    let mut offset = 0;
    let mut count = 0_u32;
    for link in core_parse::parse_note(text).links {
        let open = match link.kind {
            LinkKind::Wikilink => 2,
            LinkKind::Transclude if !is_typed_target(&link.target) => 3,
            _ => continue,
        };
        let Some(Some(destination)) = replacements.get(&target_key(&link.target)) else {
            continue;
        };
        let start = bom + link.range.start + open;
        let raw = &text[start..bom + link.range.end - 2];
        let leading = raw.len() - raw.trim_start().len();
        let target = &raw[leading..leading + link.target.len()];
        output.push_str(&text[offset..start + leading]);
        output.push_str(destination);
        if target
            .get(target.len().saturating_sub(3)..)
            .is_some_and(|suffix| suffix.eq_ignore_ascii_case(".md"))
        {
            output.push_str(&target[target.len() - 3..]);
        }
        offset = start + leading + target.len();
        count += 1;
    }
    if count == 0 {
        None
    } else {
        output.push_str(&text[offset..]);
        Some((output, count))
    }
}
