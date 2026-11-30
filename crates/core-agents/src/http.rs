//! Shared HTTP plumbing for the SSE adapters: client config, status mapping, one retry,
//! cancellation and the `Started` .. `Completed`/`Error` event envelope.

use std::time::Duration;

use core_domain::{AgentEvent, UnixMillis};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::adapter::{AgentError, CompletedTurn};
use crate::sse::{SseEvent, SseParser};

pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Max silence between two reads of a streaming body (no total timeout: turns can be long).
pub const READ_TIMEOUT: Duration = Duration::from_secs(120);
const RETRY_DELAY: Duration = Duration::from_millis(500);
const MAX_ERROR_BODY: usize = 64 * 1024;

/// The HTTP client every adapter shares (rustls, 10 s connect, 120 s per-read timeout).
pub fn build_client() -> Result<reqwest::Client, AgentError> {
    reqwest::Client::builder()
        .connect_timeout(CONNECT_TIMEOUT)
        .read_timeout(READ_TIMEOUT)
        .user_agent(concat!("ResearchOS/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| AgentError::Network(e.without_url().to_string()))
}

/// Milliseconds since the Unix epoch.
pub(crate) fn now_ms() -> UnixMillis {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| {
            UnixMillis::try_from(d.as_millis()).unwrap_or(UnixMillis::MAX)
        })
}

/// Stable machine code for an `AgentEvent::Error`.
pub fn error_code(e: &AgentError) -> &'static str {
    match e {
        AgentError::MissingKey(_) => "missingKey",
        AgentError::Api { .. } => "api",
        AgentError::RateLimited { .. } => "rateLimited",
        AgentError::Network(_) => "network",
        AgentError::Protocol { .. } => "protocol",
        AgentError::Cancelled => "cancelled",
    }
}

/// Provider-specific SSE event decoding.
pub(crate) trait Decoder: Send {
    /// Handles one event, pushing UI events to `out`. `Ok(true)` = terminal event seen.
    fn event(&mut self, ev: &SseEvent, out: &mut Vec<AgentEvent>) -> Result<bool, AgentError>;
    /// Builds the finished turn; `terminal` tells whether a terminal event was seen.
    fn finish(self, terminal: bool) -> Result<CompletedTurn, AgentError>;
}

struct Failure {
    error: AgentError,
    retryable: bool,
}

impl Failure {
    fn fatal(error: AgentError) -> Self {
        Self {
            error,
            retryable: false,
        }
    }
}

fn overloaded(e: &AgentError) -> bool {
    matches!(e, AgentError::Api { status: 529, .. })
}

pub(crate) async fn emit(events: &mpsc::Sender<AgentEvent>, ev: AgentEvent) {
    // A closed receiver only means nobody is watching; the turn still completes.
    let _ = events.send(ev).await;
}

/// Runs one streamed request with the full event envelope and at most one retry
/// (HTTP 529 / `overloaded_error` / connection failure, only before any delta was sent).
pub(crate) async fn run_sse<D: Decoder>(
    provider: &str,
    model: &str,
    make_request: impl Fn() -> reqwest::RequestBuilder,
    make_decoder: impl Fn() -> D,
    events: &mpsc::Sender<AgentEvent>,
    cancel: &CancellationToken,
) -> Result<CompletedTurn, AgentError> {
    emit(
        events,
        AgentEvent::Started {
            model: model.to_owned(),
        },
    )
    .await;
    let mut tries = 0;
    let result = loop {
        tries += 1;
        match attempt(provider, &make_request, make_decoder(), events, cancel).await {
            Ok(turn) => break Ok(turn),
            Err(f) if f.retryable && tries < 2 => {
                tokio::select! {
                    biased;
                    _ = cancel.cancelled() => break Err(AgentError::Cancelled),
                    _ = tokio::time::sleep(RETRY_DELAY) => {}
                }
            }
            Err(f) => break Err(f.error),
        }
    };
    match &result {
        Ok(turn) => {
            emit(
                events,
                AgentEvent::Completed {
                    stop_reason: turn.stop_reason,
                    message: turn.message.clone(),
                    usage: turn.usage,
                    detail: turn.detail.clone(),
                },
            )
            .await;
        }
        Err(e) => {
            emit(
                events,
                AgentEvent::Error {
                    code: error_code(e).to_owned(),
                    message: e.to_string(),
                },
            )
            .await;
        }
    }
    result
}

