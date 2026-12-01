//! Newline-delimited JSON-RPC 2.0 session over any reader/writer (stdio in the binary).
//! Only protocol messages are written to the output; diagnostics go to stderr.

use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use core_domain::{AgentRules, WORKSPACE_CONFIG_PATH, WorkspaceConfig, WorkspaceId};
use core_lab::Lab;
use core_storage::Index;
use core_storage::literature::Literature;
use serde_json::{Map, Value, json};

use crate::deny::DenyRules;
use crate::tools::{self, Ctx, ToolError};
use crate::{McpError, PROTOCOL_VERSIONS, Permissions, SERVER_NAME, ToolSpec, permissions};

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
const INTERNAL_ERROR: i64 = -32603;
/// Larger messages are rejected (tool arguments are small).
const MAX_MESSAGE_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug)]
struct RpcError {
    code: i64,
    message: String,
}

impl RpcError {
    fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

/// Tool policy, re-read for every request.
struct Policy {
    rules: AgentRules,
    deny: DenyRules,
    permissions: Permissions,
}

/// An MCP server bound to one workspace.
#[derive(Debug)]
pub struct Server {
    root: PathBuf,
    workspace: WorkspaceId,
    permissions_path: PathBuf,
    index: Arc<Index>,
    lab: Lab,
    literature: Arc<Literature>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.literature.close();
    }
}

fn response(id: Value, result: Result<Value, RpcError>) -> String {
    let body = match result {
        Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
        Err(e) => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {"code": e.code, "message": e.message}
        }),
    };
    body.to_string()
}

impl Server {
    /// Open the workspace (read-mostly) and bring the index up to date with an
    /// incremental scan of notes, bibliographies, runs and hypotheses.
    pub fn open(workspace_root: &Path, permissions_path: &Path) -> Result<Self, McpError> {
        let ws = core_storage::open_workspace(workspace_root)?;
        let root = std::fs::canonicalize(workspace_root)?;
        let index = Arc::new(Index::open(&root)?);
        index.full_scan(&mut |_, _| {})?;
        let lab = Lab::new(&root, Arc::clone(&index))?;
        let outcome = lab.scan(&[], &mut |_, _| {})?;
        for e in &outcome.errors {
            eprintln!("researchos-mcp: lab scan: {e}");
        }
        // No `finish_initial_scan`: the server never runs the PDF/SOTA reconciliation
        // passes, it only reads files and the shared index.
        let literature = Literature::start(Arc::clone(&index), |_| {})?;
        Ok(Self {
            root,
            workspace: ws.id,
            permissions_path: permissions_path.to_owned(),
            index,
            lab,
            literature,
        })
    }

    pub fn workspace_id(&self) -> &WorkspaceId {
        &self.workspace
    }

    fn policy(&self) -> Result<Policy, RpcError> {
        let internal = |e: McpError| RpcError::new(INTERNAL_ERROR, e.to_string());
        let text = std::fs::read_to_string(self.root.join(WORKSPACE_CONFIG_PATH))
            .map_err(|e| internal(e.into()))?;
        let config: WorkspaceConfig =
            toml::from_str(&text).map_err(|e| internal(McpError::Config(e.to_string())))?;
        let permissions = permissions::load(&self.permissions_path).map_err(internal)?;
        let deny = permissions
            .deny_rules(&self.workspace, &config.agent_rules.deny_paths)
            .map_err(internal)?;
        Ok(Policy {
            rules: config.agent_rules,
            deny,
            permissions,
        })
    }

    fn offered(&self, policy: &Policy, t: &ToolSpec) -> bool {
        policy.permissions.is_enabled(&self.workspace, t.name)
            && (!t.write
                || (policy.rules.allow_write_tools
                    && policy.permissions.write_approved(&self.workspace)))
    }

