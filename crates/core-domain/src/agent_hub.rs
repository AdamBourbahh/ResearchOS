//! Phase 5 Agent Hub DTOs: chat transcripts, streaming events, provider/model catalogue,
//! cost ledger, CLI bridges and MCP tool permissions.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{AgentProvider, AgentSession, ContextChip, SessionId, TokenUsage, UnixMillis};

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

/// Prices in micro-USD per million tokens (integer arithmetic in the ledger).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ModelPrice {
    #[ts(type = "number")]
    pub input: u64,
    #[ts(type = "number")]
    pub output: u64,
    #[ts(type = "number")]
    pub cache_write: u64,
    #[ts(type = "number")]
    pub cache_read: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ModelInfo {
    pub id: String,
    pub label: String,
    #[ts(type = "number | null")]
    pub context_tokens: Option<u64>,
    /// `None` = unknown price (cost shown as "—" until configured in pricing.toml).
    pub price: Option<ModelPrice>,
}

/// A provider as the UI sees it. Keys are never sent to the UI, only `hasKey`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ProviderStatus {
    /// Stable id: `anthropic`, `openai`, `deepseek`, `gemini`, `compat:<name>`.
    pub id: String,
    pub label: String,
    pub provider: AgentProvider,
    pub has_key: bool,
    pub needs_key: bool,
    pub models: Vec<ModelInfo>,
}

/// Pre-send estimate for the current draft + pinned context.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ContextEstimate {
    /// Pinned chips with `est_tokens` filled in.
    pub chips: Vec<ContextChip>,
    /// System + context + history + draft, approximate.
    pub input_tokens: u32,
    /// Estimated input cost of the next request (no cache hits assumed); `None` if unpriced.
    #[ts(type = "number | null")]
    pub cost_micro_usd: Option<u64>,
    /// Name of the estimator used (e.g. "o200k≈").
    pub method: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AgentTranscript {
    pub session: AgentSession,
    pub messages: Vec<ChatMessage>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LedgerRow {
    pub provider: String,
    pub model: String,
    pub requests: u32,
    pub usage: TokenUsage,
    /// Share of prompt tokens read from cache, 0..=1.
    pub cache_hit_ratio: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LedgerSummary {
    pub rows: Vec<LedgerRow>,
    pub total: TokenUsage,
    #[ts(type = "number | null")]
    pub since: Option<UnixMillis>,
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

/// Creates a chat session with an API provider.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AgentSessionCreate {
    pub provider_id: String,
    pub model: String,
}

/// Summary row for the session list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AgentSessionSummary {
    pub id: SessionId,
    pub title: String,
    pub provider_id: String,
    pub model: String,
    pub messages: u32,
    #[ts(type = "number")]
    pub updated: UnixMillis,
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
