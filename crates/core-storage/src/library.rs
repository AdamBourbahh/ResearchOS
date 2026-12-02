//! The library folder: every workspace (and the Inbox) lives directly inside it, so one
//! external sync tool covers them all. Each device discovers the workspaces it finds there;
//! the per-install registry only remembers recents.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use core_domain::{SyncConflict, SyncTool, WORKSPACE_CONFIG_PATH, Workspace, WorkspaceKind};
use walkdir::WalkDir;

use crate::knowledge::is_link;
use crate::workspace::{canonical_path, open_workspace};
use crate::{Result, StorageError};

/// Syncthing ignore rules written at the library root. Caches normally live outside the
/// library (see `cache.rs`); these cover caches left by older versions and OS clutter.
pub const STIGNORE: &str = "// Written by ALL-IN-ONE. Caches are per device and rebuilt on open.\n\
(?d)**/.researchos/cache\n\
(?d)**/.researchos/agent_context\n\
(?d).DS_Store\n\
(?d)Thumbs.db\n\
(?d)desktop.ini\n";

/// Conflict copies reported at most.
pub const MAX_CONFLICTS: usize = 500;

/// Create the library folder and its `.stignore` (kept when the user edited it).
pub fn ensure_library(library: &Path) -> Result<()> {
    fs::create_dir_all(library)?;
    let ignore = library.join(".stignore");
    match fs::read_to_string(&ignore) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => fs::write(ignore, STIGNORE)?,
        Err(e) => return Err(e.into()),
        // A file the user edited is kept; only rules added since it was written are appended.
        Ok(current) => {
            let missing: Vec<&str> = STIGNORE
                .lines()
                .filter(|l| l.starts_with("(?d)") && !current.lines().any(|c| c.trim() == *l))
                .collect();
            if !missing.is_empty() {
                let mut next = current;
                if !next.ends_with('\n') {
                    next.push('\n');
                }
                for line in missing {
                    next.push_str(line);
                    next.push('\n');
                }
                fs::write(ignore, next)?;
            }
        }
    }
    Ok(())
}

/// True when `root` is the library itself or lies below it.
pub fn is_inside(library: &Path, root: &Path) -> bool {
    canonical_path(root).starts_with(canonical_path(library))
}

