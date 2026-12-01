//! The global Inbox: a general-purpose workspace (`workspace.toml` name "Inbox") that collects
//! dropped files, links and text until they are filed into a real workspace.
//!
//! Items live directly in the Inbox root. Captured files are COPIED in (the originals are never
//! touched); filing copies an item into another workspace, verifies the copy by content hash and
//! only then sends the Inbox original to the OS trash, so it works across volumes.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use core_domain::{
    FileEntry, FileKind, InboxCapture, InboxItem, InboxSource, UnixMillis, WORKSPACE_CONFIG_PATH,
    Workspace, WorkspaceKind,
};
use walkdir::WalkDir;

use crate::extract::kind_for;
use crate::file_tags;
use crate::files::{entry_at, hash_file, valid_segment};
use crate::knowledge::is_link;
use crate::note_files::{copy_tree, rename_noreplace};
use crate::workspace::{canonical_path, create_workspace, open_workspace};
use crate::{Result, StorageError, now_ms};

/// Directories above this total size are refused (bytes).
const MAX_CAPTURE_DIR_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// Free-name search bound when publishing an item.
const MAX_NAME_ATTEMPTS: u32 = 10_000;
const SUMMARY_CHARS: usize = 120;

fn invalid(message: impl Into<String>) -> StorageError {
    StorageError::Invalid(message.into())
}

#[derive(Debug)]
pub struct Inbox {
    root: PathBuf,
    workspace: Workspace,
}

