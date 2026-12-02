//! ResearchOS MCP server: exposes a workspace's notes, literature and lab data to external
//! agents (Claude Code, Codex, ...) over stdio JSON-RPC 2.0 (newline-delimited).
//!
//! * [`server`]: the JSON-RPC session (`initialize`, `ping`, `tools/list`, `tools/call`).
//! * [`permissions`]: per-workspace tool toggles stored in the app data dir.
//! * Tool policy: read tools are on unless disabled; write tools additionally need
//!   `agentRules.allowWriteTools = true` AND the per-workspace approval stored in the app
//!   data permissions file (a cloned workspace cannot grant itself write access).
//!   `agentRules.denyPaths` globs (plus the app-data deny list) are enforced for
//!   every tool that returns file-derived content. Policy is re-read on every request,
//!   so toggles take effect without restarting the server.
//!
//! The protocol is hand-rolled (it is a few hundred lines) instead of using `rmcp`, which
//! would pull an async runtime and macro stack into a synchronous, single-client server.

pub mod deny;
pub mod permissions;
pub mod server;
mod tools;

pub use deny::DenyRules;
pub use permissions::Permissions;
pub use server::Server;

use std::path::Path;

use core_domain::{IpcError, IpcErrorCode, McpToolInfo, WorkspaceId};

