//! Creating and opening workspaces.

use std::fs;
use std::path::{Path, PathBuf};

use core_domain::{WORKSPACE_CONFIG_PATH, Workspace, WorkspaceConfig, WorkspaceId, WorkspaceKind};

use crate::{Result, StorageError, now_ms};

/// Strip the Windows verbatim prefix (`\\?\`, `\\?\UNC\`) from a path string.
pub(crate) fn strip_verbatim(s: &str) -> String {
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        rest.to_owned()
    } else {
        s.to_owned()
    }
}

/// Canonical absolute path without the verbatim prefix (falls back to the input when the
/// path cannot be canonicalised, e.g. it does not exist yet).
pub(crate) fn canonical_path(p: &Path) -> PathBuf {
    let c = fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    PathBuf::from(strip_verbatim(&c.to_string_lossy()))
}

fn fnv1a32(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811c_9dc5_u32, |h, &b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    })
}

/// Lowercase ASCII slug of a folder name; never empty.
fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "workspace".to_owned()
    } else {
        trimmed.chars().take(64).collect::<String>()
    }
}

/// Stable id `<slug of folder name>-<8 hex>` derived from the canonical path.
pub fn workspace_id_for(root: &Path) -> WorkspaceId {
    let canon = canonical_path(root);
    let mut key = canon.to_string_lossy().into_owned();
    if cfg!(windows) {
        key = key.to_lowercase();
    }
    let name = canon
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let id = format!(
        "{}-{:08x}",
        slug(&name).trim_end_matches('-'),
        fnv1a32(key.as_bytes())
    );
    // Provably infallible: only [a-z0-9-] characters, non-empty, at most 73 bytes.
    id.parse().expect("generated workspace id is a valid slug")
}

/// Create a new workspace at `root` (created if missing).
pub fn create_workspace(root: &Path, name: &str, kind: WorkspaceKind) -> Result<Workspace> {
    let name = name.trim();
    if name.is_empty() {
        return Err(StorageError::Invalid("workspace name is empty".into()));
    }
    let config_path = root.join(WORKSPACE_CONFIG_PATH);
    if config_path.exists() {
        return Err(StorageError::Conflict(format!(
            "a workspace already exists at {}",
            root.display()
        )));
    }
    fs::create_dir_all(root)?;
    let meta_dir = root.join(".researchos");
    fs::create_dir_all(&meta_dir)?;
    fs::create_dir_all(root.join("notes"))?;
    fs::write(meta_dir.join(".gitignore"), "cache/\n")?;
    let config = WorkspaceConfig::new(name, kind);
    fs::write(&config_path, toml::to_string_pretty(&config)?)?;
    Ok(Workspace {
        id: workspace_id_for(root),
        root: canonical_path(root).to_string_lossy().into_owned(),
        config,
        last_opened: now_ms(),
    })
}

/// Rewrite `.researchos/workspace.toml` of the workspace at `root`.
pub fn save_config(root: &Path, config: &WorkspaceConfig) -> Result<()> {
    let path = root.join(WORKSPACE_CONFIG_PATH);
    if !path.is_file() {
        return Err(StorageError::NotFound(format!(
            "no workspace at {}",
            root.display()
        )));
    }
    let tmp = path.with_extension("toml.tmp");
    fs::write(&tmp, toml::to_string_pretty(config)?)?;
    fs::rename(&tmp, &path)?;
    Ok(())
}

/// Open an existing workspace; `last_opened` is set to now.
pub fn open_workspace(root: &Path) -> Result<Workspace> {
    let config_path = root.join(WORKSPACE_CONFIG_PATH);
    let text = match fs::read_to_string(&config_path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(StorageError::NotFound(format!(
                "no workspace at {}",
                root.display()
            )));
        }
        Err(e) => return Err(e.into()),
    };
    let config: WorkspaceConfig = toml::from_str(&text)?;
    Ok(Workspace {
        id: workspace_id_for(root),
        root: canonical_path(root).to_string_lossy().into_owned(),
        config,
        last_opened: now_ms(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn id_is_stable_and_valid() {
        let dir = tempfile::tempdir().expect("tmp");
        let root = dir.path().join("My Thesis (v2)");
        fs::create_dir_all(&root).expect("mkdir");
        let a = workspace_id_for(&root);
        let b = workspace_id_for(&root);
        assert_eq!(a, b);
        assert!(a.as_str().starts_with("my-thesis-v2-"), "{a}");
        let hex = a.as_str().rsplit('-').next().expect("hex");
        assert_eq!(hex.len(), 8);
        assert!(hex.bytes().all(|c| c.is_ascii_hexdigit()));
        assert!(a.as_str().parse::<WorkspaceId>().is_ok());
        let other = dir.path().join("other");
        fs::create_dir_all(&other).expect("mkdir");
        assert_ne!(workspace_id_for(&other), a);
    }

    #[test]
    fn id_handles_weird_names() {
        let id = workspace_id_for(Path::new("???"));
        assert!(id.as_str().starts_with("workspace-"), "{id}");
        let unicode = workspace_id_for(Path::new("investigación"));
        assert!(unicode.as_str().starts_with("investigaci-n-"), "{unicode}");
    }

    #[test]
    fn strips_verbatim_prefixes() {
        assert_eq!(strip_verbatim(r"\\?\C:\a\b"), r"C:\a\b");
        assert_eq!(strip_verbatim(r"\\?\UNC\srv\share"), r"\\srv\share");
        assert_eq!(strip_verbatim("/home/x"), "/home/x");
    }

    #[test]
    fn create_then_open() {
        let dir = tempfile::tempdir().expect("tmp");
        let root = dir.path().join("ws");
        let ws = create_workspace(&root, "  Thesis  ", WorkspaceKind::Research).expect("create");
        assert_eq!(ws.config.name, "Thesis");
        assert_eq!(ws.config.kind, WorkspaceKind::Research);
        assert!(!ws.root.starts_with(r"\\?\"));
        assert!(root.join("notes").is_dir());
        assert!(root.join(".researchos").is_dir());
        assert_eq!(
            fs::read_to_string(root.join(".researchos/.gitignore")).expect("gitignore"),
            "cache/\n"
        );
        let opened = open_workspace(&root).expect("open");
        assert_eq!(opened.id, ws.id);
        assert_eq!(opened.config, ws.config);
        assert_eq!(opened.root, ws.root);
        assert!(opened.last_opened >= ws.last_opened);
    }

    #[test]
    fn create_conflicts_and_validates() {
        let dir = tempfile::tempdir().expect("tmp");
        let root = dir.path().join("ws");
        assert!(matches!(
            create_workspace(&root, "   ", WorkspaceKind::General),
            Err(StorageError::Invalid(_))
        ));
        assert!(!root.exists(), "nothing created for invalid input");
        create_workspace(&root, "A", WorkspaceKind::General).expect("create");
        assert!(matches!(
            create_workspace(&root, "B", WorkspaceKind::General),
            Err(StorageError::Conflict(_))
        ));
    }

    #[test]
    fn open_missing_is_not_found() {
        let dir = tempfile::tempdir().expect("tmp");
        assert!(matches!(
            open_workspace(dir.path()),
            Err(StorageError::NotFound(_))
        ));
    }

    #[test]
    fn open_corrupt_toml_is_parse_error() {
        let dir = tempfile::tempdir().expect("tmp");
        fs::create_dir_all(dir.path().join(".researchos")).expect("mkdir");
        fs::write(dir.path().join(WORKSPACE_CONFIG_PATH), "name = [").expect("write");
        assert!(matches!(
            open_workspace(dir.path()),
            Err(StorageError::Toml(_))
        ));
    }
}
