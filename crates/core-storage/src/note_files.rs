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

pub(crate) fn join(base: Option<&str>, name: &str) -> String {
    base.map_or_else(|| name.to_owned(), |base| format!("{base}/{name}"))
}

pub(crate) fn parts(path: &str) -> (Option<&str>, &str) {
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

pub(crate) fn same_path(a: &str, b: &str) -> bool {
    a == b || (cfg!(windows) && a.to_lowercase() == b.to_lowercase())
}

/// Top-level folders the app itself relies on; never moved, renamed or trashed by the user.
const STRUCTURAL_FOLDERS: [&str; 7] = [
    "library",
    "experiments",
    "sota",
    "hypotheses",
    "courses",
    "planner",
    ".researchos",
];

/// True for a top-level structural folder (`library`, `courses`, ...).
pub(crate) fn is_structural(rel: &str) -> bool {
    !rel.contains('/')
        && STRUCTURAL_FOLDERS
            .iter()
            .any(|name| name.eq_ignore_ascii_case(rel))
}

/// Which kinds of folder content a note-tree operation may carry along.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scope {
    /// The note explorer: directories must contain nothing but notes.
    NoteTree,
    /// The file manager: handles every kind of file.
    AnyFiles,
}

/// Rename `source` to `destination` without ever replacing something that exists there.
///
/// `fs::rename` replaces an existing destination on both Unix and Windows, so the target is
/// first claimed by creating it exclusively (an empty file or directory: this fails with
/// [`StorageError::Conflict`] when anything already exists). Just before the rename the claim
/// is re-checked to still be the empty placeholder this call created; only then is it
/// replaced by `source`. A failed rename releases the claim.
pub(crate) fn rename_noreplace(source: &Path, destination: &Path) -> Result<()> {
    let directory = fs::symlink_metadata(source)?.is_dir();
    let taken = |error: io::Error| {
        if error.kind() == io::ErrorKind::AlreadyExists {
            StorageError::Conflict(format!("{} already exists", destination.display()))
        } else {
            error.into()
        }
    };
    if directory {
        fs::create_dir(destination).map_err(taken)?;
    } else {
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(destination)
            .map_err(taken)?;
    }
    let placeholder_intact = if directory {
        fs::read_dir(destination).is_ok_and(|mut entries| entries.next().is_none())
    } else {
        fs::symlink_metadata(destination).is_ok_and(|meta| meta.is_file() && meta.len() == 0)
    };
    if !placeholder_intact {
        return Err(StorageError::Conflict(format!(
            "{} was created concurrently",
            destination.display()
        )));
    }
    fs::rename(source, destination).inspect_err(|_| {
        // Release our own placeholder; `remove_dir` only succeeds while it is still empty.
        let _ = if directory {
            fs::remove_dir(destination)
        } else {
            fs::remove_file(destination)
        };
    })?;
    Ok(())
}

pub(crate) fn rename_item(source: &Path, destination: &Path, case_only: bool) -> Result<()> {
    if !case_only {
        return rename_noreplace(source, destination);
    }
    let parent = source
        .parent()
        .ok_or_else(|| io::Error::other("missing parent directory"))?;
    let stage = tempfile::Builder::new()
        .prefix(".ros-rename-")
        .tempdir_in(parent)?;
    let intermediate = stage.path().join("entry");
    fs::rename(source, &intermediate)?;
    if let Err(error) = rename_noreplace(&intermediate, destination) {
        if let Err(restore) = rename_noreplace(&intermediate, source) {
            let recovery = stage.keep();
            return Err(io::Error::other(format!(
                "{error}; restore failed ({restore}); original at {}",
                recovery.display()
            ))
            .into());
        }
        return Err(error);
    }
    Ok(())
}

