//! Any-file manager: folder listing, previews, bounded file operations, tags and duplicate
//! detection for every kind of file in a workspace.
//!
//! Every path from the UI is workspace-relative and `/`-separated. Resolution walks the path
//! one segment at a time and rejects `..`, absolute paths, `.researchos`, reparse points and
//! symlinks (also junctions), then double-checks canonical containment in the workspace root.
//! Operations never overwrite: destinations are created exclusively or the call fails with
//! `Conflict`.

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use core_domain::{
    DuplicateGroup, FileEntry, FileKind, FileListQuery, FileOp, FileOpResult, FilePreview, NoteId,
    TagCount,
};
use rayon::prelude::*;
use rusqlite::params;
use walkdir::WalkDir;

use crate::extract::{
    MAX_OFFICE_BYTES, PREVIEW_TEXT_CAP, image_dimensions, is_extractable_office, kind_for,
    language_for, office_text, read_text_capped,
};
use crate::file_tags;
use crate::index::{Index, is_skipped_dir_name, mtime_ms};
use crate::knowledge::{is_link, valid_folder_segment};
use crate::note::id_for_rel;
use crate::note_files::{
    Scope, copy_tree, exists, is_structural, join, parts, rename_item, rename_noreplace, same_path,
};
use crate::raw;
use crate::workspace::canonical_path;
use crate::{Result, StorageError};

/// Non-note files listed in the note tree at most.
pub const MAX_TREE_FILES: usize = 20_000;

/// Files smaller than this are never reported as duplicates (empty and trivial files).
const MIN_DUPLICATE_BYTES: u64 = 1024;

fn invalid(message: impl Into<String>) -> StorageError {
    StorageError::Invalid(message.into())
}

fn hex(abs: &Path) -> Result<FilePreview> {
    let (text, truncated) = raw::hex_dump(abs)?;
    Ok(FilePreview::Hex { text, truncated })
}

fn is_reserved_device(segment: &str) -> bool {
    let device = segment.split('.').next().unwrap_or("").to_ascii_uppercase();
    matches!(
        device.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || device
        .strip_prefix("COM")
        .or_else(|| device.strip_prefix("LPT"))
        .is_some_and(|n| matches!(n, "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9"))
}

/// One path segment the file manager may address or create. Spaces and dots are fine (unlike
/// note folders); separators, drive/stream colons, `..`, `.researchos`, staging names and
/// Windows device names are not.
pub(crate) fn valid_segment(segment: &str) -> bool {
    !segment.is_empty()
        && segment.len() <= 255
        && segment != "."
        && segment != ".."
        && !segment.eq_ignore_ascii_case(".researchos")
        && !segment.starts_with(".ros-")
        && !segment.ends_with('.')
        && !segment.ends_with(' ')
        && !is_reserved_device(segment)
        && !segment
            .chars()
            .any(|c| c.is_control() || "<>:\"|?*/\\".contains(c))
}

fn visible(name: &str, directory: bool, show_hidden: bool) -> bool {
    !name.eq_ignore_ascii_case(".researchos")
        && !name.starts_with(".ros-")
        && !(directory && name.starts_with('.') && !show_hidden)
}

/// Compare names the way a file manager does: case-insensitive, digit runs by value.
pub(crate) fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let run = |it: &mut std::iter::Peekable<std::str::Chars<'_>>| {
                    let mut digits = String::new();
                    while let Some(c) = it.next_if(char::is_ascii_digit) {
                        digits.push(c);
                    }
                    digits
                };
                let (da, db) = (run(&mut a), run(&mut b));
                let (ta, tb) = (da.trim_start_matches('0'), db.trim_start_matches('0'));
                let order = ta
                    .len()
                    .cmp(&tb.len())
                    .then_with(|| ta.cmp(tb))
                    .then_with(|| da.len().cmp(&db.len()));
                if order != Ordering::Equal {
                    return order;
                }
            }
            (Some(x), Some(y)) => {
                let order = x.to_lowercase().cmp(y.to_lowercase());
                if order != Ordering::Equal {
                    return order;
                }
                a.next();
                b.next();
            }
        }
    }
}

