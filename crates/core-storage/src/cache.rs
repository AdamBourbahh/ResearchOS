//! Where a workspace's rebuildable SQLite cache lives.
//!
//! By default it is `<workspace>/.researchos/cache/`. The desktop app redirects every cache
//! to a per-device folder (`set_cache_base`) so a workspace synced by Syncthing, Nextcloud,
//! Dropbox... never carries a live SQLite database (WAL files corrupt or conflict when two
//! devices copy them). Plain files stay the source of truth either way.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::workspace::{canonical_path, workspace_id_for};

static BASE: OnceLock<PathBuf> = OnceLock::new();

/// Put every cache under `base/<workspace id>/` for the rest of the process. The first call
/// wins; returns whether this call set it.
pub fn set_cache_base(base: PathBuf) -> bool {
    BASE.set(base).is_ok()
}

/// The redirected base, if any (passed on to the MCP server process).
pub fn cache_base() -> Option<&'static Path> {
    BASE.get().map(PathBuf::as_path)
}

/// Cache folder of the workspace at `root`.
pub fn cache_dir(root: &Path) -> PathBuf {
    cache_dir_in(BASE.get().map(PathBuf::as_path), root)
}

pub(crate) fn cache_dir_in(base: Option<&Path>, root: &Path) -> PathBuf {
    let root = canonical_path(root);
    match base {
        Some(base) => base.join(workspace_id_for(&root).as_str()),
        None => root.join(".researchos").join("cache"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_inside_the_workspace_and_a_base_is_per_workspace() {
        let ws = tempfile::tempdir().expect("ws");
        let base = tempfile::tempdir().expect("base");
        assert_eq!(
            cache_dir_in(None, ws.path()),
            canonical_path(ws.path()).join(".researchos/cache")
        );
        let redirected = cache_dir_in(Some(base.path()), ws.path());
        assert_eq!(redirected.parent(), Some(base.path()));
        assert_eq!(
            redirected.file_name().and_then(|n| n.to_str()),
            Some(workspace_id_for(ws.path()).as_str())
        );
    }
}