/// Server name reported in `initialize`.
pub const SERVER_NAME: &str = "all-in-one";
/// Protocol versions this server speaks, newest first.
pub const PROTOCOL_VERSIONS: [&str; 3] = ["2025-11-25", "2025-06-18", "2025-03-26"];
/// Every tool result is capped to this many bytes (a truncation marker is appended).
pub const OUTPUT_CAP: usize = 200 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum McpError {
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid permissions file: {0}")]
    Permissions(String),
    #[error("invalid workspace config: {0}")]
    Config(String),
    #[error("unknown MCP tool {0:?}")]
    UnknownTool(String),
    #[error(transparent)]
    Storage(#[from] core_storage::StorageError),
    #[error(transparent)]
    Lab(#[from] core_lab::LabError),
}

impl From<McpError> for IpcError {
    fn from(e: McpError) -> Self {
        match e {
            McpError::Storage(e) => e.into(),
            McpError::Lab(e) => e.into(),
            McpError::Io(_) => IpcError::new(IpcErrorCode::Io, e.to_string()),
            McpError::Permissions(_) | McpError::Config(_) => {
                IpcError::new(IpcErrorCode::Parse, e.to_string())
            }
            McpError::UnknownTool(_) => IpcError::new(IpcErrorCode::NotFound, e.to_string()),
        }
    }
}

/// Static description of one tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    /// Write tools also require `agentRules.allowWriteTools`.
    pub write: bool,
}

/// All tools the server implements, in `tools/list` order.
pub fn tool_catalog() -> Vec<ToolSpec> {
    tools::CATALOG.to_vec()
}

/// Tool rows for `McpStatus`: `enabled` is the user's toggle; `effective` also accounts
/// for `agentRules.allowWriteTools` AND the app-data write approval on write tools.
pub fn tool_infos(
    permissions: &Permissions,
    workspace: &WorkspaceId,
    allow_write_tools: bool,
) -> Vec<McpToolInfo> {
    tools::CATALOG
        .iter()
        .map(|t| {
            let enabled = permissions.is_enabled(workspace, t.name);
            McpToolInfo {
                name: t.name.into(),
                description: t.description.into(),
                write: t.write,
                enabled,
                effective: enabled
                    && (!t.write || (allow_write_tools && permissions.write_approved(workspace))),
            }
        })
        .collect()
}

/// Command line that starts the stdio server for a workspace. When this process keeps
/// caches outside the workspaces (the desktop app), the server is pointed at the same place.
pub fn server_command(exe: &Path, workspace_root: &Path, permissions: &Path) -> Vec<String> {
    let mut argv = vec![
        exe.to_string_lossy().into_owned(),
        "--workspace".into(),
        workspace_root.to_string_lossy().into_owned(),
        "--permissions".into(),
        permissions.to_string_lossy().into_owned(),
    ];
    if let Some(base) = core_storage::cache::cache_base() {
        argv.push("--cache-base".into());
        argv.push(base.to_string_lossy().into_owned());
    }
    if let Some(shared) = core_storage::planner::shared_root() {
        argv.push("--shared-planner".into());
        argv.push(shared.to_string_lossy().into_owned());
    }
    argv
}

/// Ready-to-paste MCP client config: `{"mcpServers":{"all-in-one":{"command":..,"args":[..]}}}`.
pub fn client_config_json(exe: &Path, workspace_root: &Path, permissions: &Path) -> String {
    let mut argv = server_command(exe, workspace_root, permissions);
    let command = argv.remove(0);
    let config = serde_json::json!({
        "mcpServers": {
            SERVER_NAME: { "command": command, "args": argv }
        }
    });
    // A `Value` built from strings always serialises.
    serde_json::to_string_pretty(&config).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_and_infos() {
        let names: Vec<_> = tool_catalog().iter().map(|t| t.name).collect();
        assert_eq!(
            names,
            [
                "search_notes",
                "read_note",
                "backlinks",
                "list_papers",
                "read_paper",
                "query_sota",
                "list_runs",
                "run_metrics",
                "diff_runs",
                "list_hypotheses",
                "get_highlight",
                "list_tasks",
                "append_hypothesis",
                "append_to_note",
                "add_task"
            ]
        );
        let writes: Vec<_> = tool_catalog()
            .into_iter()
            .filter(|t| t.write)
            .map(|t| t.name)
            .collect();
        assert_eq!(writes, ["append_hypothesis", "append_to_note", "add_task"]);
        let ws: WorkspaceId = "ws-1".parse().expect("id");
        let mut p = Permissions::default();
        p.set(&ws, "read_note", false);
        let infos = tool_infos(&p, &ws, false);
        assert_eq!(infos.len(), 15);
        let read_note = infos.iter().find(|i| i.name == "read_note").expect("t");
        assert!(!read_note.enabled && !read_note.effective);
        let search = infos.iter().find(|i| i.name == "search_notes").expect("t");
        assert!(search.enabled && search.effective);
        let write_tool = infos
            .iter()
            .find(|i| i.name == "append_to_note")
            .expect("t");
        assert!(write_tool.enabled && !write_tool.effective);
        // allowWriteTools alone (workspace-controlled) is not enough: app-data approval too.
        let unapproved = tool_infos(&p, &ws, true);
        assert!(
            !unapproved
                .iter()
                .find(|i| i.name == "append_to_note")
                .expect("t")
                .effective
        );
        let dir = tempfile::tempdir().expect("tmp");
        let path = dir.path().join("p.json");
        let p = permissions::set_write_approved(&path, &ws, true).expect("approve");
        assert!(
            !tool_infos(&p, &ws, false)
                .iter()
                .find(|i| i.name == "append_to_note")
                .expect("t")
                .effective
        );
        let infos_write = tool_infos(&p, &ws, true);
        assert!(
            infos_write
                .iter()
                .find(|i| i.name == "append_to_note")
                .expect("t")
                .effective
        );
    }

    #[test]
    fn client_config_shape() {
        let json = client_config_json(
            Path::new("/app/all-in-one-mcp"),
            Path::new("/ws/thesis"),
            Path::new("/data/mcp-permissions.json"),
        );
        let v: serde_json::Value = serde_json::from_str(&json).expect("json");
        assert_eq!(
            v["mcpServers"]["all-in-one"]["command"],
            "/app/all-in-one-mcp"
        );
        assert_eq!(
            v["mcpServers"]["all-in-one"]["args"],
            serde_json::json!([
                "--workspace",
                "/ws/thesis",
                "--permissions",
                "/data/mcp-permissions.json"
            ])
        );
        assert_eq!(
            server_command(Path::new("x"), Path::new("w"), Path::new("p")),
            ["x", "--workspace", "w", "--permissions", "p"]
        );
    }

    #[test]
    fn errors_map_to_ipc() {
        let e: IpcError = McpError::UnknownTool("x".into()).into();
        assert_eq!(e.code, IpcErrorCode::NotFound);
        let e: IpcError = McpError::Permissions("bad".into()).into();
        assert_eq!(e.code, IpcErrorCode::Parse);
    }
}