/// Number of entries a folder would list (same visibility rules); `None` when unreadable.
pub(crate) fn count_children(dir: &Path, show_hidden: bool) -> Option<u32> {
    let count = fs::read_dir(dir)
        .ok()?
        .filter_map(std::result::Result::ok)
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let directory = entry.file_type().is_ok_and(|t| t.is_dir());
            visible(&name, directory, show_hidden)
        })
        .count();
    Some(u32::try_from(count).unwrap_or(u32::MAX))
}

pub(crate) fn file_entry(
    rel: &str,
    meta: &fs::Metadata,
    tags: Vec<String>,
    children: Option<u32>,
) -> FileEntry {
    let name = parts(rel).1.to_owned();
    FileEntry {
        path: rel.to_owned(),
        kind: kind_for(&name, meta.is_dir()),
        name,
        size: if meta.is_dir() { 0 } else { meta.len() },
        modified: mtime_ms(meta),
        tags,
        children,
    }
}

/// Fresh [`FileEntry`] of an existing file or folder of the workspace at `root`.
pub(crate) fn entry_at(root: &Path, rel: &str) -> Result<FileEntry> {
    let abs = rel.split('/').fold(root.to_path_buf(), |p, s| p.join(s));
    let meta = fs::symlink_metadata(&abs)?;
    let tags = file_tags::load(root)?.remove(rel).unwrap_or_default();
    let children = meta.is_dir().then(|| count_children(&abs, true)).flatten();
    Ok(file_entry(rel, &meta, tags, children))
}

struct Resolved {
    rel: String,
    abs: PathBuf,
    directory: bool,
}

impl Index {
    /// Resolve an existing workspace entry without crossing links or leaving the root.
    fn resolve_entry(&self, rel: &str) -> Result<Resolved> {
        let mut abs = self.root.clone();
        let segments: Vec<&str> = rel.split('/').collect();
        let mut directory = true;
        for (i, segment) in segments.iter().enumerate() {
            if !valid_segment(segment) {
                return Err(invalid(format!("{rel:?} is not a workspace path")));
            }
            abs.push(segment);
            let meta = fs::symlink_metadata(&abs).map_err(|error| {
                if error.kind() == io::ErrorKind::NotFound {
                    StorageError::NotFound(format!("{rel:?} does not exist"))
                } else {
                    error.into()
                }
            })?;
            if is_link(&meta) {
                return Err(invalid(format!("{rel:?} goes through a link")));
            }
            directory = meta.is_dir();
            if i + 1 < segments.len() && !directory {
                return Err(StorageError::NotFound(format!("{rel:?} does not exist")));
            }
            if !(meta.is_dir() || meta.is_file()) {
                return Err(invalid(format!("{rel:?} is not a regular file or folder")));
            }
        }
        if !canonical_path(&abs).starts_with(&self.root) {
            return Err(invalid(format!("{rel:?} is outside the workspace")));
        }
        Ok(Resolved {
            rel: rel.to_owned(),
            abs,
            directory,
        })
    }

    /// Resolve a folder; `None` or an empty path is the workspace root.
    fn resolve_folder(&self, rel: Option<&str>) -> Result<(PathBuf, Option<String>)> {
        match rel.filter(|r| !r.is_empty()) {
            None => Ok((self.root.clone(), None)),
            Some(rel) => {
                let folder = self.resolve_entry(rel)?;
                if !folder.directory {
                    return Err(invalid(format!("{rel:?} is not a folder")));
                }
                Ok((folder.abs, Some(folder.rel)))
            }
        }
    }

