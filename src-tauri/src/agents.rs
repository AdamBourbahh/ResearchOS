//! Phase 5 commands: Agent Hub (providers, keystore, sessions, streaming turns,
//! context estimation, cost ledger), PTY/structured CLI bridges and MCP server settings.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use core_agents::cli::{
    CliProcesses, SpawnRequest, TrustStore, find_template, list_templates, resolve_program,
};
use core_agents::{
    AgentError, AgentHub, ContextError, ContextSource, HubError, Secret, SecretStore,
};
use core_domain::{
    AgentEvent, AgentRules, AgentSession, AgentSessionCreate, AgentSessionSummary, AgentTranscript,
    CellValue, ChatMessage, ChatRole, CiteKey, CliEvent, CliSpawn, CliTemplate, ContextChip,
    ContextEstimate, HypothesisId, IpcError, IpcErrorCode, LedgerSummary, McpStatus, NoteId,
    ParamValue, ProviderStatus, RunId, SessionId, StopReason, TokenUsage, UnixMillis,
    WORKSPACE_CONFIG_PATH, WorkspaceConfig, WorkspaceId,
};
use core_mcp::{DenyRules, McpError};
use core_storage::literature::Literature;
use core_storage::{Index, StorageError};
use parking_lot::Mutex;
use tauri::ipc::Channel;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::commands::{AppStateRef, Cmd, blocking};
use crate::state::AppState;

const CLI_TRUST_FILE: &str = "cli-trust.json";
const MCP_PERMISSIONS_FILE: &str = "mcp-permissions.json";
const MCP_CONFIGS_DIR: &str = "mcp-configs";
const MAX_KEY_BYTES: usize = 4096;
const MAX_CLI_WRITE_BYTES: usize = 256 * 1024;
const PAPER_PDF_CAP_BYTES: usize = 128 * 1024;
const SOTA_CONTEXT_ROW_CAP: usize = 2_000;

/// Reads `.researchos/workspace.toml` from `root`.
pub(crate) fn read_workspace_config(root: &Path) -> Result<WorkspaceConfig, IpcError> {
    let text = std::fs::read_to_string(root.join(WORKSPACE_CONFIG_PATH))
        .map_err(|e| IpcError::new(IpcErrorCode::Io, format!("{WORKSPACE_CONFIG_PATH}: {e}")))?;
    toml::from_str(&text)
        .map_err(|e| IpcError::new(IpcErrorCode::Parse, format!("{WORKSPACE_CONFIG_PATH}: {e}")))
}