/// Workspaces directly inside the library (hidden folders skipped), by folder name.
pub fn discover(library: &Path) -> Vec<Workspace> {
    let Ok(entries) = fs::read_dir(library) else {
        return Vec::new();
    };
    let mut found: Vec<Workspace> = entries
        .filter_map(std::result::Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .filter(|e| e.path().join(WORKSPACE_CONFIG_PATH).is_file())
        .filter_map(|e| open_workspace(&e.path()).ok())
        .collect();
    found.sort_by(|a, b| a.root.cmp(&b.root));
    found
}

/// Give every subject its own workspace in the library and keep the links current. Run
/// with `before = None` at startup (only creates and links) and with the previous subject
/// names after a catalog save: a save that drops exactly one subject and adds exactly one
/// is a rename (the workspace follows it); other dropped subjects leave their workspace
/// unlinked. Workspaces are never deleted or moved. Returns the workspaces it created.
pub fn sync_subject_workspaces(
    library: &Path,
    before: Option<&[String]>,
    subjects: &[String],
) -> Result<Vec<Workspace>> {
    let same = |a: &str, b: &str| a.trim().eq_ignore_ascii_case(b.trim());
    let inbox = canonical_path(&library.join("Inbox"));
    let mut found: Vec<Workspace> = discover(library)
        .into_iter()
        .filter(|ws| Path::new(&ws.root) != inbox)
        .collect();
    let mut dirty = vec![false; found.len()];

    if let Some(before) = before {
        let removed: Vec<&String> = before
            .iter()
            .filter(|old| !subjects.iter().any(|s| same(s, old)))
            .collect();
        let added: Vec<&String> = subjects
            .iter()
            .filter(|new| !before.iter().any(|b| same(b, new)))
            .collect();
        let renamed = (removed.len() == 1 && added.len() == 1).then(|| (removed[0], added[0]));
        for (ws, dirty) in found.iter_mut().zip(dirty.iter_mut()) {
            let Some(linked) = ws.config.subject.clone() else {
                continue;
            };
            if let Some((old, new)) = renamed
                && same(&linked, old)
            {
                if same(&ws.config.name, old) {
                    ws.config.name.clone_from(new);
                }
                ws.config.subject = Some(new.clone());
                *dirty = true;
            } else if removed.iter().any(|old| same(&linked, old)) {
                ws.config.subject = None;
                *dirty = true;
            }
        }
    }

    let mut missing = Vec::new();
    for subject in subjects {
        let subject = subject.trim();
        if subject.is_empty() {
            continue;
        }
        let linked = found.iter().position(|ws| {
            ws.config
                .subject
                .as_deref()
                .is_some_and(|s| same(s, subject))
        });
        let target = linked.or_else(|| {
            found
                .iter()
                .position(|ws| ws.config.subject.is_none() && same(&ws.config.name, subject))
        });
        match target {
            Some(i) => {
                if found[i].config.subject.as_deref() != Some(subject) {
                    found[i].config.subject = Some(subject.to_owned());
                    dirty[i] = true;
                }
            }
            None => missing.push(subject.to_owned()),
        }
    }

    for (ws, dirty) in found.iter().zip(dirty) {
        if dirty {
            crate::workspace::save_config(Path::new(&ws.root), &ws.config)?;
        }
    }
    let mut created = Vec::with_capacity(missing.len());
    if !missing.is_empty() {
        ensure_library(library)?;
    }
    for subject in missing {
        let root = folder_for(library, &subject);
        let mut ws = crate::create_workspace(&root, &subject, WorkspaceKind::Course)?;
        ws.config.subject = Some(subject);
        crate::workspace::save_config(&root, &ws.config)?;
        created.push(ws);
    }
    Ok(created)
}

/// A free folder inside the library for a workspace called `name`: characters no OS
/// accepts are replaced, and ` (2)`, ` (3)`... is appended when the name is taken.
pub fn folder_for(library: &Path, name: &str) -> PathBuf {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"/\\|?*".contains(c) {
                '-'
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned.trim().trim_end_matches('.').trim();
    let base: String = if trimmed.is_empty() || trimmed.starts_with('.') {
        "Workspace".to_owned()
    } else {
        trimmed.chars().take(80).collect()
    };
    let mut candidate = library.join(&base);
    let mut n = 2;
    while candidate.exists() {
        candidate = library.join(format!("{base} ({n})"));
        n += 1;
    }
    candidate
}

/// Move the workspace folder at `root` into the library and return its new path. A rename
/// is tried first; across disks the folder is copied (without its cache) and the original
/// goes to the OS trash. Nothing is overwritten.
pub fn move_into(library: &Path, root: &Path) -> Result<PathBuf> {
    let root = canonical_path(root);
    if !root.join(WORKSPACE_CONFIG_PATH).is_file() {
        return Err(StorageError::NotFound(format!(
            "no workspace at {}",
            root.display()
        )));
    }
    if is_inside(library, &root) {
        return Err(StorageError::Conflict(format!(
            "{} is already in the library",
            root.display()
        )));
    }
    if is_inside(&root, library) {
        return Err(StorageError::Invalid(
            "the library is inside this workspace; choose another library folder".into(),
        ));
    }
    ensure_library(library)?;
    let name = root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let dest = folder_for(library, &name);
    match fs::rename(&root, &dest) {
        Ok(()) => return Ok(dest),
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => return Err(error.into()),
        Err(_) => {}
    }
    if let Err(error) = copy_without_cache(&root, &dest) {
        let _ = fs::remove_dir_all(&dest);
        return Err(error);
    }
    if let Err(error) = trash::delete(&root) {
        eprintln!(
            "[library] copied {} but could not trash the original: {error}",
            root.display()
        );
    }
    Ok(dest)
}

fn is_cache_dir(path: &Path) -> bool {
    path.file_name().is_some_and(|n| n == "cache")
        && path
            .parent()
            .and_then(Path::file_name)
            .is_some_and(|n| n == ".researchos")
}

fn copy_without_cache(source: &Path, dest: &Path) -> Result<()> {
    for item in WalkDir::new(source)
        .into_iter()
        .filter_entry(|e| !is_cache_dir(e.path()))
    {
        let item = item.map_err(io::Error::other)?;
        let meta = fs::symlink_metadata(item.path())?;
        if is_link(&meta) || !(meta.is_dir() || meta.is_file()) {
            return Err(StorageError::Invalid(format!(
                "{} is a link or special file; move this workspace by hand",
                item.path().display()
            )));
        }
        let tail = item.path().strip_prefix(source).map_err(io::Error::other)?;
        let target = dest.join(tail);
        if meta.is_dir() {
            fs::create_dir(&target)?;
        } else {
            fs::copy(item.path(), &target)?;
        }
    }
    Ok(())
}

/// Which tool left `name` as a conflict copy, if it is one.
pub fn conflict_tool(name: &str) -> Option<SyncTool> {
    if let Some(at) = name.find(".sync-conflict-") {
        let tail = &name.as_bytes()[at + ".sync-conflict-".len()..];
        let digits = |r: std::ops::Range<usize>| {
            tail.get(r)
                .is_some_and(|s| s.iter().all(u8::is_ascii_digit))
        };
        if digits(0..8)
            && tail.get(8) == Some(&b'-')
            && digits(9..15)
            && tail.get(15) == Some(&b'-')
        {
            return Some(SyncTool::Syncthing);
        }
    }
    // Nextcloud: `a (conflicted copy 2026-12-02 031500).md`;
    // Dropbox: `a (Adam's conflicted copy 2026-12-02).md`.
    let conflicted = name
        .find(" (")
        .is_some_and(|at| name[at..].contains("conflicted copy"));
    conflicted.then_some(SyncTool::DropboxOrNextcloud)
}

/// Conflict copies anywhere in the library (caches, `.git` and dependency folders skipped),
/// sorted by path, at most [`MAX_CONFLICTS`].
pub fn find_conflicts(library: &Path) -> Vec<SyncConflict> {
    let library = canonical_path(library);
    let mut out = Vec::new();
    let walker = WalkDir::new(&library).into_iter().filter_entry(|e| {
        !(e.file_type().is_dir()
            && (is_cache_dir(e.path())
                || matches!(
                    e.file_name().to_str(),
                    Some(".git" | "node_modules" | "target" | ".stversions" | ".stfolder")
                )))
    });
    for entry in walker.filter_map(std::result::Result::ok) {
        if !entry.file_type().is_file() {
            continue;
        }
        let Some(tool) = conflict_tool(&entry.file_name().to_string_lossy()) else {
            continue;
        };
        let relative = entry
            .path()
            .strip_prefix(&library)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        out.push(SyncConflict {
            path: entry.path().to_string_lossy().into_owned(),
            relative,
            tool,
        });
        if out.len() >= MAX_CONFLICTS {
            break;
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::create_workspace;
    use core_domain::WorkspaceKind;

    #[test]
    fn discovers_only_workspaces_directly_inside() {
        let lib = tempfile::tempdir().expect("lib");
        create_workspace(
            &lib.path().join("Thesis"),
            "Thesis",
            WorkspaceKind::Research,
        )
        .expect("ws");
        create_workspace(&lib.path().join("Course"), "Algebra", WorkspaceKind::Course).expect("ws");
        create_workspace(
            &lib.path().join(".hidden"),
            "Hidden",
            WorkspaceKind::General,
        )
        .expect("ws");
        create_workspace(
            &lib.path().join("deep/nested"),
            "Nested",
            WorkspaceKind::General,
        )
        .expect("ws");
        fs::create_dir(lib.path().join("plain folder")).expect("dir");
        let names: Vec<_> = discover(lib.path())
            .into_iter()
            .map(|w| w.config.name)
            .collect();
        assert_eq!(names, ["Algebra", "Thesis"]);
        assert!(discover(&lib.path().join("missing")).is_empty());
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    fn linked(library: &Path) -> Vec<(String, Option<String>)> {
        discover(library)
            .into_iter()
            .map(|w| (w.config.name, w.config.subject))
            .collect()
    }

    #[test]
    fn every_subject_gets_one_workspace_and_reruns_change_nothing() {
        let lib = tempfile::tempdir().expect("lib");
        create_workspace(&lib.path().join("Inbox"), "Inbox", WorkspaceKind::General).expect("ws");
        create_workspace(
            &lib.path().join("algebra"),
            "Algebra",
            WorkspaceKind::Course,
        )
        .expect("ws");
        create_workspace(
            &lib.path().join("Thesis"),
            "Thesis",
            WorkspaceKind::Research,
        )
        .expect("ws");
        let subjects = names(&["algebra", "Physics: Waves", "Inbox"]);
        let created = sync_subject_workspaces(lib.path(), None, &subjects).expect("sync");
        let created: Vec<_> = created.iter().map(|w| w.config.name.as_str()).collect();
        assert_eq!(created, ["Physics: Waves", "Inbox"]);
        assert!(lib.path().join("Physics- Waves/notes").is_dir());
        assert!(
            lib.path().join("Inbox (2)").is_dir(),
            "the Inbox is never linked"
        );
        assert_eq!(
            linked(lib.path()),
            [
                ("Inbox".into(), None),
                ("Inbox".into(), Some("Inbox".into())),
                ("Physics: Waves".into(), Some("Physics: Waves".into())),
                ("Thesis".into(), None),
                ("Algebra".into(), Some("algebra".into())),
            ]
        );
        let ws = open_workspace(&lib.path().join("Physics- Waves")).expect("open");
        assert_eq!(ws.config.kind, WorkspaceKind::Course);
        let again = sync_subject_workspaces(lib.path(), Some(&subjects), &subjects).expect("sync");
        assert!(again.is_empty());
    }

    #[test]
    fn renames_follow_and_removed_subjects_only_unlink() {
        let lib = tempfile::tempdir().expect("lib");
        let before = names(&["Algebra", "Physics", "Chemistry"]);
        sync_subject_workspaces(lib.path(), None, &before).expect("sync");
        fs::write(lib.path().join("Algebra/notes/a.md"), "# A").expect("note");

        let renamed = names(&["Linear algebra", "Physics", "Chemistry"]);
        let created = sync_subject_workspaces(lib.path(), Some(&before), &renamed).expect("sync");
        assert!(created.is_empty(), "a rename creates nothing");
        let ws = open_workspace(&lib.path().join("Algebra")).expect("same folder");
        assert_eq!(ws.config.name, "Linear algebra");
        assert_eq!(ws.config.subject.as_deref(), Some("Linear algebra"));
        assert!(lib.path().join("Algebra/notes/a.md").is_file());

        let fewer = names(&["Linear algebra"]);
        sync_subject_workspaces(lib.path(), Some(&renamed), &fewer).expect("sync");
        let physics = open_workspace(&lib.path().join("Physics")).expect("kept");
        assert_eq!(physics.config.subject, None);
        assert_eq!(physics.config.name, "Physics");

        // Startup never unlinks, even when the catalog is momentarily empty.
        let startup = names(&[]);
        sync_subject_workspaces(lib.path(), None, &startup).expect("sync");
        let algebra = open_workspace(&lib.path().join("Algebra")).expect("ws");
        assert_eq!(algebra.config.subject.as_deref(), Some("Linear algebra"));
    }

    #[test]
    fn folder_names_are_cleaned_and_never_reused() {
        let lib = tempfile::tempdir().expect("lib");
        assert_eq!(
            folder_for(lib.path(), "Thesis: 2027?"),
            lib.path().join("Thesis- 2027-")
        );
        fs::create_dir(lib.path().join("Thesis")).expect("dir");
        fs::create_dir(lib.path().join("Thesis (2)")).expect("dir");
        assert_eq!(
            folder_for(lib.path(), " Thesis "),
            lib.path().join("Thesis (3)")
        );
        for odd in ["", "  ", "...", ".hidden"] {
            assert_eq!(
                folder_for(lib.path(), odd),
                lib.path().join("Workspace"),
                "{odd:?}"
            );
        }
    }

    #[test]
    fn moves_a_workspace_in_and_refuses_bad_moves() {
        let lib = tempfile::tempdir().expect("lib");
        let elsewhere = tempfile::tempdir().expect("elsewhere");
        let root = elsewhere.path().join("Old thesis");
        create_workspace(&root, "Old thesis", WorkspaceKind::Research).expect("ws");
        fs::write(root.join("notes/a.md"), "# A").expect("note");
        let library = lib.path().join("ALL-IN-ONE");
        let dest = move_into(&library, &root).expect("move");
        assert_eq!(dest, library.join("Old thesis"));
        assert!(!root.exists());
        assert_eq!(
            fs::read_to_string(dest.join("notes/a.md")).expect("moved"),
            "# A"
        );
        assert_eq!(
            fs::read_to_string(library.join(".stignore")).expect("ignore"),
            STIGNORE
        );
        assert!(matches!(
            move_into(&library, &dest),
            Err(StorageError::Conflict(_))
        ));
        assert!(matches!(
            move_into(&library, &root),
            Err(StorageError::NotFound(_))
        ));
        let outer = elsewhere.path().join("outer");
        create_workspace(&outer, "Outer", WorkspaceKind::General).expect("ws");
        assert!(matches!(
            move_into(&outer.join("lib"), &outer),
            Err(StorageError::Invalid(_))
        ));
    }

    #[test]
    fn edited_stignore_files_only_get_missing_rules() {
        let lib = tempfile::tempdir().expect("lib");
        let ignore = lib.path().join(".stignore");
        fs::write(&ignore, "// mine\n(?d)**/.researchos/cache\nsecret/\n").expect("w");
        ensure_library(lib.path()).expect("ensure");
        let text = fs::read_to_string(&ignore).expect("read");
        assert!(text.starts_with("// mine\n(?d)**/.researchos/cache\nsecret/\n"));
        assert_eq!(text.matches("(?d)**/.researchos/cache").count(), 1);
        assert!(text.contains("(?d)**/.researchos/agent_context\n"));
        ensure_library(lib.path()).expect("again");
        assert_eq!(fs::read_to_string(&ignore).expect("read"), text);
    }

    #[test]
    fn copies_skip_the_cache() {
        let src = tempfile::tempdir().expect("src");
        let dest = tempfile::tempdir().expect("dest");
        let root = src.path().join("ws");
        create_workspace(&root, "W", WorkspaceKind::General).expect("ws");
        fs::create_dir_all(root.join(".researchos/cache")).expect("cache");
        fs::write(root.join(".researchos/cache/index.db"), "db").expect("db");
        fs::write(root.join("notes/n.md"), "n").expect("note");
        let out = dest.path().join("copy");
        copy_without_cache(&root, &out).expect("copy");
        assert!(out.join("notes/n.md").is_file());
        assert!(out.join(".researchos/workspace.toml").is_file());
        assert!(!out.join(".researchos/cache").exists());
    }

    #[test]
    fn recognises_conflict_copies() {
        use SyncTool::*;
        assert_eq!(
            conflict_tool("notes.sync-conflict-20261202-031500-ABCDEFG.md"),
            Some(Syncthing)
        );
        assert_eq!(
            conflict_tool("tasks (conflicted copy 2026-12-02 031500).md"),
            Some(DropboxOrNextcloud)
        );
        assert_eq!(
            conflict_tool("report (Adam's conflicted copy 2026-12-02).docx"),
            Some(DropboxOrNextcloud)
        );
        assert_eq!(conflict_tool("a.sync-conflict-2026.md"), None);
        assert_eq!(conflict_tool("plain.md"), None);

        let lib = tempfile::tempdir().expect("lib");
        let ws = lib.path().join("Thesis");
        fs::create_dir_all(ws.join("notes")).expect("dir");
        fs::create_dir_all(ws.join(".researchos/cache")).expect("dir");
        fs::write(
            ws.join("notes/a.sync-conflict-20261202-031500-ABCDEFG.md"),
            "x",
        )
        .expect("w");
        fs::write(
            ws.join(".researchos/cache/x.sync-conflict-20261202-031500-ABCDEFG.db"),
            "x",
        )
        .expect("w");
        fs::write(
            lib.path()
                .join("todo (conflicted copy 2026-12-02 031500).md"),
            "x",
        )
        .expect("w");
        let found = find_conflicts(lib.path());
        let rel: Vec<_> = found
            .iter()
            .map(|c| (c.relative.as_str(), c.tool))
            .collect();
        assert_eq!(
            rel,
            [
                (
                    "Thesis/notes/a.sync-conflict-20261202-031500-ABCDEFG.md",
                    Syncthing
                ),
                (
                    "todo (conflicted copy 2026-12-02 031500).md",
                    DropboxOrNextcloud
                ),
            ]
        );
    }
}