    /// List one folder: folders first, then natural order by name.
    pub fn list_files(&self, query: &FileListQuery) -> Result<Vec<FileEntry>> {
        let (dir, folder) = self.resolve_folder(query.folder.as_deref())?;
        // A damaged tag file must not make a folder unbrowsable.
        let file_tags = file_tags::load(&self.root).unwrap_or_default();
        let wanted: Vec<String> = file_tags::normalize_tags(&query.tags)?;
        let reader = self.reader.lock();
        let mut note_tags = reader.prepare_cached("SELECT tag FROM tags WHERE note_id = ?1")?;
        let mut out = Vec::new();
        for item in fs::read_dir(&dir)? {
            let item = item?;
            let Ok(name) = item.file_name().into_string() else {
                continue;
            };
            let Ok(meta) = item.metadata() else { continue };
            if is_link(&meta) || !(meta.is_dir() || meta.is_file()) {
                continue;
            }
            if !visible(&name, meta.is_dir(), query.show_hidden) {
                continue;
            }
            let rel = join(folder.as_deref(), &name);
            let mut tags = match id_for_rel(&rel).filter(|_| meta.is_file()) {
                Some(id) => note_tags
                    .query_map(params![id], |row| row.get::<_, String>(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?,
                None => file_tags.get(&rel).cloned().unwrap_or_default(),
            };
            tags.sort();
            let children = meta
                .is_dir()
                .then(|| count_children(&item.path(), query.show_hidden))
                .flatten();
            let entry = file_entry(&rel, &meta, tags, children);
            if (!query.kinds.is_empty() && !query.kinds.contains(&entry.kind))
                || (!wanted.is_empty() && !entry.tags.iter().any(|t| wanted.contains(t)))
            {
                continue;
            }
            out.push(entry);
        }
        out.sort_by(|a, b| {
            (a.kind != FileKind::Folder)
                .cmp(&(b.kind != FileKind::Folder))
                .then_with(|| natural_cmp(&a.name, &b.name))
                .then_with(|| a.name.cmp(&b.name))
        });
        Ok(out)
    }

    /// Every non-note file of the workspace (the note tree shows them next to the notes),
    /// sorted by path, at most [`MAX_TREE_FILES`]. Skipped and hidden folders, hidden files
    /// and links are left out; tags are not loaded.
    pub fn tree_files(&self) -> Result<Vec<FileEntry>> {
        let mut out = Vec::new();
        let walker = WalkDir::new(&self.root).into_iter().filter_entry(|e| {
            e.depth() == 0
                || !(e.file_type().is_dir()
                    && is_skipped_dir_name(&e.file_name().to_string_lossy()))
        });
        for item in walker.filter_map(std::result::Result::ok) {
            if !item.file_type().is_file() {
                continue;
            }
            let name = item.file_name().to_string_lossy();
            if name.starts_with('.')
                || !visible(&name, false, false)
                || name.to_ascii_lowercase().ends_with(".md")
            {
                continue;
            }
            let Ok(rel) = item.path().strip_prefix(&self.root) else {
                continue;
            };
            let rel = rel.to_string_lossy().replace('\\', "/");
            let Ok(meta) = item.metadata() else { continue };
            out.push(file_entry(&rel, &meta, Vec::new(), None));
            if out.len() >= MAX_TREE_FILES {
                break;
            }
        }
        out.sort_by(|a, b| natural_cmp(&a.path, &b.path).then_with(|| a.path.cmp(&b.path)));
        Ok(out)
    }

    /// Preview of one file (see [`FilePreview`]).
    pub fn preview_file(&self, path: &str) -> Result<FilePreview> {
        let entry = self.resolve_entry(path)?;
        let name = parts(path).1;
        let kind = kind_for(name, entry.directory);
        let size = fs::metadata(&entry.abs)?.len();
        let too_large = |size: u64| FilePreview::TooLarge {
            kilobytes: u32::try_from(size.div_ceil(1024)).unwrap_or(u32::MAX),
        };
        let text_or_hex = |abs: &Path| -> Result<FilePreview> {
            Ok(match read_text_capped(abs, PREVIEW_TEXT_CAP)? {
                Some((text, truncated)) => FilePreview::Text {
                    text,
                    truncated,
                    language: language_for(name),
                },
                None => hex(abs)?,
            })
        };
        Ok(match kind {
            FileKind::Folder | FileKind::Audio | FileKind::Video => {
                FilePreview::Unsupported { kind }
            }
            FileKind::Other => {
                if raw::looks_like_text(&entry.abs)? {
                    text_or_hex(&entry.abs)?
                } else {
                    hex(&entry.abs)?
                }
            }
            FileKind::Archive => match raw::archive_entries(&entry.abs, name) {
                Ok(Some((entries, total))) => FilePreview::Archive { entries, total },
                Ok(None) | Err(StorageError::Invalid(_)) => hex(&entry.abs)?,
                Err(error) => return Err(error),
            },
            FileKind::Csv => FilePreview::Csv {
                path: path.to_owned(),
            },
            FileKind::Pdf => FilePreview::Pdf {
                path: path.to_owned(),
                pages: self.pdf_pages(path)?,
            },
            FileKind::Code if name.to_ascii_lowercase().ends_with(".ipynb") => {
                if size > crate::notebook::MAX_NOTEBOOK_BYTES {
                    return Ok(too_large(size));
                }
                // A file that is not really a notebook still shows as JSON text.
                match crate::notebook::preview(&entry.abs) {
                    Ok(preview) => preview,
                    Err(_) => text_or_hex(&entry.abs)?,
                }
            }
            FileKind::Note | FileKind::Text | FileKind::Code | FileKind::Bib => {
                text_or_hex(&entry.abs)?
            }
            FileKind::Image => {
                let dimensions = if raw::is_tiff(name) {
                    if size > raw::MAX_TIFF_BYTES {
                        return Ok(too_large(size));
                    }
                    raw::tiff_dimensions(&entry.abs)
                } else {
                    // JPEG frame headers can sit behind large EXIF/ICC blocks.
                    image_dimensions(&raw::read_bytes(&entry.abs, 0, 512 * 1024)?)
                };
                FilePreview::Image {
                    path: path.to_owned(),
                    width: dimensions.map(|d| d.0),
                    height: dimensions.map(|d| d.1),
                }
            }
            FileKind::Office => {
                if !is_extractable_office(name) {
                    return Ok(FilePreview::Unsupported { kind });
                }
                if size > MAX_OFFICE_BYTES {
                    return Ok(too_large(size));
                }
                match office_text(&entry.abs, PREVIEW_TEXT_CAP) {
                    Ok((text, truncated)) => FilePreview::Text {
                        text,
                        truncated,
                        language: None,
                    },
                    Err(_) => FilePreview::Unsupported { kind },
                }
            }
        })
    }

    /// A regular file the webview may load through the `wsfile` protocol. Same resolution
    /// rules as every other file-manager path (no `..`, links or `.researchos`).
    pub fn raw_file(&self, path: &str) -> Result<raw::RawFile> {
        let entry = self.resolve_entry(path)?;
        if entry.directory {
            return Err(invalid(format!("{path:?} is a folder")));
        }
        let name = parts(path).1;
        let transcode_tiff = raw::is_tiff(name);
        Ok(raw::RawFile {
            size: fs::metadata(&entry.abs)?.len(),
            abs: entry.abs,
            mime: if transcode_tiff {
                "image/png"
            } else {
                raw::mime_for(name)
            },
            transcode_tiff,
        })
    }

    /// Page count the PDF indexer recorded for `path`, if any.
    fn pdf_pages(&self, path: &str) -> Result<Option<u32>> {
        let reader = self.reader.lock();
        let mut stmt = reader.prepare_cached("SELECT pages FROM pdf_index WHERE path = ?1")?;
        match stmt.query_row(params![path], |row| row.get::<_, Option<u32>>(0)) {
            Ok(pages) => Ok(pages),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    /// Replace the tags of a non-note file or folder. Note tags are edited in the note.
    pub fn set_file_tags(&self, path: &str, tags: &[String]) -> Result<Vec<String>> {
        let entry = self.resolve_entry(path)?;
        if !entry.directory && self.is_note_file(&entry) {
            return Err(invalid("Note tags are edited in the note's frontmatter"));
        }
        file_tags::set(&self.root, path, tags)
    }

    /// Every tag with the number of notes and files carrying it, most used first.
    pub fn tags(&self) -> Result<Vec<TagCount>> {
        let mut counts: HashMap<String, u32> = HashMap::new();
        {
            let reader = self.reader.lock();
            let mut stmt = reader.prepare_cached("SELECT tag, count(*) FROM tags GROUP BY tag")?;
            for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, u32>(1)?)))? {
                let (tag, count) = row?;
                *counts.entry(tag).or_default() += count;
            }
        }
        for tags in file_tags::load(&self.root)?.values() {
            for tag in tags {
                *counts.entry(tag.clone()).or_default() += 1;
            }
        }
        let mut out: Vec<TagCount> = counts
            .into_iter()
            .map(|(tag, count)| TagCount { tag, count })
            .collect();
        out.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.tag.cmp(&b.tag)));
        Ok(out)
    }

    /// Groups of byte-identical files (at least 1 KiB): candidates are bucketed by size first,
    /// only buckets with several files are hashed (blake3).
    pub fn find_duplicates(&self) -> Result<Vec<DuplicateGroup>> {
        let walker = WalkDir::new(&self.root).into_iter().filter_entry(|e| {
            e.depth() == 0
                || !(e.file_type().is_dir()
                    && is_skipped_dir_name(&e.file_name().to_string_lossy()))
        });
        let mut by_size: BTreeMap<u64, Vec<(String, PathBuf)>> = BTreeMap::new();
        for entry in walker.filter_map(std::result::Result::ok) {
            if !entry.file_type().is_file() {
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            if meta.len() < MIN_DUPLICATE_BYTES || is_link(&meta) {
                continue;
            }
            if let Some(rel) = self.relativise(entry.path()) {
                by_size
                    .entry(meta.len())
                    .or_default()
                    .push((rel, entry.into_path()));
            }
        }
        let candidates: Vec<(u64, String, PathBuf)> = by_size
            .into_iter()
            .filter(|(_, files)| files.len() > 1)
            .flat_map(|(size, files)| files.into_iter().map(move |(rel, abs)| (size, rel, abs)))
            .collect();
        let hashed: Vec<(u64, String, String)> = candidates
            .into_par_iter()
            .filter_map(|(size, rel, abs)| Some((size, hash_file(&abs).ok()?, rel)))
            .collect();
        let mut groups: BTreeMap<(u64, String), Vec<String>> = BTreeMap::new();
        for (size, hash, rel) in hashed {
            groups.entry((size, hash)).or_default().push(rel);
        }
        let mut out: Vec<DuplicateGroup> = groups
            .into_iter()
            .filter(|(_, paths)| paths.len() > 1)
            .map(|((size, hash), mut paths)| {
                paths.sort();
                DuplicateGroup { hash, size, paths }
            })
            .collect();
        out.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.hash.cmp(&b.hash)));
        Ok(out)
    }

    /// A regular `.md` file with a valid note id.
    fn is_note_file(&self, entry: &Resolved) -> bool {
        !entry.directory && id_for_rel(&entry.rel).is_some_and(|id| id.parse::<NoteId>().is_ok())
    }

    /// Whether the note layer (link rewriting, note index) must handle this entry: a note
    /// file, or a folder with a note-safe path that contains at least one note.
    fn involves_notes(&self, entry: &Resolved) -> bool {
        if !entry.directory {
            return self.is_note_file(entry);
        }
        if !entry.rel.split('/').all(valid_folder_segment) {
            return false;
        }
        WalkDir::new(&entry.abs)
            .min_depth(1)
            .into_iter()
            .filter_map(std::result::Result::ok)
            .filter(|item| item.file_type().is_file())
            .any(|item| {
                item.path()
                    .strip_prefix(&self.root)
                    .ok()
                    .map(|rel| rel.to_string_lossy().replace('\\', "/"))
                    .and_then(|rel| id_for_rel(&rel))
                    .is_some_and(|id| id.parse::<NoteId>().is_ok())
            })
    }

    /// Apply one file operation. Move/Copy/Trash handle several paths; a failing Move puts the
    /// already moved paths back. Affected paths are re-indexed before returning.
    pub fn file_operation(&self, op: FileOp) -> Result<FileOpResult> {
        let _files = self.note_file_operations.lock();
        let folder = |target: &str| (!target.is_empty()).then(|| target.to_owned());
        let mut result = FileOpResult {
            paths: Vec::new(),
            relinked: Vec::new(),
        };
        match op {
            FileOp::Move { paths, target } => {
                let target = folder(&target);
                let mut done: Vec<(&String, String)> = Vec::new();
                for path in &paths {
                    match self.move_one(path, target.as_deref(), None) {
                        Ok((destination, relinked)) => {
                            done.push((path, destination.clone()));
                            result.paths.push(destination);
                            result.relinked.extend(relinked);
                        }
                        Err(error) => {
                            for (original, moved) in done.iter().rev() {
                                // Best effort: the original error is what the caller needs.
                                let _ = self.move_one(moved, parts(original).0, None);
                            }
                            return Err(error);
                        }
                    }
                }
            }
            FileOp::Copy { paths, target } => {
                let target = folder(&target);
                for path in &paths {
                    result.paths.push(self.copy_one(path, target.as_deref())?);
                }
            }
            FileOp::Rename { path, name } => {
                let (destination, relinked) = self.move_one(&path, parts(&path).0, Some(&name))?;
                result.paths.push(destination);
                result.relinked = relinked;
            }
            FileOp::Trash { paths } => {
                for path in &paths {
                    let entry = self.resolve_entry(path)?;
                    if is_structural(&entry.rel) {
                        return Err(invalid(format!(
                            "{path:?} is a workspace folder the app relies on"
                        )));
                    }
                    self.trash_resolved(&entry.rel, &entry.abs, entry.directory)?;
                    file_tags::forget(&self.root, &entry.rel)?;
                    result.paths.push(entry.rel);
                }
            }
            FileOp::NewFolder { parent, name } => {
                let (dir, parent) = self.resolve_folder(parent.as_deref())?;
                if !valid_segment(&name) {
                    return Err(invalid(format!("{name:?} is not a valid folder name")));
                }
                match fs::create_dir(dir.join(&name)) {
                    Ok(()) => {}
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                        return Err(StorageError::Conflict(format!("{name:?} already exists")));
                    }
                    Err(error) => return Err(error.into()),
                }
                result.paths.push(join(parent.as_deref(), &name));
            }
        }
        result.relinked.sort();
        result.relinked.dedup();
        Ok(result)
    }

    /// Move (or, with `name`, rename) one entry into `target`. Returns the new path and the
    /// notes whose links were rewritten.
    fn move_one(
        &self,
        from: &str,
        target: Option<&str>,
        name: Option<&str>,
    ) -> Result<(String, Vec<String>)> {
        let source = self.resolve_entry(from)?;
        if is_structural(&source.rel) {
            return Err(invalid(format!(
                "{from:?} is a workspace folder the app relies on"
            )));
        }
        let (target_dir, target_rel) = self.resolve_folder(target)?;
        if source.directory {
            let mut ancestor = target_rel.as_deref();
            while let Some(path) = ancestor {
                if same_path(path, &source.rel) {
                    return Err(invalid("Choose a destination outside the folder"));
                }
                ancestor = parts(path).0;
            }
        }
        if self.involves_notes(&source) {
            let (result, relinked) =
                self.move_note_entry(&source.rel, target_rel.as_deref(), name, Scope::AnyFiles)?;
            let destination = result.destination.unwrap_or_else(|| source.rel.clone());
            file_tags::rekey(&self.root, &source.rel, &destination)?;
            return Ok((destination, relinked));
        }
        let new_name = match name {
            Some(name) if valid_segment(name) => name,
            Some(name) => return Err(invalid(format!("{name:?} is not a valid name"))),
            None => parts(&source.rel).1,
        };
        let destination = join(target_rel.as_deref(), new_name);
        if destination == source.rel {
            return Ok((destination, Vec::new()));
        }
        let dest_abs = target_dir.join(new_name);
        let case_only = same_path(&destination, &source.rel);
        if exists(&dest_abs)?
            && (!case_only || fs::canonicalize(&dest_abs)? != fs::canonicalize(&source.abs)?)
        {
            return Err(StorageError::Conflict(format!(
                "{destination:?} already exists"
            )));
        }
        let old_paths = if source.directory {
            self.paths_under(&source.rel)?
        } else {
            vec![source.rel.clone()]
        };
        rename_item(&source.abs, &dest_abs, case_only)?;
        let finish = file_tags::rekey(&self.root, &source.rel, &destination).and_then(|()| {
            self.apply_with_removals(std::slice::from_ref(&dest_abs), true, old_paths.clone())
                .map(|_| ())
        });
        if let Err(error) = finish {
            rename_item(&dest_abs, &source.abs, case_only).map_err(|restore| {
                io::Error::other(format!(
                    "{error}; could not restore {:?} ({restore})",
                    source.rel
                ))
            })?;
            // Undo what finished before the failure, best effort.
            let _ = file_tags::rekey(&self.root, &destination, &source.rel);
            let _ = self.apply_with_removals(
                std::slice::from_ref(&source.abs),
                true,
                old_paths
                    .iter()
                    .map(|p| crate::note_files::replaced_path(p, &source.rel, &destination))
                    .collect(),
            );
            return Err(error);
        }
        Ok((destination, Vec::new()))
    }

    /// Copy one entry into `target` under a free name (`name-copy`, `name-copy-2`, ...).
    fn copy_one(&self, from: &str, target: Option<&str>) -> Result<String> {
        let source = self.resolve_entry(from)?;
        let (target_dir, target_rel) = self.resolve_folder(target)?;
        if source.directory {
            let mut ancestor = target_rel.as_deref();
            while let Some(path) = ancestor {
                if same_path(path, &source.rel) {
                    return Err(invalid("Choose a destination outside the folder"));
                }
                ancestor = parts(path).0;
            }
        }
        if self.involves_notes(&source) {
            let result = self.copy_note_entry(&source.rel, target_rel.as_deref())?;
            let destination = result.destination.unwrap_or_else(|| source.rel.clone());
            file_tags::duplicate(&self.root, &source.rel, &destination)?;
            return Ok(destination);
        }
        let name = parts(&source.rel).1;
        let (stem, extension) = match name.rfind('.').filter(|&dot| dot > 0 && !source.directory) {
            Some(dot) => (&name[..dot], &name[dot..]),
            None => (name, ""),
        };
        let mut candidate = name.to_owned();
        let mut next = 1;
        while exists(&target_dir.join(&candidate))? {
            candidate = if next == 1 {
                format!("{stem}-copy{extension}")
            } else {
                format!("{stem}-copy-{next}{extension}")
            };
            next += 1;
        }
        let destination = join(target_rel.as_deref(), &candidate);
        let dest_abs = target_dir.join(&candidate);
        let staging = tempfile::Builder::new()
            .prefix(".ros-copy-")
            .tempdir_in(&target_dir)?;
        let staged = staging.path().join("entry");
        copy_tree(&source.abs, source.directory, &staged)?;
        rename_noreplace(&staged, &dest_abs)?;
        file_tags::duplicate(&self.root, &source.rel, &destination)?;
        self.apply(std::slice::from_ref(&dest_abs), true)?;
        Ok(destination)
    }
}

