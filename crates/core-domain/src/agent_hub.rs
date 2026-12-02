//! Local CLI agents (claude, codex, aider, agy): streaming events, templates and MCP tool
//! permissions, plus the Workspace Assistant (NotebookLM / Verifier / Editor modes).

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{AgentKind, ContextChip, NlmCitation, TokenUsage, UnixMillis};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ChatRole {
    User,
    Assistant,
}

/// One transcript entry. `native` keeps the provider's own content blocks (JSON text) for
/// assistant turns so they can be replayed unchanged (Anthropic thinking blocks must be).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ChatMessage {
    pub role: ChatRole,
    /// Plain text shown in the UI.
    pub text: String,
    #[serde(default)]
    pub native: Option<String>,
    #[ts(type = "number")]
    pub at: UnixMillis,
}

/// Why a turn ended (normalised across providers).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum StopReason {
    EndTurn,
    MaxTokens,
    Refusal,
    Cancelled,
    Error,
    Other,
}

/// Streamed to the UI through `tauri::ipc::Channel<AgentEvent>` while a turn runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
#[ts(export)]
pub enum AgentEvent {
    Started {
        model: String,
    },
    TextDelta {
        text: String,
    },
    /// Summarised reasoning, when the provider exposes it.
    ThinkingDelta {
        text: String,
    },
    /// Running usage (may arrive several times; last one wins).
    Usage {
        usage: TokenUsage,
    },
    Completed {
        stop_reason: StopReason,
        message: ChatMessage,
        usage: TokenUsage,
        /// Refusal category / provider detail, when `stop_reason` is `refusal` or `other`.
        detail: Option<String>,
    },
    Error {
        code: String,
        message: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum CliMode {
    /// Raw PTY, rendered by a terminal emulator.
    Terminal,
    /// Non-interactive JSON-lines output parsed into `AgentEvent`s.
    Structured,
}

/// A local CLI agent the user can launch. Built-ins: claude, codex, aider.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CliTemplate {
    pub id: String,
    pub label: String,
    /// Program + args for terminal mode; `{cwd}`, `{mcp_config}` are substituted.
    pub terminal: Vec<String>,
    /// Program + args for structured mode (`{prompt}` substituted); `None` if unsupported.
    pub structured: Option<Vec<String>>,
    pub builtin: bool,
    /// Whether the user has trusted this exact command for this workspace.
    pub trusted: bool,
    /// Resolved on PATH.
    pub available: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CliSpawn {
    pub template_id: String,
    pub mode: CliMode,
    /// Structured mode only.
    #[serde(default)]
    pub prompt: Option<String>,
    pub cols: u16,
    pub rows: u16,
}

/// Output of a running CLI process.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
#[ts(export)]
pub enum CliEvent {
    /// Terminal bytes (UTF-8, lossy) for the terminal emulator.
    Output {
        data: String,
    },
    /// Structured mode, parsed from the CLI's JSON lines.
    Agent {
        event: AgentEvent,
    },
    Exited {
        code: Option<i32>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct McpToolInfo {
    pub name: String,
    pub description: String,
    // Write tools also require agentRules.allowWriteTools.
    pub write: bool,
    pub enabled: bool,
    // True when actually offered to MCP clients (enabled && (!write || allowWriteTools)).
    #[serde(default)]
    pub effective: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct McpStatus {
    pub tools: Vec<McpToolInfo>,
    /// Command line that starts the stdio MCP server for this workspace.
    pub command: Vec<String>,
    /// Ready-to-paste MCP client config (JSON) for external tools.
    pub config_json: String,
}

/// Which of the Workspace Assistant's modes handles a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum AssistantMode {
    /// Grounded answers from the linked Gemini Notebook (`nlm`), no local agent tokens.
    NotebookLm,
    /// Read-only cross-check by the local agent against sources and external knowledge.
    Verifier,
    /// The local agent may create and edit files inside the workspace.
    Editor,
}

/// One entry of the assistant history (`.researchos/agents/assistant.jsonl`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AssistantTurn {
    pub mode: AssistantMode,
    pub role: ChatRole,
    pub text: String,
    #[ts(type = "number")]
    pub at: UnixMillis,
    /// NotebookLM answers: citation markers and their sources.
    #[serde(default)]
    pub citations: Vec<NlmCitation>,
    /// Local agent that produced (or will receive) the turn.
    #[serde(default)]
    pub agent: Option<AgentKind>,
    /// The run failed or was stopped; `text` holds what arrived.
    #[serde(default)]
    pub failed: bool,
}

/// A Verifier/Editor request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AssistantRequest {
    pub mode: AssistantMode,
    pub prompt: String,
    #[serde(default)]
    pub chips: Vec<ContextChip>,
    /// Workspace-relative path of the file open in the focused pane.
    #[serde(default)]
    pub active_path: Option<String>,
}

/// What the assistant can use on this device for the open workspace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AssistantStatus {
    pub agent: AgentKind,
    pub claude_available: bool,
    pub agy_available: bool,
    pub notebooklm_mcp_available: bool,
    /// Built-in templates the user trusted for this workspace (`claude-verifier`...).
    pub trusted: Vec<String>,
}

/// Where a citation points inside a workspace file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CitationTarget {
    pub path: String,
    /// 1-based line in a text file.
    pub line: Option<u32>,
    /// 1-based PDF page.
    pub page: Option<u32>,
    /// 1-based notebook cell.
    pub cell: Option<u32>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_shapes() {
        let e = AgentEvent::TextDelta { text: "hi".into() };
        assert_eq!(
            serde_json::to_string(&e).expect("ser"),
            r#"{"type":"textDelta","text":"hi"}"#
        );
        let c: CliEvent = serde_json::from_str(r#"{"type":"exited","code":null}"#).expect("de");
        assert_eq!(c, CliEvent::Exited { code: None });
        let s: StopReason = serde_json::from_str(r#""maxTokens""#).expect("de");
        assert_eq!(s, StopReason::MaxTokens);
    }

    #[test]
    fn spawn_defaults() {
        let s: CliSpawn = serde_json::from_str(
            r#"{"templateId":"claude","mode":"terminal","cols":120,"rows":30}"#,
        )
        .expect("de");
        assert_eq!(s.prompt, None);
        assert_eq!(s.mode, CliMode::Terminal);

        let tool = McpToolInfo {
            name: "append_to_note".into(),
            description: "Append".into(),
            write: true,
            enabled: true,
            effective: false,
        };
        let back: McpToolInfo =
            serde_json::from_str(&serde_json::to_string(&tool).expect("ser")).expect("de");
        assert_eq!(back, tool);
    }
}