async fn attempt<D: Decoder>(
    provider: &str,
    make_request: &impl Fn() -> reqwest::RequestBuilder,
    mut decoder: D,
    events: &mpsc::Sender<AgentEvent>,
    cancel: &CancellationToken,
) -> Result<CompletedTurn, Failure> {
    let sent = tokio::select! {
        biased;
        _ = cancel.cancelled() => return Err(Failure::fatal(AgentError::Cancelled)),
        r = make_request().send() => r,
    };
    let mut resp = sent.map_err(|e| Failure {
        retryable: !e.is_timeout(),
        error: AgentError::Network(e.without_url().to_string()),
    })?;
    if !resp.status().is_success() {
        let error = status_error(provider, &mut resp, cancel).await;
        return Err(Failure {
            retryable: overloaded(&error),
            error,
        });
    }
    let mut parser = SseParser::new();
    let mut out = Vec::new();
    let mut emitted = false;
    let mut terminal = false;
    'read: loop {
        let chunk = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(Failure::fatal(AgentError::Cancelled)),
            c = resp.chunk() => c,
        };
        let parsed = match chunk {
            Ok(Some(bytes)) => parser.push(&bytes),
            Ok(None) => {
                let tail: Vec<SseEvent> = parser.finish().into_iter().collect();
                for ev in &tail {
                    terminal |= feed(&mut decoder, ev, &mut out, events, &mut emitted).await?;
                }
                break 'read;
            }
            Err(e) => {
                return Err(Failure {
                    retryable: !emitted && !e.is_timeout(),
                    error: AgentError::Network(e.without_url().to_string()),
                });
            }
        };
        for ev in &parsed {
            if feed(&mut decoder, ev, &mut out, events, &mut emitted).await? {
                terminal = true;
                break 'read;
            }
        }
    }
    decoder.finish(terminal).map_err(Failure::fatal)
}

async fn feed<D: Decoder>(
    decoder: &mut D,
    ev: &SseEvent,
    out: &mut Vec<AgentEvent>,
    events: &mpsc::Sender<AgentEvent>,
    emitted: &mut bool,
) -> Result<bool, Failure> {
    let terminal = decoder.event(ev, out).map_err(|error| Failure {
        retryable: overloaded(&error) && !*emitted,
        error,
    })?;
    for e in out.drain(..) {
        if matches!(
            e,
            AgentEvent::TextDelta { .. } | AgentEvent::ThinkingDelta { .. }
        ) {
            *emitted = true;
        }
        emit(events, e).await;
    }
    Ok(terminal)
}

/// Maps a non-2xx response to an error: 429 -> `RateLimited` (with `retry-after`),
/// anything else -> `Api` with the provider's message.
async fn status_error(
    provider: &str,
    resp: &mut reqwest::Response,
    cancel: &CancellationToken,
) -> AgentError {
    let status = resp.status().as_u16();
    let retry_after_s = resp
        .headers()
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok());
    let mut body = Vec::new();
    while body.len() < MAX_ERROR_BODY {
        let chunk = tokio::select! {
            biased;
            _ = cancel.cancelled() => return AgentError::Cancelled,
            c = resp.chunk() => c,
        };
        match chunk {
            Ok(Some(b)) => body.extend_from_slice(&b),
            _ => break,
        }
    }
    let body = String::from_utf8_lossy(&body);
    if status == 429 {
        return AgentError::RateLimited {
            provider: provider.to_owned(),
            retry_after_s,
        };
    }
    AgentError::Api {
        provider: provider.to_owned(),
        status,
        message: error_message(&body),
    }
}

/// Extracts `error.message` (Anthropic, OpenAI, Gemini shapes) or a trimmed body excerpt.
pub(crate) fn error_message(body: &str) -> String {
    let parsed: Option<serde_json::Value> = serde_json::from_str(body).ok();
    let msg = parsed.as_ref().and_then(|v| {
        let e = v.get("error").unwrap_or(v);
        e.get("message")
            .and_then(|m| m.as_str())
            .or_else(|| e.as_str())
            .map(str::to_owned)
    });
    msg.unwrap_or_else(|| body.trim().chars().take(300).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_and_messages() {
        assert_eq!(error_code(&AgentError::Cancelled), "cancelled");
        assert_eq!(
            error_code(&AgentError::RateLimited {
                provider: "x".into(),
                retry_after_s: None
            }),
            "rateLimited"
        );
        assert_eq!(
            error_code(&AgentError::MissingKey("x".into())),
            "missingKey"
        );
        assert_eq!(error_code(&AgentError::Network("x".into())), "network");
        assert_eq!(
            error_message(r#"{"type":"error","error":{"type":"x","message":"bad key"}}"#),
            "bad key"
        );
        assert_eq!(error_message(r#"{"error":"plain"}"#), "plain");
        assert_eq!(error_message("  <html>oops</html> "), "<html>oops</html>");
        assert!(now_ms() > 1_700_000_000_000);
    }

    #[test]
    fn client_builds() {
        assert!(build_client().is_ok());
    }
}