pub(crate) fn exists(path: &Path) -> io::Result<bool> {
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
    /// Note-explorer operations. Moving or trashing refuses structural top-level folders and
    /// folders holding anything but notes (those go through the file manager's `file_operation`).
    pub fn note_file_operation(&self, operation: NoteFileOperation) -> Result<NoteFileResult> {
        let _files = self.note_file_operations.lock();
        match operation {
            NoteFileOperation::Move { path, folder, name } => self
                .move_note_entry(&path, folder.as_deref(), name.as_deref(), Scope::NoteTree)
                .map(|(result, _)| result),
            NoteFileOperation::Copy { path, folder } => {
                self.copy_note_entry(&path, folder.as_deref())
            }
            NoteFileOperation::Trash { path } => self.trash_note_entry(&path, Scope::NoteTree),
        }
    }

    /// Caller holds `note_file_operations`. Returns the result and the workspace-relative
    /// notes whose links were rewritten.
    pub(crate) fn move_note_entry(
        &self,
        path: &str,
        folder: Option<&str>,
        name: Option<&str>,
        scope: Scope,
    ) -> Result<(NoteFileResult, Vec<String>)> {
        let entry = self.note_entry(path)?;
        guard_entry(&entry, scope)?;
        self.move_entry(entry, folder, name)
    }

    /// Caller holds `note_file_operations`.
    pub(crate) fn copy_note_entry(
        &self,
        path: &str,
        folder: Option<&str>,
    ) -> Result<NoteFileResult> {
        self.copy_entry(self.note_entry(path)?, folder)
    }

    /// Caller holds `note_file_operations`.
    pub(crate) fn trash_note_entry(&self, path: &str, scope: Scope) -> Result<NoteFileResult> {
        let entry = self.note_entry(path)?;
        guard_entry(&entry, scope)?;
        self.trash_resolved(entry.rel, &entry.abs, entry.directory)?;
        Ok(NoteFileResult {
            destination: None,
            links_updated: 0,
        })
    }

    /// Send `abs` (workspace path `rel`) to the OS trash and drop its index rows.
    pub(crate) fn trash_resolved(&self, rel: &str, abs: &Path, directory: bool) -> Result<()> {
        let removed = if directory {
            self.paths_under(rel)?
        } else {
            vec![rel.to_owned()]
        };
        trash::delete(abs).map_err(|error| io::Error::other(error.to_string()))?;
        self.apply_with_removals(&[], false, removed)?;
        Ok(())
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
    ) -> Result<(NoteFileResult, Vec<String>)> {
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
            return Ok((
                NoteFileResult {
                    destination: Some(rel),
                    links_updated: 0,
                },
                Vec::new(),
            ));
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
            let mut relinked: Vec<String> = edits
                .iter()
                .filter_map(|edit| self.relativise(&edit.after_path))
                .collect();
            relinked.sort();
            Ok((
                NoteFileResult {
                    destination: Some(rel.clone()),
                    links_updated: edits.iter().map(|e| e.count).sum(),
                },
                relinked,
            ))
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
        copy_tree(&entry.abs, entry.directory, &copy)?;
        // Never replaces a target created since the unique name was chosen.
        rename_noreplace(&copy, &dest)?;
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

/// Copy a file or folder tree to `out` (which must not exist). Links and special files are
/// refused so a copy never reaches outside the source.
pub(crate) fn copy_tree(source: &Path, directory: bool, out: &Path) -> Result<()> {
    if !directory {
        fs::copy(source, out)?;
        return Ok(());
    }
    for item in WalkDir::new(source) {
        let item = item.map_err(io::Error::other)?;
        let metadata = fs::symlink_metadata(item.path())?;
        if is_link(&metadata) || !(metadata.is_dir() || metadata.is_file()) {
            return Err(invalid("This folder contains a linked or unsupported file"));
        }
        let tail = item.path().strip_prefix(source).map_err(io::Error::other)?;
        let target = out.join(tail);
        if metadata.is_dir() {
            fs::create_dir(target)?;
        } else {
            fs::copy(item.path(), target)?;
        }
    }
    Ok(())
}

/// Structural folders are never moved or trashed; in the note tree a folder may only carry
/// notes (anything else would move or vanish without the index or link rewriting knowing).
fn guard_entry(entry: &Entry<'_>, scope: Scope) -> Result<()> {
    if is_structural(entry.rel) {
        return Err(invalid(format!(
            "{:?} is a workspace folder the app relies on",
            entry.rel
        )));
    }
    if scope == Scope::NoteTree && entry.directory && holds_non_note_data(entry)? {
        return Err(invalid(
            "This folder contains files that are not notes. Use the file manager to move or delete it",
        ));
    }
    Ok(())
}

fn holds_non_note_data(entry: &Entry<'_>) -> Result<bool> {
    for item in WalkDir::new(&entry.abs).min_depth(1) {
        let item = item.map_err(io::Error::other)?;
        let metadata = fs::symlink_metadata(item.path())?;
        if is_link(&metadata) {
            return Ok(true);
        }
        if metadata.is_dir() {
            continue;
        }
        let tail = item
            .path()
            .strip_prefix(&entry.abs)
            .map_err(io::Error::other)?
            .to_string_lossy()
            .replace('\\', "/");
        let is_note = metadata.is_file()
            && id_for_rel(&format!("{}/{tail}", entry.rel))
                .is_some_and(|id| id.parse::<NoteId>().is_ok());
        if !is_note {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(crate) fn replaced_path(path: &str, source: &str, destination: &str) -> String {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn structural_folders_are_top_level_only_and_case_insensitive() {
        for name in [
            "library",
            "Experiments",
            "SOTA",
            "hypotheses",
            "courses",
            "planner",
            ".researchos",
        ] {
            assert!(is_structural(name), "{name}");
        }
        assert!(!is_structural("courses/c1"));
        assert!(!is_structural("notes"));
    }

    #[test]
    fn rename_noreplace_moves_files_and_folders_into_free_names() {
        let dir = tempfile::tempdir().expect("tmp");
        let root = dir.path();
        fs::write(root.join("a.txt"), "a").expect("file");
        rename_noreplace(&root.join("a.txt"), &root.join("b.txt")).expect("file move");
        assert_eq!(fs::read_to_string(root.join("b.txt")).expect("read"), "a");
        assert!(!root.join("a.txt").exists());
        fs::create_dir_all(root.join("d/inner")).expect("dir");
        fs::write(root.join("d/inner/x.txt"), "x").expect("nested");
        rename_noreplace(&root.join("d"), &root.join("e")).expect("dir move");
        assert_eq!(
            fs::read_to_string(root.join("e/inner/x.txt")).expect("read"),
            "x"
        );
        assert!(!root.join("d").exists());
    }

    #[test]
    fn rename_noreplace_never_replaces_an_existing_target() {
        let dir = tempfile::tempdir().expect("tmp");
        let root = dir.path();
        fs::write(root.join("a.txt"), "new").expect("source");
        fs::write(root.join("b.txt"), "precious").expect("target");
        assert!(matches!(
            rename_noreplace(&root.join("a.txt"), &root.join("b.txt")),
            Err(StorageError::Conflict(_))
        ));
        assert_eq!(
            fs::read_to_string(root.join("b.txt")).expect("kept"),
            "precious"
        );
        assert_eq!(fs::read_to_string(root.join("a.txt")).expect("src"), "new");
        // An existing empty folder is protected too (a plain rename would replace it).
        fs::create_dir(root.join("src")).expect("src dir");
        fs::create_dir(root.join("empty")).expect("target dir");
        assert!(matches!(
            rename_noreplace(&root.join("src"), &root.join("empty")),
            Err(StorageError::Conflict(_))
        ));
        assert!(root.join("src").is_dir());
    }

    #[test]
    fn concurrent_renames_to_one_target_have_exactly_one_winner() {
        let dir = tempfile::tempdir().expect("tmp");
        let root = dir.path();
        let target = root.join("target.txt");
        let handles: Vec<_> = (0..8)
            .map(|i| {
                let source = root.join(format!("src-{i}.txt"));
                fs::write(&source, format!("content-{i}")).expect("source");
                let target = target.clone();
                std::thread::spawn(move || (i, rename_noreplace(&source, &target)))
            })
            .collect();
        let results: Vec<_> = handles
            .into_iter()
            .map(|h| h.join().expect("thread"))
            .collect();
        let winners: Vec<_> = results.iter().filter(|(_, r)| r.is_ok()).collect();
        assert_eq!(winners.len(), 1, "{results:?}");
        let (winner, _) = winners[0];
        assert_eq!(
            fs::read_to_string(&target).expect("target"),
            format!("content-{winner}")
        );
        for (i, result) in &results {
            if i != winner {
                assert!(matches!(result, Err(StorageError::Conflict(_))));
                assert!(
                    root.join(format!("src-{i}.txt")).is_file(),
                    "loser keeps its file"
                );
            }
        }
    }

    #[test]
    fn failed_rename_releases_the_claimed_placeholder() {
        let dir = tempfile::tempdir().expect("tmp");
        let missing = dir.path().join("nope.txt");
        assert!(rename_noreplace(&missing, &dir.path().join("t.txt")).is_err());
        assert!(!dir.path().join("t.txt").exists());
    }
}
