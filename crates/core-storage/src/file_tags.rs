//! Tags of non-note files, stored in `<workspace>/.researchos/file-tags.json` as a JSON object
//! `{ "<workspace-relative path>": ["tag", ...] }` (paths sorted, tags sorted and unique).
//! Note tags live in the notes' frontmatter and are not handled here.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

use parking_lot::Mutex;

use crate::knowledge::atomic_write;
use crate::{Result, StorageError};

const TAGS_FILE: &str = ".researchos/file-tags.json";
const MAX_TAG_CHARS: usize = 64;

/// Serialises read-modify-write cycles of every workspace's tag file in this process.
static WRITES: Mutex<()> = Mutex::new(());

pub(crate) type TagMap = BTreeMap<String, Vec<String>>;

/// Lowercase, `#`-less, whitespace-free tag; `None` when nothing is left.
pub(crate) fn normalize_tag(raw: &str) -> Result<Option<String>> {
    let tag = raw
        .trim()
        .trim_start_matches('#')
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("-")
        .to_lowercase();
    if tag.is_empty() {
        return Ok(None);
    }
    if tag.chars().count() > MAX_TAG_CHARS || tag.chars().any(char::is_control) {
        return Err(StorageError::Invalid(format!("{raw:?} is not a valid tag")));
    }
    Ok(Some(tag))
}

/// Normalised, sorted, de-duplicated tags.
pub(crate) fn normalize_tags(raw: &[String]) -> Result<Vec<String>> {
    let mut tags = Vec::with_capacity(raw.len());
    for tag in raw {
        tags.extend(normalize_tag(tag)?);
    }
    tags.sort();
    tags.dedup();
    Ok(tags)
}

/// All file tags of the workspace at `root` (empty when the file does not exist yet).
pub(crate) fn load(root: &Path) -> Result<TagMap> {
    match fs::read(root.join(TAGS_FILE)) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(TagMap::new()),
        Err(error) => Err(error.into()),
    }
}

/// Apply `change` to the tag map and write it back atomically when it reported a change.
fn update(root: &Path, change: impl FnOnce(&mut TagMap) -> bool) -> Result<()> {
    let _writes = WRITES.lock();
    let mut tags = load(root)?;
    if change(&mut tags) {
        let mut json = serde_json::to_string_pretty(&tags)?;
        json.push('\n');
        atomic_write(&root.join(TAGS_FILE), json.as_bytes())?;
    }
    Ok(())
}

/// Replace the tags of `path` (no tags removes the entry). Returns the stored tags.
pub(crate) fn set(root: &Path, path: &str, tags: &[String]) -> Result<Vec<String>> {
    let tags = normalize_tags(tags)?;
    update(root, |map| {
        if tags.is_empty() {
            map.remove(path).is_some()
        } else {
            map.insert(path.to_owned(), tags.clone()).as_ref() != Some(&tags)
        }
    })?;
    Ok(tags)
}

