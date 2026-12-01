//! Tool toggles: `{ "<workspace id>": { "disabled": ["tool", ...] } }` in the app data dir
//! (never inside the workspace). A missing file or workspace entry enables every tool.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::Path;

use core_domain::WorkspaceId;
use serde::{Deserialize, Serialize};

use crate::{McpError, tools};

const MAX_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkspacePermissions {
    pub disabled: BTreeSet<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Permissions(BTreeMap<String, WorkspacePermissions>);

impl Permissions {
    /// False only when the user disabled `tool` for `workspace`.
    pub fn is_enabled(&self, workspace: &WorkspaceId, tool: &str) -> bool {
        self.0
            .get(workspace.as_str())
            .is_none_or(|w| !w.disabled.contains(tool))
    }

    /// Toggle in memory (see [`set_enabled`] to persist).
    pub fn set(&mut self, workspace: &WorkspaceId, tool: &str, enabled: bool) {
        let entry = self.0.entry(workspace.as_str().to_owned()).or_default();
        if enabled {
            entry.disabled.remove(tool);
        } else {
            entry.disabled.insert(tool.to_owned());
        }
        self.0.retain(|_, w| !w.disabled.is_empty());
    }
}

/// Read the permissions file; a missing file means everything is enabled.
pub fn load(path: &Path) -> Result<Permissions, McpError> {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Permissions::default()),
        Err(e) => return Err(e.into()),
    };
    if bytes.len() as u64 > MAX_BYTES {
        return Err(McpError::Permissions("file exceeds 1 MiB".into()));
    }
    serde_json::from_slice(&bytes).map_err(|e| McpError::Permissions(e.to_string()))
}

/// Enable/disable one tool for a workspace and save atomically; returns the new state.
pub fn set_enabled(
    path: &Path,
    workspace: &WorkspaceId,
    tool: &str,
    enabled: bool,
) -> Result<Permissions, McpError> {
    if !tools::CATALOG.iter().any(|t| t.name == tool) {
        return Err(McpError::UnknownTool(tool.to_owned()));
    }
    let mut perms = load(path)?;
    perms.set(workspace, tool, enabled);
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let bytes =
        serde_json::to_vec_pretty(&perms).map_err(|e| McpError::Permissions(e.to_string()))?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(&bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path).map_err(|e| e.error)?;
    Ok(perms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_enables_everything_and_toggles_persist() {
        let dir = tempfile::tempdir().expect("tmp");
        let path = dir.path().join("data").join("mcp-permissions.json");
        let ws: WorkspaceId = "ws-1".parse().expect("id");
        let other: WorkspaceId = "ws-2".parse().expect("id");
        let p = load(&path).expect("load");
        assert!(p.is_enabled(&ws, "read_note"));

        let p = set_enabled(&path, &ws, "read_note", false).expect("set");
        assert!(!p.is_enabled(&ws, "read_note"));
        assert!(p.is_enabled(&other, "read_note"));
        let raw: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).expect("read")).expect("json");
        assert_eq!(
            raw,
            serde_json::json!({"ws-1": {"disabled": ["read_note"]}})
        );

        let p = set_enabled(&path, &ws, "read_note", true).expect("set");
        assert!(p.is_enabled(&ws, "read_note"));
        assert_eq!(load(&path).expect("load"), Permissions::default());

        assert!(matches!(
            set_enabled(&path, &ws, "rm_rf", false),
            Err(McpError::UnknownTool(_))
        ));
    }

    #[test]
    fn corrupt_file_is_an_error() {
        let dir = tempfile::tempdir().expect("tmp");
        let path = dir.path().join("p.json");
        std::fs::write(&path, "[1,2]").expect("write");
        assert!(matches!(load(&path), Err(McpError::Permissions(_))));
        std::fs::write(&path, r#"{"ws-1":{}}"#).expect("write");
        let ws: WorkspaceId = "ws-1".parse().expect("id");
        assert!(load(&path).expect("load").is_enabled(&ws, "backlinks"));
    }
}