    /// Handle one message; `None` for notifications and client responses.
    pub fn handle_line(&self, line: &str) -> Option<String> {
        let value: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(e) => {
                return Some(response(
                    Value::Null,
                    Err(RpcError::new(PARSE_ERROR, format!("Parse error: {e}"))),
                ));
            }
        };
        let Value::Object(msg) = value else {
            return Some(response(
                Value::Null,
                Err(RpcError::new(INVALID_REQUEST, "Invalid Request")),
            ));
        };
        let id = msg.get("id").cloned();
        let Some(method) = msg.get("method").and_then(Value::as_str) else {
            // A response to a server request (we send none) is ignored.
            if msg.contains_key("result") || msg.contains_key("error") {
                return None;
            }
            return Some(response(
                id.unwrap_or(Value::Null),
                Err(RpcError::new(
                    INVALID_REQUEST,
                    "Invalid Request: missing method",
                )),
            ));
        };
        let valid_id = id.as_ref().is_none_or(|i| i.is_string() || i.is_number());
        if msg.get("jsonrpc").and_then(Value::as_str) != Some("2.0") || !valid_id {
            return Some(response(
                if valid_id {
                    id.unwrap_or(Value::Null)
                } else {
                    Value::Null
                },
                Err(RpcError::new(INVALID_REQUEST, "Invalid Request")),
            ));
        }
        let params = match msg.get("params") {
            None | Some(Value::Null) => Map::new(),
            Some(Value::Object(p)) => p.clone(),
            Some(_) => {
                return id.map(|id| {
                    response(
                        id,
                        Err(RpcError::new(INVALID_PARAMS, "params must be an object")),
                    )
                });
            }
        };
        let result = self.dispatch(method, &params);
        id.map(|id| response(id, result))
    }

    fn dispatch(&self, method: &str, params: &Map<String, Value>) -> Result<Value, RpcError> {
        match method {
            "initialize" => {
                let requested = params.get("protocolVersion").and_then(Value::as_str);
                let version = requested
                    .filter(|v| PROTOCOL_VERSIONS.contains(v))
                    .unwrap_or(PROTOCOL_VERSIONS[0]);
                Ok(json!({
                    "protocolVersion": version,
                    "capabilities": {"tools": {"listChanged": false}},
                    "serverInfo": {"name": SERVER_NAME, "version": env!("CARGO_PKG_VERSION")},
                    "instructions": "ResearchOS workspace tools: notes, papers, SOTA tables, \
                        experiment runs and hypotheses. Note ids are workspace paths without .md."
                }))
            }
            "ping" => Ok(json!({})),
            "notifications/initialized" | "notifications/cancelled" => Ok(Value::Null),
            "tools/list" => {
                let policy = self.policy()?;
                let tools: Vec<Value> = tools::CATALOG
                    .iter()
                    .filter(|t| self.offered(&policy, t))
                    .map(|t| {
                        json!({
                            "name": t.name,
                            "description": t.description,
                            "inputSchema": tools::input_schema(t.name),
                            "annotations": {
                                "readOnlyHint": !t.write,
                                "destructiveHint": false,
                                "openWorldHint": false
                            }
                        })
                    })
                    .collect();
                Ok(json!({ "tools": tools }))
            }
            "tools/call" => self.call_tool(params),
            other => Err(RpcError::new(
                METHOD_NOT_FOUND,
                format!("Method not found: {other}"),
            )),
        }
    }

    fn call_tool(&self, params: &Map<String, Value>) -> Result<Value, RpcError> {
        let name = params
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| RpcError::new(INVALID_PARAMS, "tools/call needs a tool name"))?;
        let args = match params.get("arguments") {
            None | Some(Value::Null) => Value::Object(Map::new()),
            Some(a @ Value::Object(_)) => a.clone(),
            Some(_) => {
                return Err(RpcError::new(INVALID_PARAMS, "arguments must be an object"));
            }
        };
        let policy = self.policy()?;
        // Disabled and not-allowed tools are indistinguishable from unknown ones.
        let Some(spec) = tools::CATALOG
            .iter()
            .find(|t| t.name == name)
            .filter(|t| self.offered(&policy, t))
        else {
            return Err(RpcError::new(
                INVALID_PARAMS,
                format!("Unknown tool: {name}"),
            ));
        };
        let ctx = Ctx {
            root: &self.root,
            workspace: &self.workspace,
            index: &self.index,
            lab: &self.lab,
            lit: &self.literature,
            deny: &policy.deny,
        };
        let (text, is_error) = match tools::call(&ctx, spec.name, args) {
            Ok(text) => (text, false),
            Err(ToolError::Failed(msg)) => (msg, true),
            Err(ToolError::InvalidParams(msg)) => {
                return Err(RpcError::new(
                    INVALID_PARAMS,
                    format!("Invalid arguments for {name}: {msg}"),
                ));
            }
        };
        Ok(json!({
            "content": [{"type": "text", "text": text}],
            "isError": is_error
        }))
    }

    /// Serve until the input closes. Each line is one JSON-RPC message.
    pub fn serve(&self, mut input: impl BufRead, mut output: impl Write) -> std::io::Result<()> {
        let mut buf = Vec::new();
        loop {
            buf.clear();
            let n = (&mut input)
                .take(MAX_MESSAGE_BYTES as u64 + 1)
                .read_until(b'\n', &mut buf)?;
            if n == 0 {
                return Ok(());
            }
            let reply = if buf.len() > MAX_MESSAGE_BYTES && !buf.ends_with(b"\n") {
                // Skip the rest of the oversized line.
                let mut rest = Vec::new();
                input.read_until(b'\n', &mut rest)?;
                Some(response(
                    Value::Null,
                    Err(RpcError::new(INVALID_REQUEST, "message too large")),
                ))
            } else {
                match std::str::from_utf8(&buf) {
                    Ok(line) if line.trim().is_empty() => None,
                    Ok(line) => self.handle_line(line.trim_end_matches(['\r', '\n'])),
                    Err(_) => Some(response(
                        Value::Null,
                        Err(RpcError::new(PARSE_ERROR, "Parse error: invalid UTF-8")),
                    )),
                }
            };
            if let Some(reply) = reply {
                output.write_all(reply.as_bytes())?;
                output.write_all(b"\n")?;
                output.flush()?;
            }
        }
    }
}
