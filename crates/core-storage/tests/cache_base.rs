//! Own test binary: `set_cache_base` is process-wide.

use std::fs;

use core_domain::WorkspaceKind;
use core_storage::{Index, cache, create_workspace, workspace_id_for};

#[test]
fn redirected_caches_live_outside_the_workspace_and_old_ones_are_dropped() {
    let base = tempfile::tempdir().expect("base");
    let lib = tempfile::tempdir().expect("library");
    assert!(cache::set_cache_base(base.path().to_path_buf()));
    assert!(
        !cache::set_cache_base(base.path().join("other")),
        "first call wins"
    );
    assert_eq!(cache::cache_base(), Some(base.path()));

    let root = lib.path().join("Thesis");
    create_workspace(&root, "Thesis", WorkspaceKind::Research).expect("ws");
    fs::write(root.join("notes/a.md"), "# A\nbody").expect("note");
    let legacy = root.join(".researchos/cache");
    fs::create_dir_all(&legacy).expect("legacy");
    fs::write(legacy.join("index.db"), "stale").expect("stale db");

    let index = Index::open(&root).expect("open");
    index.full_scan(&mut |_, _| {}).expect("scan");
    let db = base
        .path()
        .join(workspace_id_for(&root).as_str())
        .join("index.db");
    assert!(db.is_file(), "cache in the base: {}", db.display());
    assert!(!legacy.exists(), "the in-workspace cache is removed");
    assert_eq!(index.stats().expect("stats").notes, 1);
}
