//! The provider-neutral streaming interface every API adapter implements.

use core_domain::{AgentEvent, ChatMessage, IpcError, IpcErrorCode, StopReason, TokenUsage};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

/// A system-prompt block. `cache` asks providers that support explicit prompt caching
/// (Anthropic `cache_control`) to put a breakpoint after this block; others ignore it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemBlock {
    pub text: String,
    pub cache: bool,
}

/// Fully composed request: context chips are already resolved into `system` blocks
/// (stable content first, so prompt caches hit across turns).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedRequest {
    pub model: String,
    pub system: Vec<SystemBlock>,
    /// Full history ending with the new user message.
    pub messages: Vec<ChatMessage>,
    pub max_tokens: u32,
    /// Provider effort/reasoning level (`low`..`max`) where supported.
    pub effort: Option<String>,
}

/// Result of a finished turn (also sent as `AgentEvent::Completed`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletedTurn {
    pub message: ChatMessage,
    pub usage: TokenUsage,
    pub stop_reason: StopReason,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AgentError {
    #[error("missing API key for {0}")]
    MissingKey(String),
    #[error("{provider} rejected the request ({status}): {message}")]
    Api {
        provider: String,
        status: u16,
        message: String,
    },
    #[error("rate limited by {provider}; retry after {retry_after_s:?} s")]
    RateLimited {
        provider: String,
        retry_after_s: Option<u64>,
    },
    #[error("network error: {0}")]
    Network(String),
    #[error("malformed stream from {provider}: {message}")]
    Protocol { provider: String, message: String },
    #[error("cancelled")]
    Cancelled,
}

impl From<AgentError> for IpcError {
    fn from(e: AgentError) -> Self {
        let code = match &e {
            AgentError::MissingKey(_) | AgentError::Api { .. } => IpcErrorCode::InvalidInput,
            AgentError::RateLimited { .. } | AgentError::Network(_) => IpcErrorCode::Network,
            AgentError::Protocol { .. } => IpcErrorCode::Parse,
            AgentError::Cancelled => IpcErrorCode::Cancelled,
        };
        IpcError::new(code, e.to_string())
    }
}

/// Streaming chat adapter. Implementations must:
/// - send `Started` first, then `TextDelta`/`ThinkingDelta`/`Usage` as they arrive,
///   and finish with exactly one `Completed` (also returned) or one `Error`;
/// - stop promptly (and return `AgentError::Cancelled`) when `cancel` fires;
/// - never log or echo API keys.
#[async_trait::async_trait]
pub trait AgentAdapter: Send + Sync {
    /// Stable provider id (`anthropic`, `openai`, `deepseek`, `gemini`, `compat:<name>`).
    fn id(&self) -> &str;

    async fn stream(
        &self,
        request: PreparedRequest,
        events: mpsc::Sender<AgentEvent>,
        cancel: CancellationToken,
    ) -> Result<CompletedTurn, AgentError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_map_to_ipc_codes() {
        let e: IpcError = AgentError::RateLimited {
            provider: "anthropic".into(),
            retry_after_s: Some(3),
        }
        .into();
        assert_eq!(e.code, IpcErrorCode::Network);
        let e: IpcError = AgentError::Cancelled.into();
        assert_eq!(e.code, IpcErrorCode::Cancelled);
        assert!(
            !IpcError::from(AgentError::MissingKey("openai".into()))
                .message
                .contains("sk-")
        );
    }
}