/// Hash of a file's bytes (hex), shared by duplicate detection and copy verification.
pub(crate) fn hash_file(path: &Path) -> io::Result<String> {
    let mut hasher = blake3::Hasher::new();
    hasher.update_reader(fs::File::open(path)?)?;
    Ok(hasher.finalize().to_hex().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_order_compares_digit_runs_by_value_and_ignores_case() {
        let mut names = vec![
            "file10.txt",
            "File2.txt",
            "file1.txt",
            "a",
            "B",
            "file01.txt",
            "file 3.txt",
            "é",
        ];
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(
            names,
            [
                "a",
                "B",
                "file 3.txt",
                "file1.txt",
                "file01.txt",
                "File2.txt",
                "file10.txt",
                "é"
            ]
        );
        assert_eq!(natural_cmp("a", "a"), Ordering::Equal);
        assert_eq!(natural_cmp("a1", "a"), Ordering::Greater);
        assert_eq!(
            natural_cmp("x99999999999999999999", "x100000000000000000000"),
            Ordering::Less
        );
    }

    #[test]
    fn segments_allow_spaces_but_not_traversal_devices_or_internals() {
        for ok in [
            "Paper A.pdf",
            "a",
            ".git",
            "x.tar.gz",
            "ü ber",
            "COM10",
            "console.txt",
        ] {
            assert!(valid_segment(ok), "{ok}");
        }
        for bad in [
            "",
            ".",
            "..",
            ".researchos",
            ".RESEARCHOS",
            ".ros-copy-1",
            "a/b",
            "a\\b",
            "c:",
            "a:b",
            "a.",
            "a ",
            "NUL",
            "com1",
            "lpt9.txt",
            "x?y",
            "tab\there",
            "pipe|",
            "quote\"",
        ] {
            assert!(!valid_segment(bad), "{bad:?}");
        }
        assert!(!valid_segment(&"x".repeat(256)));
    }

    #[test]
    fn visibility_hides_internals_and_gates_dot_folders() {
        assert!(!visible(".researchos", true, true));
        assert!(!visible(".ros-copy-x", true, true));
        assert!(!visible(".git", true, false));
        assert!(visible(".git", true, true));
        assert!(visible(".gitignore", false, false));
    }

    #[test]
    fn hash_file_matches_blake3_of_the_bytes() {
        let dir = tempfile::tempdir().expect("tmp");
        let path = dir.path().join("f.bin");
        fs::write(&path, b"hello").expect("write");
        assert_eq!(
            hash_file(&path).expect("hash"),
            blake3::hash(b"hello").to_hex().to_string()
        );
        assert!(hash_file(&dir.path().join("missing")).is_err());
    }
}
