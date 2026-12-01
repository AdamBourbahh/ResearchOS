//! Per-workspace policy kept in the app data dir (never inside the workspace):
//! `{ "<workspace id>": { "disabled": [tool, ...], "writeApproved": bool, "denyPaths": [glob, ...] } }`.
//!
//! * `disabled`: tools the user switched off. A missing file or entry enables every read tool.
//! * `writeApproved`: the user approved write tools for this workspace id. A cloned workspace
//!   controls its own `workspace.toml`, so `allowWriteTools = true` there is not enough: write
//!   tools need both that flag and this approval.
//! * `denyPaths`: extra deny globs, unioned with `agentRules.denyPaths` (they can only add
//!   denials, never lift the workspace's own rules).

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;

use core_domain::WorkspaceId;
use serde::{Deserialize, Serialize};

use crate::{DenyRules, McpError, tools};

const MAX_BYTES: u64 = 1024 * 1024;

/// Serialises read-modify-write cycles of the permissions file inside this process.
static WRITE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct WorkspacePermissions {
    pub disabled: BTreeSet<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub write_approved: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub deny_paths: Vec<String>,
}

impl WorkspacePermissions {
    fn is_default(&self) -> bool {
        self.disabled.is_empty() && !self.write_approved && self.deny_paths.is_empty()
    }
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

    /// Whether the user approved write tools for `workspace` (default: no).
    pub fn write_approved(&self, workspace: &WorkspaceId) -> bool {
        self.0
            .get(workspace.as_str())
            .is_some_and(|w| w.write_approved)
    }

    /// App-level deny globs for `workspace` (union with the workspace's own rules).
    pub fn deny_paths(&self, workspace: &WorkspaceId) -> &[String] {
        self.0
            .get(workspace.as_str())
            .map_or(&[], |w| w.deny_paths.as_slice())
    }

    /// Deny rules = workspace `agentRules.denyPaths` plus the app-data list.
    pub fn deny_rules(
        &self,
        workspace: &WorkspaceId,
        workspace_patterns: &[String],
    ) -> Result<DenyRules, McpError> {
        let all: Vec<String> = workspace_patterns
            .iter()
            .chain(self.deny_paths(workspace))
            .cloned()
            .collect();
        DenyRules::new(&all)
    }

    /// Toggle in memory (see [`set_enabled`] to persist).
    pub fn set(&mut self, workspace: &WorkspaceId, tool: &str, enabled: bool) {
        let entry = self.0.entry(workspace.as_str().to_owned()).or_default();
        if enabled {
            entry.disabled.remove(tool);
        } else {
            entry.disabled.insert(tool.to_owned());
        }
        self.prune();
    }

    fn prune(&mut self) {
        self.0.retain(|_, w| !w.is_default());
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

/// Load, mutate and atomically save under the process-wide write lock.
fn update(path: &Path, change: impl FnOnce(&mut Permissions)) -> Result<Permissions, McpError> {
    let _guard = WRITE_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut perms = load(path)?;
    change(&mut perms);
    perms.prune();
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
    update(path, |perms| perms.set(workspace, tool, enabled))
}

/// Approve (or revoke) write tools for a workspace id; returns the new state.
pub fn set_write_approved(
    path: &Path,
    workspace: &WorkspaceId,
    approved: bool,
) -> Result<Permissions, McpError> {
    update(path, |perms| {
        perms
            .0
            .entry(workspace.as_str().to_owned())
            .or_default()
            .write_approved = approved;
    })
}

/// Replace the app-level deny globs for a workspace id (validated); returns the new state.
pub fn set_deny_paths(
    path: &Path,
    workspace: &WorkspaceId,
    patterns: &[String],
) -> Result<Permissions, McpError> {
    DenyRules::new(patterns)?;
    update(path, |perms| {
        perms
            .0
            .entry(workspace.as_str().to_owned())
            .or_default()
            .deny_paths = patterns.to_vec();
    })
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

    #[test]
    fn write_approval_is_per_workspace_and_defaults_to_no() {
        let dir = tempfile::tempdir().expect("tmp");
        let path = dir.path().join("p.json");
        let ws: WorkspaceId = "ws-1".parse().expect("id");
        let other: WorkspaceId = "ws-2".parse().expect("id");
        assert!(!load(&path).expect("load").write_approved(&ws));
        let p = set_write_approved(&path, &ws, true).expect("approve");
        assert!(p.write_approved(&ws) && !p.write_approved(&other));
        assert!(load(&path).expect("reload").write_approved(&ws));
        // Tool toggles keep the approval.
        let p = set_enabled(&path, &ws, "read_note", false).expect("toggle");
        assert!(p.write_approved(&ws));
        let p = set_write_approved(&path, &ws, false).expect("revoke");
        assert!(!p.write_approved(&ws));
        let p = set_enabled(&path, &ws, "read_note", true).expect("toggle");
        assert_eq!(p, Permissions::default());
    }

    #[test]
    fn app_deny_paths_only_add_to_workspace_rules() {
        let dir = tempfile::tempdir().expect("tmp");
        let path = dir.path().join("p.json");
        let ws: WorkspaceId = "ws-1".parse().expect("id");
        assert!(set_deny_paths(&path, &ws, &["a[".to_owned()]).is_err());
        let p = set_deny_paths(&path, &ws, &["finance/**".to_owned()]).expect("set");
        assert_eq!(p.deny_paths(&ws), ["finance/**"]);
        let rules = p
            .deny_rules(&ws, &["private/**".to_owned()])
            .expect("rules");
        assert!(rules.denies("private/a.md") && rules.denies("finance/b.md"));
        assert!(!rules.denies("notes/c.md"));
        // A workspace that lists nothing cannot lift the app-level denial.
        let rules = p.deny_rules(&ws, &[]).expect("rules");
        assert!(rules.denies("finance/b.md"));
        assert!(p.deny_paths(&"ws-2".parse().expect("id")).is_empty());
    }

    #[test]
    fn concurrent_updates_are_not_lost() {
        let dir = tempfile::tempdir().expect("tmp");
        let path = dir.path().join("p.json");
        std::thread::scope(|scope| {
            for i in 0..4 {
                let path = &path;
                scope.spawn(move || {
                    let ws: WorkspaceId = format!("ws-{i}").parse().expect("id");
                    set_write_approved(path, &ws, true).expect("approve");
                });
            }
        });
        let p = load(&path).expect("load");
        for i in 0..4 {
            let ws: WorkspaceId = format!("ws-{i}").parse().expect("id");
            assert!(p.write_approved(&ws), "ws-{i}");
        }
    }
}
