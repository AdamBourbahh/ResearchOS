//! Agent hub sessions: provider selection, pinned context and token/cost telemetry.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{EntityRef, SessionId, UnixMillis, WorkspaceId};

/// Where completions come from. API providers stream over SSE; `cli` spawns a local,
/// already-authenticated CLI (claude, codex, aider, ...) through a PTY.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
#[ts(export)]
pub enum AgentProvider {
    Anthropic,
    OpenAi,
    DeepSeek,
    Gemini,
    /// Any OpenAI-compatible endpoint (Ollama, vLLM, OpenRouter, ...).
    OpenAiCompatible {
        endpoint: String,
    },
    /// Command template; `{prompt_file}` and `{cwd}` are substituted at spawn time.
    Cli {
        command: String,
    },
}

impl AgentProvider {
    /// API providers need a key from the keystore; CLI bridges use the CLI's own auth.
    pub fn needs_api_key(&self) -> bool {
        match self {
            Self::Cli { .. } => false,
            Self::OpenAiCompatible { endpoint } => !is_local_endpoint(endpoint),
            _ => true,
        }
    }
}

fn is_local_endpoint(url: &str) -> bool {
    let rest = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))
        .unwrap_or(url);
    let host = match rest.strip_prefix('[') {
        Some(v6) => v6.split(']').next(),
        None => rest.split(['/', ':']).next(),
    };
    matches!(host, Some("localhost" | "127.0.0.1" | "::1"))
}

/// An explicitly pinned piece of context (file, run, SOTA table, PDF highlight).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ContextChip {
    pub target: EntityRef,
    pub label: String,
    /// Rust-side pre-send token estimate for this chip.
    pub est_tokens: u32,
}

/// Cumulative usage; cost in micro-USD to avoid float drift in the ledger.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct TokenUsage {
    #[ts(type = "number")]
    pub input: u64,
    #[ts(type = "number")]
    pub output: u64,
    #[ts(type = "number")]
    pub cache_read: u64,
    #[ts(type = "number")]
    pub cache_write: u64,
    #[ts(type = "number")]
    pub cost_micro_usd: u64,
}

impl TokenUsage {
    pub fn add(&mut self, other: &Self) {
        self.input = self.input.saturating_add(other.input);
        self.output = self.output.saturating_add(other.output);
        self.cache_read = self.cache_read.saturating_add(other.cache_read);
        self.cache_write = self.cache_write.saturating_add(other.cache_write);
        self.cost_micro_usd = self.cost_micro_usd.saturating_add(other.cost_micro_usd);
    }

    /// Share of prompt tokens served from the provider's prompt cache (0..=1).
    pub fn cache_hit_ratio(&self) -> f64 {
        let prompt = self.input + self.cache_read + self.cache_write;
        if prompt == 0 {
            0.0
        } else {
            self.cache_read as f64 / prompt as f64
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AgentSession {
    pub id: SessionId,
    pub workspace: WorkspaceId,
    pub provider: AgentProvider,
    pub model: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub context: Vec<ContextChip>,
    #[serde(default)]
    pub usage: TokenUsage,
    #[ts(type = "number")]
    pub started_at: UnixMillis,
}

impl AgentSession {
    pub fn pinned_tokens(&self) -> u64 {
        self.context.iter().map(|c| u64::from(c.est_tokens)).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_json_and_key_rules() {
        let p: AgentProvider = serde_json::from_str(
            r#"{"type":"openAiCompatible","endpoint":"http://localhost:11434/v1"}"#,
        )
        .expect("de");
        assert!(!p.needs_api_key());
        let remote = AgentProvider::OpenAiCompatible {
            endpoint: "https://openrouter.ai/api/v1".into(),
        };
        assert!(remote.needs_api_key());
        assert!(AgentProvider::Anthropic.needs_api_key());
        assert!(
            !AgentProvider::Cli {
                command: "claude -p".into()
            }
            .needs_api_key()
        );
        assert_eq!(
            serde_json::to_string(&AgentProvider::DeepSeek).expect("ser"),
            r#"{"type":"deepSeek"}"#
        );
        assert!(
            !AgentProvider::OpenAiCompatible {
                endpoint: "http://[::1]:8000".into()
            }
            .needs_api_key()
        );
        assert!(
            AgentProvider::OpenAiCompatible {
                endpoint: "http://localhost.evil.com".into()
            }
            .needs_api_key()
        );
    }

    #[test]
    fn usage_accumulates_and_ratio() {
        let mut u = TokenUsage::default();
        assert_eq!(u.cache_hit_ratio(), 0.0);
        u.add(&TokenUsage {
            input: 100,
            output: 50,
            cache_read: 300,
            cache_write: 100,
            cost_micro_usd: 1_250,
        });
        u.add(&TokenUsage {
            input: u64::MAX,
            ..TokenUsage::default()
        });
        assert_eq!(u.input, u64::MAX);
        assert_eq!(u.cost_micro_usd, 1_250);
        let v = TokenUsage {
            input: 100,
            cache_read: 300,
            cache_write: 100,
            ..TokenUsage::default()
        };
        assert!((v.cache_hit_ratio() - 0.6).abs() < 1e-12);
    }

    #[test]
    fn session_round_trip_and_pinned_tokens() {
        let s = AgentSession {
            id: "s-1".parse().expect("id"),
            workspace: "thesis".parse().expect("id"),
            provider: AgentProvider::Cli {
                command: "codex exec".into(),
            },
            model: "default".into(),
            title: Some("ViT ablation".into()),
            context: vec![
                ContextChip {
                    target: EntityRef::Run {
                        id: "r1".parse().expect("id"),
                    },
                    label: "r1".into(),
                    est_tokens: 800,
                },
                ContextChip {
                    target: EntityRef::Sota {
                        matrix: "vit".into(),
                    },
                    label: "vit".into(),
                    est_tokens: 1200,
                },
            ],
            usage: TokenUsage::default(),
            started_at: 5,
        };
        assert_eq!(s.pinned_tokens(), 2000);
        let back: AgentSession =
            serde_json::from_str(&serde_json::to_string(&s).expect("ser")).expect("de");
        assert_eq!(back, s);
    }
}