fn current_rules(root: &Path, fallback: &AgentRules) -> Result<AgentRules, ContextError> {
    match std::fs::read_to_string(root.join(WORKSPACE_CONFIG_PATH)) {
        Ok(text) => toml::from_str::<WorkspaceConfig>(&text)
            .map(|c| c.agent_rules)
            .map_err(|e| ContextError::Source(format!("{WORKSPACE_CONFIG_PATH}: {e}"))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(fallback.clone()),
        Err(e) => Err(ContextError::Source(format!(
            "{WORKSPACE_CONFIG_PATH}: {e}"
        ))),
    }
}

/// Deny rules in force for a workspace: the live `agentRules.denyPaths` from `workspace.toml`
/// plus the app-data deny list (which can only add denials). Fail-closed on any error.
pub(crate) fn effective_deny(
    root: &Path,
    fallback: &AgentRules,
    workspace: &WorkspaceId,
    permissions_path: &Path,
) -> Result<DenyRules, ContextError> {
    let rules = current_rules(root, fallback)?;
    core_mcp::permissions::load(permissions_path)
        .and_then(|perms| perms.deny_rules(workspace, &rules.deny_paths))
        .map_err(|e: McpError| ContextError::Source(e.to_string()))
}

/// Resolves workspace entities into plain/Markdown text for `<context>` blocks while
/// enforcing `agentRules.denyPaths` (fail-closed).
pub struct WorkspaceContextSource {
    root: PathBuf,
    index: Arc<Index>,
    literature: Arc<Literature>,
    fallback_rules: AgentRules,
    workspace: WorkspaceId,
    permissions_path: PathBuf,
}

impl WorkspaceContextSource {
    /// `permissions_path` is the app-data permissions file: its per-workspace deny list is
    /// unioned with the workspace's own `agentRules.denyPaths`.
    pub fn new(
        root: &Path,
        index: Arc<Index>,
        literature: Arc<Literature>,
        fallback_rules: AgentRules,
        workspace: WorkspaceId,
        permissions_path: PathBuf,
    ) -> Self {
        Self {
            root: root.to_path_buf(),
            index,
            literature,
            fallback_rules,
            workspace,
            permissions_path,
        }
    }

    fn deny(&self) -> Result<DenyRules, ContextError> {
        effective_deny(
            &self.root,
            &self.fallback_rules,
            &self.workspace,
            &self.permissions_path,
        )
    }

    fn check(deny: &DenyRules, rel: &str) -> Result<(), ContextError> {
        if deny.denies(rel) {
            return Err(ContextError::Source(format!(
                "access denied: {rel} matches agentRules.denyPaths"
            )));
        }
        Ok(())
    }

    /// Like [`Self::check`], but also resolves `rel` on disk (symlinks, `..`) and applies the
    /// rules to the real location, which must stay inside the workspace.
    fn check_file(&self, deny: &DenyRules, rel: &str) -> Result<(), ContextError> {
        Self::check(deny, rel)?;
        self.resolve_inside(rel)
            .and_then(|resolved| match resolved {
                Some((_, real_rel)) => Self::check(deny, &real_rel),
                None => Ok(()),
            })
    }

    /// Canonical `(absolute, workspace-relative)` path of an existing file; `None` when it does
    /// not exist; an error when it resolves outside the workspace.
    fn resolve_inside(&self, rel: &str) -> Result<Option<(PathBuf, String)>, ContextError> {
        let fail = |e: std::io::Error| ContextError::Source(format!("{rel}: {e}"));
        let root = self.root.canonicalize().map_err(fail)?;
        let real = match self.root.join(rel).canonicalize() {
            Ok(p) => p,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(fail(e)),
        };
        let Ok(inside) = real.strip_prefix(&root) else {
            return Err(ContextError::Source(format!(
                "access denied: {rel} resolves outside the workspace"
            )));
        };
        let real_rel = inside.to_string_lossy().replace('\\', "/");
        Ok(Some((real, real_rel)))
    }
}

fn storage_err(e: StorageError) -> ContextError {
    ContextError::Source(e.to_string())
}

fn format_cell(v: Option<&CellValue>) -> String {
    let raw = match v {
        None | Some(CellValue::Empty) => String::new(),
        Some(CellValue::Text(t) | CellValue::Url(t)) => t.clone(),
        Some(CellValue::Number(n)) => n.to_string(),
        Some(CellValue::Bool(b)) => if *b { "yes" } else { "no" }.into(),
    };
    raw.replace('|', "\\|").replace(['\r', '\n'], " ")
}

fn format_param(v: &ParamValue) -> String {
    match v {
        ParamValue::Text(s) => s.clone(),
        ParamValue::Number(n) => n.to_string(),
        ParamValue::Bool(b) => b.to_string(),
    }
}

fn markdown_body_after_frontmatter(raw: &str) -> &str {
    let trimmed = raw.strip_prefix("\u{feff}").unwrap_or(raw);
    let Some(rest) = trimmed
        .strip_prefix("---\n")
        .or_else(|| trimmed.strip_prefix("---\r\n"))
    else {
        return trimmed.trim();
    };
    if let Some(pos) = rest.find("\n---") {
        let after = &rest[pos + 4..];
        if let Some(body) = after
            .strip_prefix('\n')
            .or_else(|| after.strip_prefix("\r\n"))
        {
            return body.trim();
        }
        if after.trim().is_empty() {
            return "";
        }
    }
    trimmed.trim()
}

impl ContextSource for WorkspaceContextSource {
    fn note(&self, id: &NoteId) -> Result<Option<String>, ContextError> {
        let deny = self.deny()?;
        Self::check(&deny, &format!("{id}.md"))?;
        let note = match self.index.read_note(id) {
            Ok(n) => n,
            Err(StorageError::NotFound(_)) => return Ok(None),
            Err(e) => return Err(storage_err(e)),
        };
        self.check_file(&deny, &note.path)?;
        Ok(Some(format!(
            "# {}\nid: {}\npath: {}\n\n{}",
            note.title, note.id, note.path, note.text
        )))
    }

    fn paper(&self, key: &CiteKey) -> Result<Option<String>, ContextError> {
        let deny = self.deny()?;
        let detail = match self.literature.paper_detail(key) {
            Ok(d) => d,
            Err(StorageError::NotFound(_)) => return Ok(None),
            Err(e) => return Err(storage_err(e)),
        };
        let ctx = match self.literature.paper_context(key) {
            Ok(v) => v,
            Err(StorageError::NotFound(_)) => return Ok(None),
            Err(e) => return Err(storage_err(e)),
        };
        let (p, bib_path, pages) = (ctx.paper, ctx.bib_path, ctx.pages);
        // The paper's real source files decide, using the same matcher as every other kind.
        self.check_file(&deny, &bib_path)?;
        if let Some(pdf_rel) = detail.paper.pdf_path.as_deref() {
            self.check_file(&deny, pdf_rel)?;
        }

        let mut out = format!("@{}\nTitle: {}\n", p.cite_key, p.title);
        let authors: Vec<String> = p
            .authors
            .iter()
            .map(|a| match &a.given {
                Some(g) => format!("{g} {}", a.family),
                None => a.family.clone(),
            })
            .collect();
        if !authors.is_empty() {
            let _ = writeln!(out, "Authors: {}", authors.join("; "));
        }
        for (label, value) in [
            ("Year", p.year.map(|y| y.to_string())),
            ("Venue", p.venue.clone()),
            ("DOI", p.doi.clone()),
            ("arXiv", p.arxiv_id.clone()),
        ] {
            if let Some(v) = value.filter(|v| !v.is_empty()) {
                let _ = writeln!(out, "{label}: {v}");
            }
        }
        if !p.tags.is_empty() {
            let _ = writeln!(out, "Tags: {}", p.tags.join(", "));
        }
        if let Some(abs) = p.abstract_text.as_deref().filter(|a| !a.is_empty()) {
            let _ = write!(out, "\nAbstract:\n{abs}\n");
        }
        if !pages.is_empty() {
            out.push_str("\nExtracted PDF text:\n");
            let mut pdf_text = String::new();
            for (page_no, body) in &pages {
                if body.trim().is_empty() {
                    continue;
                }
                let _ = write!(pdf_text, "\n--- page {page_no} ---\n{body}\n");
                if pdf_text.len() > PAPER_PDF_CAP_BYTES {
                    let mut cut = PAPER_PDF_CAP_BYTES;
                    while !pdf_text.is_char_boundary(cut) {
                        cut -= 1;
                    }
                    pdf_text.truncate(cut);
                    pdf_text.push_str("\n[... PDF text truncated ...]\n");
                    break;
                }
            }
            out.push_str(&pdf_text);
        }
        Ok(Some(out))
    }

    fn highlight(
        &self,
        key: &CiteKey,
        page: u32,
        highlight: &str,
    ) -> Result<Option<String>, ContextError> {
        let deny = self.deny()?;
        Self::check(&deny, &format!("library/highlights/{key}.json"))?;
        let detail = match self.literature.paper_detail(key) {
            Ok(d) => d,
            Err(StorageError::NotFound(_)) => return Ok(None),
            Err(e) => return Err(storage_err(e)),
        };
        if let Ok(ctx) = self.literature.paper_context(key) {
            self.check_file(&deny, &ctx.bib_path)?;
        }
        if let Some(pdf_rel) = detail.paper.pdf_path.as_deref() {
            self.check_file(&deny, pdf_rel)?;
        }
        let hl_page = match self.literature.highlights(key) {
            Ok(p) => p,
            Err(StorageError::NotFound(_)) => return Ok(None),
            Err(e) => return Err(storage_err(e)),
        };
        let found = hl_page
            .items
            .iter()
            .map(|i| &i.highlight)
            .find(|h| h.id == highlight && h.page == page)
            .or_else(|| {
                hl_page
                    .items
                    .iter()
                    .map(|i| &i.highlight)
                    .find(|h| h.id == highlight)
            });
        let Some(h) = found else {
            return Ok(None);
        };
        let mut out = format!("@{key} page {} highlight {}\n> {}\n", h.page, h.id, h.text);
        if let Some(note) = h.note.as_deref().filter(|n| !n.is_empty()) {
            let _ = writeln!(out, "Note: {note}");
        }
        if !h.links.is_empty() {
            let links: Vec<_> = h
                .links
                .iter()
                .map(|l| format!("[[{}]]", l.to_link_target()))
                .collect();
            let _ = writeln!(out, "Links: {}", links.join(", "));
        }
        Ok(Some(out))
    }

    fn run_summary(&self, id: &RunId) -> Result<Option<String>, ContextError> {
        let deny = self.deny()?;
        let run = match self.index.run(id) {
            Ok(r) => r,
            Err(StorageError::NotFound(_)) => return Ok(None),
            Err(e) => return Err(storage_err(e)),
        };
        self.check_file(&deny, &run.source_path)?;

        let status = serde_json::to_value(run.status)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default();
        let mut out = format!(
            "Run: {} ({})\nStatus: {status}\nSource: {}\n",
            run.name, run.id, run.source_path
        );
        if let Some(h) = &run.hypothesis {
            let _ = writeln!(out, "Hypothesis: {h}");
        }
        if let Some(sha) = &run.git_sha {
            let _ = writeln!(out, "Git commit: {sha}");
        }
        if let Some(hw) = &run.hardware {
            let mut parts = Vec::new();
            if let Some(host) = &hw.host {
                parts.push(host.clone());
            }
            if !hw.gpus.is_empty() {
                parts.push(hw.gpus.join(", "));
            }
            if let Some(cpu) = &hw.cpu {
                parts.push(cpu.clone());
            }
            if let Some(ram_mb) = hw.ram_mb {
                parts.push(format!("{ram_mb} MB RAM"));
            }
            if !parts.is_empty() {
                let _ = writeln!(out, "Hardware: {}", parts.join(", "));
            }
        }
        if !run.hyperparams.is_empty() {
            out.push_str("\nHyperparameters:\n");
            let mut keys: Vec<_> = run.hyperparams.keys().collect();
            keys.sort();
            for k in keys {
                let _ = writeln!(out, "- {k}: {}", format_param(&run.hyperparams[k]));
            }
        }
        if !run.metrics.is_empty() {
            out.push_str("\nMetrics:\n");
            for m in &run.metrics {
                let fmt_opt = |v: Option<f64>| v.map_or_else(|| "—".into(), |x| format!("{x:.6}"));
                let _ = writeln!(
                    out,
                    "- {}: n={}, min={}, max={}, last={}",
                    m.name,
                    m.n_points,
                    fmt_opt(m.min),
                    fmt_opt(m.max),
                    fmt_opt(m.last)
                );
            }
        }
        Ok(Some(out))
    }

    fn sota_markdown(&self, matrix: &str) -> Result<Option<String>, ContextError> {
        let deny = self.deny()?;
        Self::check(&deny, &format!("sota/{matrix}.json"))?;
        let first = match self.literature.sota_page(matrix, 0, 100, None, None, None) {
            Ok(p) => p,
            Err(StorageError::NotFound(_)) => return Ok(None),
            Err(e) => return Err(storage_err(e)),
        };
        let mut rows = first.rows.clone();
        while (rows.len() as u32) < first.total && rows.len() < SOTA_CONTEXT_ROW_CAP {
            let page = self
                .literature
                .sota_page(matrix, rows.len() as u32, 100, None, None, None)
                .map_err(storage_err)?;
            if page.rows.is_empty() {
                break;
            }
            rows.extend(page.rows);
        }
        let mut out = format!("## {}\n", first.name);
        if let Some(d) = first.description.as_deref().filter(|d| !d.is_empty()) {
            let _ = writeln!(out, "{d}");
        }
        out.push_str("\n| Paper |");
        for c in &first.columns {
            match c.unit.as_deref().filter(|u| !u.is_empty()) {
                Some(u) => {
                    let _ = write!(out, " {} ({u}) |", c.label.replace('|', "\\|"));
                }
                None => {
                    let _ = write!(out, " {} |", c.label.replace('|', "\\|"));
                }
            }
        }
        out.push_str("\n|---|");
        for _ in &first.columns {
            out.push_str("---|");
        }
        out.push('\n');
        for row in &rows {
            let _ = write!(out, "| @{} |", row.paper);
            for c in &first.columns {
                let v = format_cell(row.cells.get(&c.key));
                if !v.is_empty() && first.best.get(&c.key) == Some(&row.paper) {
                    let _ = write!(out, " **{v}** |");
                } else {
                    let _ = write!(out, " {v} |");
                }
            }
            out.push('\n');
        }
        let _ = write!(out, "\n{} rows", first.total);
        Ok(Some(out))
    }

    fn sota_cell(
        &self,
        matrix: &str,
        row: &CiteKey,
        column: &str,
    ) -> Result<Option<String>, ContextError> {
        let deny = self.deny()?;
        Self::check(&deny, &format!("sota/{matrix}.json"))?;
        let page = match self
            .literature
            .sota_page(matrix, 0, 100, None, None, Some(row))
        {
            Ok(p) => p,
            Err(StorageError::NotFound(_)) => return Ok(None),
            Err(e) => return Err(storage_err(e)),
        };
        let Some(col) = page.columns.iter().find(|c| c.key == column) else {
            return Ok(None);
        };
        let Some(r) = page.rows.iter().find(|r| &r.paper == row) else {
            return Ok(None);
        };
        let val = format_cell(r.cells.get(column));
        let unit = col
            .unit
            .as_deref()
            .filter(|u| !u.is_empty())
            .map_or(String::new(), |u| format!(" {u}"));
        let best = if !val.is_empty() && page.best.get(column) == Some(row) {
            " (best in column)"
        } else {
            ""
        };
        let display = if val.is_empty() { "—" } else { &val };
        Ok(Some(format!(
            "SOTA matrix: {} ({matrix})\nPaper: @{row}\nMetric: {}\nValue: {display}{unit}{best}",
            page.name, col.label
        )))
    }

    fn hypothesis(&self, id: &HypothesisId) -> Result<Option<String>, ContextError> {
        let deny = self.deny()?;
        let rel = format!("hypotheses/{id}.md");
        self.check_file(&deny, &rel)?;
        let h = match self.index.hypothesis(id) {
            Ok(h) => h,
            Err(StorageError::NotFound(_)) => return Ok(None),
            Err(e) => return Err(storage_err(e)),
        };
        let mut out = format!("{} [{}]: {}\n", h.id, h.status.as_str(), h.statement);
        if !h.theoretical_basis.is_empty() {
            let _ = writeln!(out, "Theoretical basis: {}", h.theoretical_basis);
        }
        if !h.success_criteria.is_empty() {
            let _ = writeln!(out, "Success criteria: {}", h.success_criteria.join("; "));
        }
        if !h.variables.is_empty() {
            let vars: Vec<String> = h
                .variables
                .iter()
                .map(
                    |v| match v.description.as_deref().filter(|d| !d.is_empty()) {
                        Some(desc) => format!("{} ({:?}: {desc})", v.name, v.role),
                        None => format!("{} ({:?})", v.name, v.role),
                    },
                )
                .collect();
            let _ = writeln!(out, "Variables: {}", vars.join(", "));
        }
        if !h.runs.is_empty() {
            let runs: Vec<_> = h.runs.iter().map(RunId::as_str).collect();
            let _ = writeln!(out, "Runs: {}", runs.join(", "));
        }
        if !h.papers.is_empty() {
            let papers: Vec<_> = h.papers.iter().map(|p| format!("@{p}")).collect();
            let _ = writeln!(out, "Papers: {}", papers.join(", "));
        }
        // Read the canonical, containment-checked path (not `root.join(rel)`, which could be
        // a symlink out of the workspace).
        if let Some((real, _)) = self.resolve_inside(&rel)?
            && let Ok(raw) = std::fs::read_to_string(real)
        {
            let body = markdown_body_after_frontmatter(&raw);
            if !body.is_empty() {
                let _ = write!(out, "\nNotes:\n{body}\n");
            }
        }
        Ok(Some(out))
    }
}

struct WorkspaceHandles {
    id: WorkspaceId,
    root: PathBuf,
    fallback: WorkspaceConfig,
    agents: Arc<AgentHub>,
    cli: Arc<CliProcesses>,
    cancels: Arc<Mutex<HashMap<SessionId, (u64, CancellationToken)>>>,
}

/// The deny rules for the open workspace (see [`effective_deny`]).
pub(crate) fn active_deny_rules(state: &AppState) -> Cmd<DenyRules> {
    let ws = workspace_handles(state)?;
    effective_deny(
        &ws.root,
        &ws.fallback.agent_rules,
        &ws.id,
        &mcp_permissions_path(&state.app_data_dir),
    )
    .map_err(|e| IpcError::new(IpcErrorCode::Internal, e.to_string()))
}

fn workspace_handles(state: &AppState) -> Cmd<WorkspaceHandles> {
    let guard = state.active.read();
    let active = guard
        .as_ref()
        .ok_or_else(|| IpcError::new(IpcErrorCode::NotFound, "no workspace is open"))?;
    Ok(WorkspaceHandles {
        id: active.workspace.id.clone(),
        root: PathBuf::from(&active.workspace.root),
        fallback: active.workspace.config.clone(),
        agents: Arc::clone(&active.agents),
        cli: Arc::clone(&active.cli),
        cancels: Arc::clone(&active.cancels),
    })
}

fn fresh_config(root: &Path, fallback: &WorkspaceConfig) -> Cmd<WorkspaceConfig> {
    match std::fs::read_to_string(root.join(WORKSPACE_CONFIG_PATH)) {
        Ok(text) => toml::from_str(&text).map_err(|e| {
            IpcError::new(IpcErrorCode::Parse, format!("{WORKSPACE_CONFIG_PATH}: {e}"))
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(fallback.clone()),
        Err(e) => Err(IpcError::new(
            IpcErrorCode::Io,
            format!("{WORKSPACE_CONFIG_PATH}: {e}"),
        )),
    }
}

fn keystore_err(e: core_agents::keystore::KeystoreError) -> IpcError {
    HubError::from(e).into()
}

const MCP_BIN_NAME: &str = if cfg!(windows) {
    "researchos-mcp.exe"
} else {
    "researchos-mcp"
};

/// Where the `researchos-mcp` binary is, given the directory of the running exe: only a
/// sibling of the app exe is trusted. `probe_parent` (debug builds only) also looks one
/// directory up, because `cargo test` binaries live in `target/debug/deps/`. There is no PATH
/// lookup: anything on PATH or in a parent folder could be a planted binary that agents
/// would then launch. `None` when no such file exists.
fn find_mcp_exe_in(exe_dir: &Path, probe_parent: bool) -> Option<PathBuf> {
    let sibling = exe_dir.join(MCP_BIN_NAME);
    if sibling.is_file() {
        return Some(sibling);
    }
    if probe_parent {
        let up = exe_dir.parent()?.join(MCP_BIN_NAME);
        if up.is_file() {
            return Some(up);
        }
    }
    None
}

/// The existing `researchos-mcp` binary: `RESEARCHOS_MCP_BIN` (test harness only), else the
/// sibling of the running exe.
fn find_mcp_exe() -> Option<PathBuf> {
    if let Some(custom) = crate::state::harness_env("RESEARCHOS_MCP_BIN").filter(|s| !s.is_empty())
    {
        let custom = PathBuf::from(custom);
        return custom.is_file().then_some(custom);
    }
    let exe = std::env::current_exe().ok()?;
    find_mcp_exe_in(exe.parent()?, cfg!(debug_assertions))
}

/// Path shown in the MCP settings: the found binary, or where it is expected.
fn resolve_mcp_exe() -> PathBuf {
    find_mcp_exe().unwrap_or_else(|| {
        std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|dir| dir.join(MCP_BIN_NAME)))
            .unwrap_or_else(|| PathBuf::from(MCP_BIN_NAME))
    })
}

pub(crate) fn mcp_permissions_path(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join(MCP_PERMISSIONS_FILE)
}

fn build_mcp_status(
    app_data_dir: &Path,
    workspace_id: &WorkspaceId,
    root: &Path,
    allow_write_tools: bool,
) -> Result<McpStatus, McpError> {
    let permissions_path = mcp_permissions_path(app_data_dir);
    let perms = core_mcp::permissions::load(&permissions_path)?;
    let exe = resolve_mcp_exe();
    let canonical = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    Ok(McpStatus {
        tools: core_mcp::tool_infos(&perms, workspace_id, allow_write_tools),
        command: core_mcp::server_command(&exe, &canonical, &permissions_path),
        config_json: core_mcp::client_config_json(&exe, &canonical, &permissions_path),
    })
}

/// Writes `<app_data_dir>/mcp-configs/<ws_id>.json` when `researchos-mcp` exists so
/// Claude Code CLI sessions receive `--mcp-config <path>`.
fn prepare_cli_mcp_config(
    app_data_dir: &Path,
    workspace_id: &WorkspaceId,
    root: &Path,
) -> Option<PathBuf> {
    let exe = find_mcp_exe()?;
    let permissions_path = mcp_permissions_path(app_data_dir);
    let dir = app_data_dir.join(MCP_CONFIGS_DIR);
    std::fs::create_dir_all(&dir).ok()?;
    let canonical = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let json = core_mcp::client_config_json(&exe, &canonical, &permissions_path);
    let path = dir.join(format!("{workspace_id}.json"));
    write_atomic(&path, json.as_bytes()).ok()?;
    Some(path)
}

/// Writes `bytes` to `path` via a temp file in the same folder and an atomic rename, so a
/// concurrent reader (the CLI starting) never sees a half-written config.
fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

struct CancelGuard {
    map: Arc<Mutex<HashMap<SessionId, (u64, CancellationToken)>>>,
    id: SessionId,
    seq: u64,
}

impl Drop for CancelGuard {
    fn drop(&mut self) {
        let mut guard = self.map.lock();
        if guard
            .get(&self.id)
            .is_some_and(|(existing_seq, _)| *existing_seq == self.seq)
        {
            guard.remove(&self.id);
        }
    }
}

fn now_unix_ms() -> UnixMillis {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or(0)
}

#[tauri::command]
pub async fn agent_providers(state: AppStateRef<'_>) -> Cmd<Vec<ProviderStatus>> {
    let agents = state.agents()?;
    blocking(move || Ok(agents.providers())).await
}

/// Validates the pasted key and moves it into a wiped-on-drop [`Secret`]; the plain `String`
/// received over IPC is zeroized as soon as this returns.
fn take_secret(key: String) -> Result<Secret, IpcError> {
    let key = zeroize::Zeroizing::new(key);
    let trimmed = key.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_KEY_BYTES {
        return Err(IpcError::new(
            IpcErrorCode::InvalidInput,
            "API key must be non-empty and at most 4 KiB",
        ));
    }
    Ok(Secret::new(trimmed))
}

#[tauri::command]
pub async fn agent_key_set(state: AppStateRef<'_>, provider_id: String, key: String) -> Cmd<()> {
    let secret = take_secret(key)?;
    if let Ok(agents) = state.agents() {
        agents.provider_for(&provider_id)?;
    }
    let keystore: Arc<dyn SecretStore> = Arc::clone(&state.keystore);
    blocking(move || keystore.set(&provider_id, &secret).map_err(keystore_err)).await
}

#[tauri::command]
pub async fn agent_key_delete(state: AppStateRef<'_>, provider_id: String) -> Cmd<()> {
    let keystore: Arc<dyn SecretStore> = Arc::clone(&state.keystore);
    blocking(move || keystore.delete(&provider_id).map_err(keystore_err)).await
}

#[tauri::command]
pub async fn agent_sessions(state: AppStateRef<'_>) -> Cmd<Vec<AgentSessionSummary>> {
    let agents = state.agents()?;
    blocking(move || Ok(agents.list_sessions()?)).await
}

#[tauri::command]
pub async fn agent_session_create(
    state: AppStateRef<'_>,
    create: AgentSessionCreate,
) -> Cmd<AgentSession> {
    let agents = state.agents()?;
    blocking(move || Ok(agents.create_session(create)?)).await
}

#[tauri::command]
pub async fn agent_session_get(state: AppStateRef<'_>, id: SessionId) -> Cmd<AgentTranscript> {
    let agents = state.agents()?;
    blocking(move || Ok(agents.load_session(&id)?)).await
}

#[tauri::command]
pub async fn agent_session_rename(
    state: AppStateRef<'_>,
    id: SessionId,
    title: String,
) -> Cmd<AgentSession> {
    let agents = state.agents()?;
    blocking(move || Ok(agents.rename_session(&id, &title)?)).await
}

#[tauri::command]
pub async fn agent_session_delete(state: AppStateRef<'_>, id: SessionId) -> Cmd<bool> {
    let agents = state.agents()?;
    blocking(move || Ok(agents.delete_session(&id)?)).await
}

#[tauri::command]
pub async fn agent_estimate(
    state: AppStateRef<'_>,
    id: SessionId,
    chips: Vec<ContextChip>,
    draft: String,
) -> Cmd<ContextEstimate> {
    let ws = workspace_handles(&state)?;
    blocking(move || {
        let cfg = fresh_config(&ws.root, &ws.fallback)?;
        ws.agents.set_rules(cfg.agent_rules);
        Ok(ws.agents.estimate(&id, &chips, &draft)?)
    })
    .await
}

#[tauri::command]
pub async fn agent_cancel(state: AppStateRef<'_>, id: SessionId) -> Cmd<()> {
    let ws = workspace_handles(&state)?;
    let token = ws.cancels.lock().get(&id).map(|(_, t)| t.clone());
    if let Some(token) = token {
        token.cancel();
    }
    Ok(())
}

#[tauri::command]
pub async fn agent_ledger(state: AppStateRef<'_>, since: Option<UnixMillis>) -> Cmd<LedgerSummary> {
    let agents = state.agents()?;
    blocking(move || Ok(agents.ledger_summary(since)?)).await
}

#[tauri::command]
pub async fn agent_send(
    state: AppStateRef<'_>,
    id: SessionId,
    text: String,
    chips: Vec<ContextChip>,
    on_event: Channel<AgentEvent>,
) -> Cmd<()> {
    if text.trim().is_empty() {
        return Err(IpcError::new(
            IpcErrorCode::InvalidInput,
            "message text cannot be empty",
        ));
    }
    let ws = workspace_handles(&state)?;
    let (root, fallback, agents_sync) =
        (ws.root.clone(), ws.fallback.clone(), Arc::clone(&ws.agents));
    blocking(move || {
        let cfg = fresh_config(&root, &fallback)?;
        agents_sync.set_rules(cfg.agent_rules);
        Ok(())
    })
    .await?;

    static CANCEL_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let seq = CANCEL_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let cancel = CancellationToken::new();
    {
        let mut map = ws.cancels.lock();
        if map.contains_key(&id) {
            return Err(HubError::Busy(id.to_string()).into());
        }
        map.insert(id.clone(), (seq, cancel.clone()));
    }
    let _guard = CancelGuard {
        map: Arc::clone(&ws.cancels),
        id: id.clone(),
        seq,
    };

    let (tx, mut rx) = mpsc::channel::<AgentEvent>(64);
    let forward = async {
        let mut last_usage = TokenUsage::default();
        let mut saw_error = false;
        while let Some(ev) = rx.recv().await {
            if let AgentEvent::Usage { usage } = &ev {
                last_usage = *usage;
            }
            match ev {
                AgentEvent::Error { ref code, .. } if code == "cancelled" => {
                    let _ = on_event.send(AgentEvent::Completed {
                        stop_reason: StopReason::Cancelled,
                        message: ChatMessage {
                            role: ChatRole::Assistant,
                            text: String::new(),
                            native: None,
                            at: now_unix_ms(),
                        },
                        usage: last_usage,
                        detail: None,
                    });
                }
                AgentEvent::Error { .. } => {
                    saw_error = true;
                    let _ = on_event.send(ev);
                }
                other => {
                    let _ = on_event.send(other);
                }
            }
        }
        saw_error
    };

    let (result, saw_error) = tokio::join!(ws.agents.send(&id, text, chips, tx, cancel), forward);
    match result {
        Ok(_) | Err(HubError::Agent(AgentError::Cancelled)) => Ok(()),
        Err(_) if saw_error => Ok(()),
        Err(e) => Err(e.into()),
    }
}

#[tauri::command]
pub async fn cli_templates(state: AppStateRef<'_>) -> Cmd<Vec<CliTemplate>> {
    let ws = workspace_handles(&state)?;
    let trust_path = state.app_data_dir.join(CLI_TRUST_FILE);
    blocking(move || {
        let cfg = fresh_config(&ws.root, &ws.fallback)?;
        let trust = TrustStore::load(&trust_path)?;
        Ok(list_templates(&ws.root, &ws.id, &cfg.env, &trust)?)
    })
    .await
}

#[tauri::command]
pub async fn cli_trust(state: AppStateRef<'_>, template_id: String) -> Cmd<CliTemplate> {
    let ws = workspace_handles(&state)?;
    let trust_path = state.app_data_dir.join(CLI_TRUST_FILE);
    blocking(move || {
        let cfg = fresh_config(&ws.root, &ws.fallback)?;
        let mut tpl = find_template(&ws.root, &template_id)?;
        let trust = TrustStore::load(&trust_path)?;
        trust.trust(&ws.id, &tpl, &cfg.env)?;
        tpl.trusted = true;
        tpl.available = tpl
            .terminal
            .first()
            .is_some_and(|p| resolve_program(p).is_some());
        Ok(tpl)
    })
    .await
}

#[tauri::command]
pub async fn cli_spawn(
    state: AppStateRef<'_>,
    spawn: CliSpawn,
    on_event: Channel<CliEvent>,
) -> Cmd<u64> {
    let ws = workspace_handles(&state)?;
    let app_data_dir = state.app_data_dir.clone();
    blocking(move || {
        let cfg = fresh_config(&ws.root, &ws.fallback)?;
        let trust = TrustStore::load(&app_data_dir.join(CLI_TRUST_FILE))?;
        let template = find_template(&ws.root, &spawn.template_id)?;
        let mcp_cfg = prepare_cli_mcp_config(&app_data_dir, &ws.id, &ws.root);
        let req = SpawnRequest {
            workspace: &ws.id,
            root: &ws.root,
            env: &cfg.env,
            template: &template,
            spawn: &spawn,
            mcp_config: mcp_cfg.as_deref(),
        };
        let pid = ws.cli.spawn(&trust, &req, move |ev| {
            let _ = on_event.send(ev);
        })?;
        Ok(pid)
    })
    .await
}

#[tauri::command]
pub async fn cli_write(state: AppStateRef<'_>, pid: u64, data: String) -> Cmd<()> {
    if data.len() > MAX_CLI_WRITE_BYTES {
        return Err(IpcError::new(
            IpcErrorCode::InvalidInput,
            "CLI input chunk exceeds 256 KiB",
        ));
    }
    let ws = workspace_handles(&state)?;
    blocking(move || Ok(ws.cli.write(pid, data.as_bytes())?)).await
}

#[tauri::command]
pub async fn cli_resize(state: AppStateRef<'_>, pid: u64, cols: u16, rows: u16) -> Cmd<()> {
    let ws = workspace_handles(&state)?;
    blocking(move || Ok(ws.cli.resize(pid, cols, rows)?)).await
}

#[tauri::command]
pub async fn cli_kill(state: AppStateRef<'_>, pid: u64) -> Cmd<()> {
    let ws = workspace_handles(&state)?;
    blocking(move || Ok(ws.cli.kill(pid)?)).await
}

#[tauri::command]
pub async fn mcp_status(state: AppStateRef<'_>) -> Cmd<McpStatus> {
    let ws = workspace_handles(&state)?;
    let app_data_dir = state.app_data_dir.clone();
    blocking(move || {
        let cfg = fresh_config(&ws.root, &ws.fallback)?;
        Ok(build_mcp_status(
            &app_data_dir,
            &ws.id,
            &ws.root,
            cfg.agent_rules.allow_write_tools,
        )?)
    })
    .await
}

#[tauri::command]
pub async fn mcp_set_tool(state: AppStateRef<'_>, name: String, enabled: bool) -> Cmd<McpStatus> {
    let ws = workspace_handles(&state)?;
    let app_data_dir = state.app_data_dir.clone();
    blocking(move || {
        let cfg = fresh_config(&ws.root, &ws.fallback)?;
        let permissions_path = mcp_permissions_path(&app_data_dir);
        core_mcp::permissions::set_enabled(&permissions_path, &ws.id, &name, enabled)?;
        Ok(build_mcp_status(
            &app_data_dir,
            &ws.id,
            &ws.root,
            cfg.agent_rules.allow_write_tools,
        )?)
    })
    .await
}

/// Grants or revokes the app-side approval that MCP write tools need in addition to the
/// workspace's own `agentRules.allowWriteTools` (a cloned workspace cannot self-approve).
#[tauri::command]
pub async fn mcp_write_approve(state: AppStateRef<'_>, approved: bool) -> Cmd<McpStatus> {
    let ws = workspace_handles(&state)?;
    let app_data_dir = state.app_data_dir.clone();
    blocking(move || {
        let cfg = fresh_config(&ws.root, &ws.fallback)?;
        let permissions_path = mcp_permissions_path(&app_data_dir);
        core_mcp::permissions::set_write_approved(&permissions_path, &ws.id, approved)?;
        Ok(build_mcp_status(
            &app_data_dir,
            &ws.id,
            &ws.root,
            cfg.agent_rules.allow_write_tools,
        )?)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use core_agents::ContextComposer;
    use core_domain::{EntityRef, WorkspaceKind};
    use core_storage::Registry;

    struct EnvFixture {
        _dir: tempfile::TempDir,
        root: PathBuf,
        state: Arc<AppState>,
    }

    fn write_file(root: &Path, rel: &str, text: &str) {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().expect("parent")).expect("mkdir");
        std::fs::write(p, text).expect("write");
    }

    fn setup_workspace(rules_toml: &str) -> EnvFixture {
        let dir = tempfile::tempdir().expect("tmp");
        let root = dir.path().join("ws");
        std::fs::create_dir_all(&root).expect("mkdir");
        core_storage::create_workspace(&root, "AgentsTest", WorkspaceKind::Research)
            .expect("create");
        write_file(
            &root,
            ".researchos/workspace.toml",
            &format!("name = \"AgentsTest\"\nkind = \"research\"\n\n[agentRules]\n{rules_toml}\n"),
        );
        write_file(
            &root,
            "notes/public.md",
            "# Public Note\n\nLoss dropped to 0.14 on @vaswani2017.\n",
        );
        write_file(
            &root,
            "private/secret.md",
            "# Top Secret\n\nConfidential roadmap.\n",
        );
        write_file(
            &root,
            "experiments/run1.csv",
            "step,loss,acc\n0,2.0,0.1\n10,0.14,0.92\n",
        );
        write_file(&root, "experiments/secret_run.csv", "step,loss\n0,9.9\n");
        write_file(
            &root,
            "hypotheses/H-01.md",
            "---\nstatement: Cosine schedule stabilizes ViT\nstatus: testing\ntheoreticalBasis: Smoother lr decay\nsuccessCriteria:\n  - top-1 > 85%\n---\n\nExtra hypothesis body notes.\n",
        );
        write_file(
            &root,
            "library/refs.bib",
            "@inproceedings{vaswani2017,\n  title = {Attention Is All You Need},\n  author = {Vaswani, Ashish and Shazeer, Noam},\n  year = {2017},\n  booktitle = {NeurIPS},\n  abstract = {Sequence transduction with self-attention.}\n}\n",
        );
        write_file(
            &root,
            "sota/vit.json",
            r#"{"name":"ViT Bench","columns":[{"key":"top1","label":"Top-1","type":"metric","unit":"%","higherIsBetter":true},{"key":"params","label":"Params","type":"text"}],"rows":[{"paper":"vaswani2017","cells":{"top1":{"type":"number","value":88.5},"params":{"type":"text","value":"86M"}}}]}"#,
        );
        write_file(
            &root,
            "library/highlights/vaswani2017.json",
            r#"[{"id":"h1","paper":"vaswani2017","page":2,"rects":[{"x":0.1,"y":0.2,"w":0.3,"h":0.05}],"text":"scaled dot-product attention","note":"core formula","links":[{"type":"note","id":"notes/public"}],"created":0}]"#,
        );

        let app_data = dir.path().join("app-data");
        std::fs::create_dir_all(&app_data).expect("app_data");
        let registry = Registry::load(&app_data.join("registry.json")).expect("registry");
        let state = Arc::new(AppState::with_data_dir(registry, app_data));
        let ws = core_storage::open_workspace(&root).expect("open");
        crate::commands::activate(&state, ws).expect("activate");

        // Ensure synchronous index + lab scan completion for deterministic assertions.
        let index = state.index().expect("index");
        index.full_scan(&mut |_, _| {}).expect("scan");
        state
            .lab()
            .expect("lab")
            .scan(&[], &mut |_, _| {})
            .expect("lab scan");
        state.literature().expect("lit").finish_initial_scan();

        EnvFixture {
            _dir: dir,
            root,
            state,
        }
    }

    fn make_source(f: &EnvFixture) -> WorkspaceContextSource {
        let ws = workspace_handles(&f.state).expect("handles");
        WorkspaceContextSource::new(
            &f.root,
            f.state.index().expect("index"),
            f.state.literature().expect("lit"),
            ws.fallback.agent_rules,
            ws.id,
            mcp_permissions_path(&f.state.app_data_dir),
        )
    }

    #[test]
    fn mcp_exe_is_only_a_sibling_in_release_and_never_from_path() {
        let dir = tempfile::tempdir().expect("tmp");
        let app = dir.path().join("app");
        let deps = app.join("deps");
        std::fs::create_dir_all(&deps).expect("mkdir");
        assert_eq!(find_mcp_exe_in(&deps, false), None);
        // A planted binary one folder up is accepted by debug builds only.
        write_file(&app, MCP_BIN_NAME, "planted");
        assert_eq!(find_mcp_exe_in(&deps, false), None);
        assert_eq!(find_mcp_exe_in(&deps, true), Some(app.join(MCP_BIN_NAME)));
        // The sibling always wins.
        write_file(&deps, MCP_BIN_NAME, "bundled");
        assert_eq!(find_mcp_exe_in(&deps, false), Some(deps.join(MCP_BIN_NAME)));
        assert_eq!(find_mcp_exe_in(&deps, true), Some(deps.join(MCP_BIN_NAME)));
    }

    #[test]
    fn key_input_is_validated_trimmed_and_moved_into_a_secret() {
        let secret = take_secret("  sk-ant-123 \n".into()).expect("secret");
        assert_eq!(secret.expose(), "sk-ant-123");
        assert!(take_secret("   ".into()).is_err());
        assert!(take_secret("k".repeat(MAX_KEY_BYTES + 1)).is_err());
    }

    #[test]
    fn config_writes_are_atomic_and_replace_existing_files() {
        let dir = tempfile::tempdir().expect("tmp");
        let path = dir.path().join("mcp-configs").join("ws.json");
        std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        write_atomic(&path, b"one").expect("first");
        write_atomic(&path, b"two").expect("second");
        assert_eq!(std::fs::read_to_string(&path).expect("read"), "two");
        let leftovers = std::fs::read_dir(path.parent().expect("parent"))
            .expect("dir")
            .count();
        assert_eq!(leftovers, 1, "no temp files left behind");
    }

    #[test]
    fn deny_checks_use_the_resolved_path_and_the_app_data_list() {
        let f = setup_workspace("denyPaths = [\"private/**\"]");
        let src = make_source(&f);
        let deny = src.deny().expect("deny");
        // `..` and other aliases resolve to the real location before matching.
        let err = src
            .check_file(&deny, "notes/../private/secret.md")
            .expect_err("alias into private must be denied");
        assert!(err.to_string().contains("access denied"), "{err}");
        std::fs::write(f.root.parent().expect("parent").join("outside.md"), "x").expect("write");
        let err = src
            .check_file(&deny, "../outside.md")
            .expect_err("outside workspace");
        assert!(err.to_string().contains("outside the workspace"), "{err}");
        assert!(src.check_file(&deny, "notes/public.md").is_ok());

        // The app-data list only adds denials.
        let ws = workspace_handles(&f.state).expect("handles");
        core_mcp::permissions::set_deny_paths(
            &mcp_permissions_path(&f.state.app_data_dir),
            &ws.id,
            &["hypotheses/**".to_owned()],
        )
        .expect("app deny");
        let err = src
            .hypothesis(&"H-01".parse().expect("hyp"))
            .expect_err("app-level denial");
        assert!(err.to_string().contains("access denied"), "{err}");
        let err = src
            .note(&"private/secret".parse().expect("id"))
            .expect_err("workspace rule still applies");
        assert!(err.to_string().contains("access denied"), "{err}");
    }

    #[test]
    fn paper_is_denied_through_the_real_matcher_on_its_source_files() {
        let f = setup_workspace("denyPaths = [\"library/**\"]");
        let src = make_source(&f);
        let err = src
            .paper(&"vaswani2017".parse().expect("key"))
            .expect_err("library denied");
        assert!(err.to_string().contains("access denied"), "{err}");
    }

    #[test]
    fn context_source_resolves_all_entities_and_missing_returns_none() {
        let f = setup_workspace("denyPaths = [\"private/**\"]");
        let src = make_source(&f);

        let note = src
            .note(&"notes/public".parse().expect("id"))
            .expect("ok")
            .expect("present");
        assert!(note.contains("# Public Note") && note.contains("0.14"));

        let missing = src
            .note(&"notes/does-not-exist".parse().expect("id"))
            .expect("ok");
        assert_eq!(missing, None);

        let paper = src
            .paper(&"vaswani2017".parse().expect("key"))
            .expect("ok")
            .expect("present");
        assert!(paper.contains("Attention Is All You Need") && paper.contains("Ashish Vaswani"));

        let hl = src
            .highlight(&"vaswani2017".parse().expect("key"), 2, "h1")
            .expect("ok")
            .expect("present");
        assert!(hl.contains("scaled dot-product attention") && hl.contains("core formula"));

        let run = src
            .run_summary(&"run1.csv".parse().expect("run"))
            .expect("ok")
            .expect("present");
        assert!(run.contains("loss") && run.contains("0.140000"), "{run}");

        let sota = src.sota_markdown("vit").expect("ok").expect("present");
        assert!(sota.contains("**88.5**") && sota.contains("86M"), "{sota}");

        let cell = src
            .sota_cell("vit", &"vaswani2017".parse().expect("key"), "top1")
            .expect("ok")
            .expect("present");
        assert!(
            cell.contains("88.5 %") && cell.contains("best in column"),
            "{cell}"
        );

        let hyp = src
            .hypothesis(&"H-01".parse().expect("hyp"))
            .expect("ok")
            .expect("present");
        assert!(
            hyp.contains("Cosine schedule")
                && hyp.contains("Smoother lr decay")
                && hyp.contains("Extra hypothesis body notes."),
            "{hyp}"
        );
    }

    #[test]
    fn context_source_enforces_deny_paths_across_every_kind() {
        let f = setup_workspace(
            "denyPaths = [\"private/**\", \"experiments/secret_run.csv\", \"sota/vit.json\", \"hypotheses/H-01.md\", \"library/highlights/**\"]",
        );
        let src = make_source(&f);

        let denied_note = src
            .note(&"private/secret".parse().expect("id"))
            .expect_err("must deny note");
        assert!(denied_note.to_string().contains("access denied"));

        let denied_run = src
            .run_summary(&"secret_run.csv".parse().expect("run"))
            .expect_err("must deny run");
        assert!(denied_run.to_string().contains("access denied"));

        let denied_sota = src.sota_markdown("vit").expect_err("must deny sota");
        assert!(denied_sota.to_string().contains("access denied"));

        let denied_cell = src
            .sota_cell("vit", &"vaswani2017".parse().expect("key"), "top1")
            .expect_err("must deny sota cell");
        assert!(denied_cell.to_string().contains("access denied"));

        let denied_hyp = src
            .hypothesis(&"H-01".parse().expect("hyp"))
            .expect_err("must deny hypothesis");
        assert!(denied_hyp.to_string().contains("access denied"));

        let denied_hl = src
            .highlight(&"vaswani2017".parse().expect("key"), 2, "h1")
            .expect_err("must deny highlight");
        assert!(denied_hl.to_string().contains("access denied"));

        // Composer refuses to build a prompt containing any denied chip.
        let chips = vec![ContextChip {
            target: EntityRef::Note {
                id: "private/secret".parse().expect("id"),
            },
            label: "Secret".into(),
            est_tokens: 0,
        }];
        let err = ContextComposer::new(&src)
            .compose(&AgentRules::default(), &chips)
            .expect_err("composer must fail closed");
        assert!(err.to_string().contains("access denied"));
    }

    #[test]
    fn mcp_effective_flag_and_cli_trust_round_trip() {
        let f = setup_workspace("allowWriteTools = false\ndenyPaths = [\"private/**\"]");
        let ws = workspace_handles(&f.state).expect("handles");

        let status = build_mcp_status(&f.state.app_data_dir, &ws.id, &ws.root, false).expect("mcp");
        let write_tool = status
            .tools
            .iter()
            .find(|t| t.name == "append_to_note")
            .expect("write tool");
        assert!(write_tool.enabled && !write_tool.effective);

        // allowWriteTools in the (clonable) workspace file is not enough on its own.
        let unapproved =
            build_mcp_status(&f.state.app_data_dir, &ws.id, &ws.root, true).expect("mcp");
        assert!(
            !unapproved
                .tools
                .iter()
                .find(|t| t.name == "append_to_note")
                .expect("write tool")
                .effective
        );
        core_mcp::permissions::set_write_approved(
            &mcp_permissions_path(&f.state.app_data_dir),
            &ws.id,
            true,
        )
        .expect("approve");
        let status_write =
            build_mcp_status(&f.state.app_data_dir, &ws.id, &ws.root, true).expect("mcp");
        let write_tool_on = status_write
            .tools
            .iter()
            .find(|t| t.name == "append_to_note")
            .expect("write tool");
        assert!(write_tool_on.enabled && write_tool_on.effective);

        // CLI trust persists in app_data_dir, never inside the workspace folder.
        let trust_path = f.state.app_data_dir.join(CLI_TRUST_FILE);
        let trust = TrustStore::load(&trust_path).expect("trust");
        let cfg = fresh_config(&ws.root, &ws.fallback).expect("cfg");
        let before = list_templates(&ws.root, &ws.id, &cfg.env, &trust).expect("templates");
        assert!(before.iter().all(|t| !t.trusted));
        let claude = find_template(&ws.root, "claude").expect("claude");
        trust.trust(&ws.id, &claude, &cfg.env).expect("trust");
        let after = list_templates(&ws.root, &ws.id, &cfg.env, &trust).expect("templates");
        assert!(after.iter().find(|t| t.id == "claude").expect("c").trusted);
        assert!(!f.root.join(CLI_TRUST_FILE).exists());
    }
}