/// `path` equals `prefix` or lies below it.
fn under(path: &str, prefix: &str) -> bool {
    path.strip_prefix(prefix)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// Re-key every entry at or below `from` to `to` (after a move or rename).
pub(crate) fn rekey(root: &Path, from: &str, to: &str) -> Result<()> {
    update(root, |map| {
        let moved: Vec<String> = map.keys().filter(|key| under(key, from)).cloned().collect();
        for key in &moved {
            if let Some(tags) = map.remove(key) {
                map.insert(format!("{to}{}", &key[from.len()..]), tags);
            }
        }
        !moved.is_empty()
    })
}

/// Duplicate every entry at or below `from` under `to` (after a copy).
pub(crate) fn duplicate(root: &Path, from: &str, to: &str) -> Result<()> {
    update(root, |map| {
        let copies: Vec<(String, Vec<String>)> = map
            .iter()
            .filter(|(key, _)| under(key, from))
            .map(|(key, tags)| (format!("{to}{}", &key[from.len()..]), tags.clone()))
            .collect();
        let changed = !copies.is_empty();
        map.extend(copies);
        changed
    })
}

/// Drop every entry at or below `path` (after a trash).
pub(crate) fn forget(root: &Path, path: &str) -> Result<()> {
    update(root, |map| {
        let before = map.len();
        map.retain(|key, _| !under(key, path));
        map.len() != before
    })
}

/// Drop entries whose file no longer exists; returns how many were removed.
pub(crate) fn prune(root: &Path) -> Result<usize> {
    let mut removed = 0;
    update(root, |map| {
        let before = map.len();
        map.retain(|key, _| fs::symlink_metadata(root.join(key)).is_ok());
        removed = before - map.len();
        removed > 0
    })?;
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn tags_are_normalised_sorted_and_unique() {
        assert_eq!(
            normalize_tags(&strings(&[
                "#Physics",
                "physics",
                " Deep Learning ",
                "",
                "a"
            ]))
            .expect("tags"),
            ["a", "deep-learning", "physics"]
        );
        assert!(normalize_tag(&"x".repeat(65)).is_err());
        assert!(normalize_tag("bad\u{7}tag").is_err());
        assert_eq!(normalize_tag("  # ").expect("blank"), None);
    }

    #[test]
    fn set_load_roundtrip_is_sorted_json_and_atomic() {
        let dir = tempfile::tempdir().expect("tmp");
        let root = dir.path();
        assert!(load(root).expect("missing file").is_empty());
        set(root, "b/two.pdf", &strings(&["z", "A"])).expect("set");
        set(root, "a.pdf", &strings(&["x"])).expect("set");
        let text = fs::read_to_string(root.join(TAGS_FILE)).expect("file");
        assert!(text.find("a.pdf").expect("a") < text.find("b/two.pdf").expect("b"));
        assert_eq!(load(root).expect("load")["b/two.pdf"], ["a", "z"]);
        // Empty tags remove the entry; leftover temp files do not exist.
        set(root, "a.pdf", &[]).expect("clear");
        assert!(!load(root).expect("load").contains_key("a.pdf"));
        let names: Vec<_> = fs::read_dir(root.join(".researchos"))
            .expect("ls")
            .map(|e| e.expect("e").file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["file-tags.json"]);
    }

    #[test]
    fn rekey_duplicate_forget_and_prune_follow_folder_prefixes() {
        let dir = tempfile::tempdir().expect("tmp");
        let root = dir.path();
        fs::create_dir_all(root.join("new")).expect("dir");
        fs::write(root.join("new/a.pdf"), "x").expect("file");
        set(root, "old/a.pdf", &strings(&["one"])).expect("a");
        set(root, "old", &strings(&["folder"])).expect("folder");
        set(root, "older/b.pdf", &strings(&["keep"])).expect("sibling");
        rekey(root, "old", "new").expect("rekey");
        let map = load(root).expect("load");
        assert_eq!(map["new/a.pdf"], ["one"]);
        assert_eq!(map["new"], ["folder"]);
        assert!(map.contains_key("older/b.pdf"), "prefix must respect '/'");
        duplicate(root, "new", "copy").expect("duplicate");
        assert_eq!(load(root).expect("load")["copy/a.pdf"], ["one"]);
        forget(root, "copy").expect("forget");
        assert!(!load(root).expect("load").contains_key("copy/a.pdf"));
        // `new/a.pdf` and `new` exist on disk; `older/b.pdf` does not.
        assert_eq!(prune(root).expect("prune"), 1);
        assert!(!load(root).expect("load").contains_key("older/b.pdf"));
        assert_eq!(prune(root).expect("nothing left"), 0);
    }

    #[test]
    fn corrupt_json_is_reported_not_overwritten() {
        let dir = tempfile::tempdir().expect("tmp");
        fs::create_dir(dir.path().join(".researchos")).expect("dir");
        fs::write(dir.path().join(TAGS_FILE), "{ nope").expect("corrupt");
        assert!(matches!(
            set(dir.path(), "a", &strings(&["t"])),
            Err(StorageError::Json(_))
        ));
        assert_eq!(
            fs::read_to_string(dir.path().join(TAGS_FILE)).expect("kept"),
            "{ nope"
        );
    }
}