impl Inbox {
    /// Open the Inbox at `root`, creating the workspace (name "Inbox", kind general) first when
    /// the folder is not one yet.
    pub fn open_or_create(root: &Path) -> Result<Self> {
        let workspace = if root.join(WORKSPACE_CONFIG_PATH).is_file() {
            open_workspace(root)?
        } else {
            create_workspace(root, "Inbox", WorkspaceKind::General)?
        };
        Ok(Self {
            root: canonical_path(root),
            workspace,
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn workspace(&self) -> &Workspace {
        &self.workspace
    }

    /// Add something to the Inbox; returns the items it created.
    pub fn capture(&self, capture: InboxCapture) -> Result<Vec<InboxItem>> {
        self.capture_at(capture, now_ms())
    }

    fn capture_at(&self, capture: InboxCapture, now: UnixMillis) -> Result<Vec<InboxItem>> {
        let created = match capture {
            InboxCapture::Files { paths } => self.capture_files(&paths, MAX_CAPTURE_DIR_BYTES)?,
            InboxCapture::Link { url, title } => vec![self.capture_link(&url, title, now)?],
            InboxCapture::Text { text } => vec![self.capture_text(&text, now)?],
        };
        created.iter().map(|name| self.item(name)).collect()
    }

    fn capture_files(&self, paths: &[String], max_dir_bytes: u64) -> Result<Vec<String>> {
        let mut sources = Vec::with_capacity(paths.len());
        for path in paths {
            let source = PathBuf::from(path);
            if !source.is_absolute() {
                return Err(invalid(format!("{path:?} is not an absolute path")));
            }
            let meta = fs::symlink_metadata(&source)?;
            if is_link(&meta) || !(meta.is_file() || meta.is_dir()) {
                return Err(invalid(format!("{path:?} is a link or special file")));
            }
            if meta.is_dir() && directory_bytes(&source)? > max_dir_bytes {
                return Err(invalid(format!("{path:?} is larger than 2 GB")));
            }
            sources.push((source, meta.is_dir()));
        }
        let mut created: Vec<String> = Vec::new();
        for (source, directory) in sources {
            let name = sanitize_name(
                &source
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            );
            let published = self
                .stage(|staged| copy_tree(&source, directory, staged))
                .and_then(|staged| self.publish(staged, &name));
            match published {
                Ok(name) => created.push(name),
                Err(error) => {
                    // Undo this call's earlier copies (created exclusively by it).
                    for name in &created {
                        remove_any(&self.root.join(name));
                    }
                    return Err(error);
                }
            }
        }
        Ok(created)
    }

    fn capture_link(&self, url: &str, title: Option<String>, now: UnixMillis) -> Result<String> {
        let parsed = url::Url::parse(url.trim())
            .map_err(|error| invalid(format!("{url:?} is not a valid URL ({error})")))?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err(invalid("Only http and https links can be saved"));
        }
        let host = parsed.host_str().unwrap_or("link").to_owned();
        let title = title
            .map(|t| t.trim().to_owned())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| host.clone());
        let slug_source = if title == host {
            format!("{host} {}", parsed.path())
        } else {
            title.clone()
        };
        let content = format!(
            "---\ntype: link\nurl: {}\ntitle: {}\nadded: {now}\n---\n\n# {title}\n\n{parsed}\n",
            quoted(parsed.as_str())?,
            quoted(&title)?,
        );
        let staged = self.stage(|path| Ok(fs::write(path, &content)?))?;
        self.publish(staged, &format!("{}.md", slug(&slug_source)))
    }

    fn capture_text(&self, text: &str, now: UnixMillis) -> Result<String> {
        let text = text.trim();
        if text.is_empty() {
            return Err(invalid("There is no text to save"));
        }
        let content = format!("---\ntype: text\nadded: {now}\n---\n\n{text}\n");
        let staged = self.stage(|path| Ok(fs::write(path, &content)?))?;
        self.publish(staged, &format!("{}.md", timestamp_name(now)))
    }

    /// Write something into a fresh staging area; returns the staged path (inside `.ros-inbox-*`,
    /// which is hidden from listings).
    fn stage(&self, fill: impl FnOnce(&Path) -> Result<()>) -> Result<PathBuf> {
        let dir = tempfile::Builder::new()
            .prefix(".ros-inbox-")
            .tempdir_in(&self.root)?
            .keep();
        let staged = dir.join("entry");
        if let Err(error) = fill(&staged) {
            remove_any(&dir);
            return Err(error);
        }
        Ok(staged)
    }

    /// Move a staged entry to a free name derived from `name` (`name`, `name-2`, ...) without
    /// replacing anything; returns the final name and removes the staging directory.
    fn publish(&self, staged: PathBuf, name: &str) -> Result<String> {
        let result = (|| {
            let (stem, extension) = split_extension(name);
            for attempt in 1..=MAX_NAME_ATTEMPTS {
                let candidate = if attempt == 1 {
                    name.to_owned()
                } else {
                    format!("{stem}-{attempt}{extension}")
                };
                match rename_noreplace(&staged, &self.root.join(&candidate)) {
                    Ok(()) => return Ok(candidate),
                    Err(StorageError::Conflict(_)) => {}
                    Err(error) => return Err(error),
                }
            }
            Err(StorageError::Conflict(format!("no free name for {name:?}")))
        })();
        if let Some(dir) = staged.parent() {
            remove_any(dir);
        }
        result
    }

    /// Everything in the Inbox, newest first.
    pub fn list(&self) -> Result<Vec<InboxItem>> {
        let mut items = Vec::new();
        for entry in fs::read_dir(&self.root)? {
            let name = entry?.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            if name == "notes"
                && fs::read_dir(self.root.join(&name))
                    .is_ok_and(|mut entries| entries.next().is_none())
            {
                continue; // scaffolding of the workspace template
            }
            if let Ok(item) = self.item(&name) {
                items.push(item);
            }
        }
        items.sort_by(|a, b| b.added.cmp(&a.added).then_with(|| a.name.cmp(&b.name)));
        Ok(items)
    }

    fn item(&self, name: &str) -> Result<InboxItem> {
        let abs = self.root.join(name);
        let meta = fs::symlink_metadata(&abs)?;
        if is_link(&meta) || !(meta.is_file() || meta.is_dir()) {
            return Err(invalid(format!("{name:?} is not an Inbox item")));
        }
        let kind = kind_for(name, meta.is_dir());
        let file_added = meta
            .created()
            .or_else(|_| meta.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
        let mut item = InboxItem {
            path: name.to_owned(),
            name: name.to_owned(),
            kind,
            source: InboxSource::File,
            added: file_added,
            tags: Vec::new(),
            summary: None,
        };
        if kind == FileKind::Note && meta.is_file() {
            let (text, _) = crate::extract::read_text_capped(&abs, 64 * 1024)?.unwrap_or_default();
            let parsed = core_parse::parse_note(&text);
            let property = |key: &str| {
                parsed
                    .properties
                    .iter()
                    .find(|(field, _, _)| field == key)
                    .map(|(_, value, _)| value.clone())
            };
            item.tags = parsed.tags;
            match property("type").as_deref() {
                Some("link") => {
                    item.source = InboxSource::Link;
                    item.summary = property("url");
                }
                Some("text") => {
                    item.source = InboxSource::Text;
                    item.summary = parsed
                        .plain_text
                        .lines()
                        .map(str::trim)
                        .find(|line| !line.is_empty())
                        .map(|line| line.chars().take(SUMMARY_CHARS).collect());
                }
                _ => {}
            }
            if item.source != InboxSource::File
                && let Some(added) = property("added").and_then(|v| v.parse().ok())
            {
                item.added = added;
            }
        } else {
            item.tags = file_tags::load(&self.root)?
                .remove(name)
                .unwrap_or_default();
        }
        Ok(item)
    }

    /// File an Inbox item into the workspace at `target_root` under `folder` (created when
    /// missing; empty = the workspace root), optionally renamed, with `tags` applied (note
    /// frontmatter for Markdown, `file-tags.json` otherwise). The item is copied, verified by
    /// content hash and only then trashed from the Inbox. Never overwrites: an existing
    /// destination fails with `Conflict` and leaves the item in the Inbox. The target index
    /// is not touched: the caller (or its file watcher) re-indexes the returned path.
    pub fn file_to(
        &self,
        item: &str,
        target_root: &Path,
        folder: &str,
        tags: &[String],
        name: Option<&str>,
    ) -> Result<FileEntry> {
        if !valid_segment(item) {
            return Err(invalid(format!("{item:?} is not an Inbox item")));
        }
        let source = self.root.join(item);
        let meta = fs::symlink_metadata(&source).map_err(|error| {
            if error.kind() == io::ErrorKind::NotFound {
                StorageError::NotFound(format!("Inbox item {item:?}"))
            } else {
                error.into()
            }
        })?;
        if is_link(&meta) || !(meta.is_file() || meta.is_dir()) {
            return Err(invalid(format!("{item:?} is not an Inbox item")));
        }
        let tags = file_tags::normalize_tags(tags)?;
        let target = canonical_path(target_root);
        if !target.join(WORKSPACE_CONFIG_PATH).is_file() {
            return Err(StorageError::NotFound(format!(
                "no workspace at {}",
                target_root.display()
            )));
        }
        if target == self.root {
            return Err(invalid("Choose a workspace other than the Inbox"));
        }
        let final_name = match name.map(str::trim).filter(|n| !n.is_empty()) {
            None => item.to_owned(),
            Some(name) if !valid_segment(name) => {
                return Err(invalid(format!("{name:?} is not a valid file name")));
            }
            Some(name) => {
                let (_, original) = split_extension(item);
                if meta.is_file() && !name.contains('.') {
                    format!("{name}{original}")
                } else {
                    name.to_owned()
                }
            }
        };
        let mut dir = target.clone();
        let mut folder_rel: Option<String> = None;
        for segment in folder.split('/').filter(|s| !s.is_empty()) {
            if !valid_segment(segment) {
                return Err(invalid(format!("{folder:?} is not a valid folder")));
            }
            dir.push(segment);
            match fs::create_dir(&dir) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error.into()),
            }
            if is_link(&fs::symlink_metadata(&dir)?) || !dir.is_dir() {
                return Err(invalid(format!("{folder:?} is not a workspace folder")));
            }
            folder_rel = Some(crate::note_files::join(folder_rel.as_deref(), segment));
        }
        let dest = dir.join(&final_name);
        let dest_rel = crate::note_files::join(folder_rel.as_deref(), &final_name);
        if crate::note_files::exists(&dest)? {
            return Err(StorageError::Conflict(format!(
                "{dest_rel:?} already exists"
            )));
        }
        let staging = tempfile::Builder::new()
            .prefix(".ros-copy-")
            .tempdir_in(&dir)?;
        let staged = staging.path().join("entry");
        copy_tree(&source, meta.is_dir(), &staged)?;
        verify_copy(&source, &staged, meta.is_dir())?;
        let is_note = !meta.is_dir() && kind_for(&final_name, false) == FileKind::Note;
        if is_note && !tags.is_empty() {
            let text = String::from_utf8_lossy(&fs::read(&staged)?).into_owned();
            fs::write(&staged, with_frontmatter_tags(&text, &tags))?;
        }
        rename_noreplace(&staged, &dest)?;
        if let Err(error) = trash::delete(&source) {
            // Keep exactly one copy: the Inbox original stays, the new copy goes.
            remove_any(&dest);
            return Err(io::Error::other(error.to_string()).into());
        }
        if !is_note && !tags.is_empty() {
            file_tags::set(&target, &dest_rel, &tags)?;
        }
        file_tags::forget(&self.root, item)?;
        entry_at(&target, &dest_rel)
    }

    /// Send Inbox items to the OS trash. Every name is checked before anything is trashed, so
    /// a bad batch leaves the Inbox untouched.
    pub fn discard(&self, items: &[String]) -> Result<()> {
        let mut targets = Vec::with_capacity(items.len());
        for item in items {
            if !valid_segment(item) || item.starts_with('.') {
                return Err(invalid(format!("{item:?} is not an Inbox item")));
            }
            let path = self.root.join(item);
            let meta = fs::symlink_metadata(&path).map_err(|error| {
                if error.kind() == io::ErrorKind::NotFound {
                    StorageError::NotFound(format!("Inbox item {item:?}"))
                } else {
                    error.into()
                }
            })?;
            if !(meta.is_file() || meta.is_dir() || is_link(&meta)) {
                return Err(invalid(format!("{item:?} is not an Inbox item")));
            }
            targets.push(path);
        }
        if targets.is_empty() {
            return Ok(());
        }
        trash::delete_all(&targets).map_err(|error| io::Error::other(error.to_string()))?;
        for item in items {
            file_tags::forget(&self.root, item)?;
        }
        Ok(())
    }
}

/// Total size of the files below `dir`; links count as an error.
fn directory_bytes(dir: &Path) -> Result<u64> {
    let mut total = 0_u64;
    for entry in WalkDir::new(dir) {
        let entry = entry.map_err(io::Error::other)?;
        let meta = fs::symlink_metadata(entry.path())?;
        if is_link(&meta) {
            return Err(invalid("This folder contains a linked file"));
        }
        if meta.is_file() {
            total = total.saturating_add(meta.len());
        }
    }
    Ok(total)
}

/// Fail unless `copy` has exactly the files and bytes of `source`.
fn verify_copy(source: &Path, copy: &Path, directory: bool) -> Result<()> {
    let mismatch = || StorageError::Io(io::Error::other("the copy does not match the original"));
    if !directory {
        return if hash_file(source)? == hash_file(copy)? {
            Ok(())
        } else {
            Err(mismatch())
        };
    }
    let mut copied = 0_usize;
    for entry in WalkDir::new(source).min_depth(1) {
        let entry = entry.map_err(io::Error::other)?;
        let tail = entry
            .path()
            .strip_prefix(source)
            .map_err(io::Error::other)?;
        let twin = copy.join(tail);
        if entry.file_type().is_dir() {
            if !twin.is_dir() {
                return Err(mismatch());
            }
        } else if hash_file(entry.path())? != hash_file(&twin)? {
            return Err(mismatch());
        }
        copied += 1;
    }
    if WalkDir::new(copy).min_depth(1).into_iter().count() != copied {
        return Err(mismatch());
    }
    Ok(())
}

/// Best-effort removal of something this module created.
fn remove_any(path: &Path) {
    let _ = if path.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    };
}

/// A name that is valid in the Inbox: invalid characters become `_`.
fn sanitize_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"|?*/\\".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let cleaned = cleaned.trim_end_matches(['.', ' ']).to_owned();
    if valid_segment(&cleaned) {
        cleaned
    } else {
        format!("file-{}", cleaned.trim_matches(['.', ' ']))
            .trim_end_matches('-')
            .to_owned()
    }
}

/// `("name", ".ext")`; no extension for dot-files and names without a dot.
fn split_extension(name: &str) -> (&str, &str) {
    match name.rfind('.').filter(|&dot| dot > 0) {
        Some(dot) => (&name[..dot], &name[dot..]),
        None => (name, ""),
    }
}

/// Lowercase ASCII slug of at most 60 characters; never empty.
fn slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out: String = out.trim_matches('-').chars().take(60).collect();
    let out = out.trim_matches('-');
    if out.is_empty() {
        "link".to_owned()
    } else {
        out.to_owned()
    }
}

/// YAML double-quoted scalar (JSON strings are valid YAML).
fn quoted(value: &str) -> Result<String> {
    Ok(serde_json::to_string(value)?)
}

/// `YYYY-MM-DD-HHMMSS` (UTC) of a Unix timestamp in milliseconds.
fn timestamp_name(ms: UnixMillis) -> String {
    let secs = ms.div_euclid(1000);
    let days = secs.div_euclid(86_400);
    let rest = secs.rem_euclid(86_400);
    // Civil-from-days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}-{:02}{:02}{:02}",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

fn tag_scalar(tag: &str) -> String {
    if tag
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '/' | '.'))
    {
        tag.to_owned()
    } else {
        serde_json::to_string(tag).unwrap_or_else(|_| format!("\"{tag}\""))
    }
}

/// Existing frontmatter tags of one `tags:` entry starting at `lines[start]`:
/// the tags and how many lines the entry spans.
fn frontmatter_tags(lines: &[&str], start: usize) -> (Vec<String>, usize) {
    let value = lines[start].trim_start_matches("tags:").trim();
    let clean = |s: &str| s.trim().trim_matches(['"', '\'']).trim().to_owned();
    if value.is_empty() {
        let mut tags = Vec::new();
        let mut span = 1;
        for line in &lines[start + 1..] {
            let Some(item) = line.trim_start().strip_prefix('-') else {
                break;
            };
            tags.push(clean(item));
            span += 1;
        }
        return (tags, span);
    }
    let inner = value.trim_start_matches('[').trim_end_matches(']');
    (
        inner
            .split(',')
            .map(clean)
            .filter(|t| !t.is_empty())
            .collect(),
        1,
    )
}

/// `text` with `add` merged into the frontmatter `tags` (frontmatter created when missing).
/// Existing tags are kept; the entry is rewritten as an inline list.
fn with_frontmatter_tags(text: &str, add: &[String]) -> String {
    let (bom, body) = match text.strip_prefix('\u{feff}') {
        Some(rest) => ("\u{feff}", rest),
        None => ("", text),
    };
    let eol = if body.contains("\r\n") { "\r\n" } else { "\n" };
    let lines: Vec<&str> = body.split('\n').map(|l| l.trim_end_matches('\r')).collect();
    let closing = (lines.first() == Some(&"---"))
        .then(|| lines[1..].iter().position(|l| *l == "---"))
        .flatten()
        .map(|i| i + 1);
    let merge = |existing: Vec<String>| -> String {
        let mut all: Vec<String> = existing.iter().map(|t| t.to_lowercase()).collect();
        all.extend(add.iter().cloned());
        all.retain(|t| !t.is_empty());
        all.sort();
        all.dedup();
        let list: Vec<String> = all.iter().map(|t| tag_scalar(t)).collect();
        format!("tags: [{}]", list.join(", "))
    };
    match closing {
        None => format!("{bom}---{eol}{}{eol}---{eol}{body}", merge(Vec::new())),
        Some(end) => {
            let mut head: Vec<String> = Vec::new();
            let mut existing = Vec::new();
            let mut i = 1;
            while i < end {
                if lines[i].starts_with("tags:") {
                    let (tags, span) = frontmatter_tags(&lines[..end], i);
                    existing = tags;
                    i += span;
                } else {
                    head.push(lines[i].to_owned());
                    i += 1;
                }
            }
            head.push(merge(existing));
            let mut out = format!("{bom}---{eol}");
            for line in &head {
                out.push_str(line);
                out.push_str(eol);
            }
            out.push_str("---");
            if lines.len() > end + 1 {
                out.push_str(eol);
                out.push_str(&lines[end + 1..].join(eol));
            }
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tag_list(values: &[&str]) -> Vec<String> {
        values.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn timestamp_names_are_utc_and_sortable() {
        assert_eq!(timestamp_name(0), "1970-01-01-000000");
        assert_eq!(timestamp_name(1_700_000_000_000), "2023-11-14-221320");
        assert_eq!(timestamp_name(1_709_251_199_999), "2024-02-29-235959");
    }

    #[test]
    fn slugs_and_names_are_safe() {
        assert_eq!(
            slug("Attention Is All You Need!"),
            "attention-is-all-you-need"
        );
        assert_eq!(slug("  ???  "), "link");
        assert_eq!(slug(&"a".repeat(100)).len(), 60);
        assert_eq!(sanitize_name("a:b?.pdf"), "a_b_.pdf");
        assert_eq!(sanitize_name("CON"), "file-CON");
        assert_eq!(split_extension("a.tar.gz"), ("a.tar", ".gz"));
        assert_eq!(split_extension(".hidden"), (".hidden", ""));
    }

    #[test]
    fn folders_over_the_size_limit_are_refused_without_copying() {
        let dir = tempfile::tempdir().expect("tmp");
        let inbox = Inbox::open_or_create(&dir.path().join("inbox")).expect("inbox");
        let big = dir.path().join("big");
        fs::create_dir_all(big.join("sub")).expect("dirs");
        fs::write(big.join("a.bin"), vec![0_u8; 600]).expect("a");
        fs::write(big.join("sub/b.bin"), vec![0_u8; 600]).expect("b");
        let paths = [big.to_string_lossy().into_owned()];
        assert_eq!(directory_bytes(&big).expect("size"), 1200);
        assert!(matches!(
            inbox.capture_files(&paths, 1199),
            Err(StorageError::Invalid(_))
        ));
        assert!(inbox.list().expect("list").is_empty());
        assert_eq!(
            inbox.capture_files(&paths, 1200).expect("at the limit"),
            ["big"]
        );
    }

    #[test]
    fn discard_trashes_items_and_forgets_their_tags() {
        let dir = tempfile::tempdir().expect("tmp");
        let inbox = Inbox::open_or_create(&dir.path().join("inbox")).expect("inbox");
        let src = dir.path().join("scan.pdf");
        fs::write(&src, b"%PDF-1.4").expect("src");
        let created = inbox
            .capture(InboxCapture::Files {
                paths: vec![src.to_string_lossy().into_owned()],
            })
            .expect("capture");
        let name = created[0].path.clone();
        file_tags::set(inbox.root(), &name, &tag_list(&["todo"])).expect("tag");
        for bad in ["", "..", "../x", ".researchos", "a/b", "missing.pdf"] {
            assert!(inbox.discard(&[bad.to_owned()]).is_err(), "{bad}");
        }
        assert!(
            inbox.root().join(&name).is_file(),
            "failed batch trashes nothing"
        );
        inbox.discard(std::slice::from_ref(&name)).expect("discard");
        assert!(!inbox.root().join(&name).exists());
        assert!(inbox.list().expect("list").is_empty());
        assert!(
            !file_tags::load(inbox.root())
                .expect("tags")
                .contains_key(&name)
        );
        assert!(src.is_file(), "the captured original is untouched");
    }

    #[test]
    fn verify_copy_detects_differences_in_files_and_trees() {
        let dir = tempfile::tempdir().expect("tmp");
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));
        fs::create_dir_all(a.join("sub")).expect("a");
        fs::write(a.join("sub/x.txt"), "same").expect("x");
        copy_tree(&a, true, &b).expect("copy");
        verify_copy(&a, &b, true).expect("identical");
        fs::write(b.join("sub/x.txt"), "diff").expect("tamper");
        assert!(verify_copy(&a, &b, true).is_err());
        fs::write(b.join("sub/x.txt"), "same").expect("restore");
        fs::write(b.join("extra.txt"), "x").expect("extra");
        assert!(verify_copy(&a, &b, true).is_err());
        let (f, g) = (dir.path().join("f"), dir.path().join("g"));
        fs::write(&f, "1").expect("f");
        fs::write(&g, "2").expect("g");
        assert!(verify_copy(&f, &g, false).is_err());
        fs::write(&g, "1").expect("g");
        verify_copy(&f, &g, false).expect("same file");
    }

    #[test]
    fn frontmatter_tags_are_merged_not_duplicated() {
        let added = tag_list(&["ml", "Paper"]);
        let added = file_tags::normalize_tags(&added).expect("tags");
        assert_eq!(
            with_frontmatter_tags("# Body\n", &added),
            "---\ntags: [ml, paper]\n---\n# Body\n"
        );
        assert_eq!(
            with_frontmatter_tags("---\ntitle: T\ntags: [ML, old]\n---\nBody", &added),
            "---\ntitle: T\ntags: [ml, old, paper]\n---\nBody"
        );
        assert_eq!(
            with_frontmatter_tags("---\ntags:\n  - old\n  - ml\ntitle: T\n---\nBody\n", &added),
            "---\ntitle: T\ntags: [ml, old, paper]\n---\nBody\n"
        );
        assert_eq!(
            with_frontmatter_tags("\u{feff}---\r\ntitle: T\r\n---\r\nBody\r\n", &added),
            "\u{feff}---\r\ntitle: T\r\ntags: [ml, paper]\r\n---\r\nBody\r\n"
        );
        // Only a closing fence and nothing after it.
        assert_eq!(
            with_frontmatter_tags("---\ntitle: T\n---", &added),
            "---\ntitle: T\ntags: [ml, paper]\n---"
        );
        let parsed =
            core_parse::parse_note(&with_frontmatter_tags("---\ntitle: T\n---\nx", &added));
        assert_eq!(parsed.tags, ["ml", "paper"]);
    }
}
