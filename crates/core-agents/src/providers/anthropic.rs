//! Anthropic Messages API over raw HTTP + SSE (Rust has no official SDK).

use std::collections::BTreeMap;

use core_domain::{AgentEvent, ChatMessage, ChatRole, ModelInfo, StopReason, TokenUsage};
use serde::Serialize;
use serde_json::Value;
use serde_json::value::RawValue;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::adapter::{AgentAdapter, AgentError, CompletedTurn, PreparedRequest};
use crate::http::{Decoder, now_ms, run_sse};
use crate::keystore::Secret;
use crate::pricing::{ANTHROPIC_MODELS, builtin_price};
use crate::sse::SseEvent;

pub const ID: &str = "anthropic";
pub const DEFAULT_BASE_URL: &str = "https://api.anthropic.com";
pub const API_VERSION: &str = "2026-10-21";
pub const DEFAULT_MODEL: &str = "claude-opus-5-5";
/// Sent explicitly: Opus 5.5 defaults to `medium` server-side.
pub const DEFAULT_EFFORT: &str = "high";
/// Used when `PreparedRequest.max_tokens == 0`.
pub const DEFAULT_MAX_TOKENS: u32 = 64_000;
pub const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";
/// Models that get the server-side refusal fallback (`fallbacks: "default"`).
pub const FALLBACK_MODELS: &[&str] = &[
    "claude-opus-5-5",
    "claude-sonnet-5-5",
    "claude-fable-5-2",
    "claude-fable-5-1",
    "claude-opus-5",
];
const MAX_CACHE_BREAKPOINTS: usize = 4;

/// Built-in model catalogue with prices.
pub fn models() -> Vec<ModelInfo> {
    ANTHROPIC_MODELS
        .iter()
        .map(|&(id, label, ..)| ModelInfo {
            id: id.to_owned(),
            label: label.to_owned(),
            context_tokens: Some(1_000_000),
            price: builtin_price(id),
        })
        .collect()
}

#[derive(Debug, Clone)]
pub struct Anthropic {
    client: reqwest::Client,
    base_url: String,
    api_key: Secret,
}

impl Anthropic {
    pub fn new(client: reqwest::Client, api_key: Secret) -> Self {
        Self {
            client,
            base_url: DEFAULT_BASE_URL.to_owned(),
            api_key,
        }
    }

    /// Overrides the API origin (proxies, tests). No trailing slash needed.
    pub fn with_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = base_url.into().trim_end_matches('/').to_owned();
        self
    }
}

#[derive(Serialize)]
struct CacheControl {
    #[serde(rename = "type")]
    kind: &'static str,
}

#[derive(Serialize)]
struct SystemText<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    text: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    cache_control: Option<CacheControl>,
}

#[derive(Serialize)]
#[serde(untagged)]
enum Content<'a> {
    Text(&'a str),
    Native(&'a RawValue),
}

#[derive(Serialize)]
struct Message<'a> {
    role: &'static str,
    content: Content<'a>,
}

#[derive(Serialize)]
struct Thinking {
    #[serde(rename = "type")]
    kind: &'static str,
    display: &'static str,
}

#[derive(Serialize)]
struct OutputConfig<'a> {
    effort: &'a str,
}

#[derive(Serialize)]
struct Body<'a> {
    model: &'a str,
    max_tokens: u32,
    stream: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    system: Vec<SystemText<'a>>,
    messages: Vec<Message<'a>>,
    thinking: Thinking,
    output_config: OutputConfig<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    fallbacks: Option<&'static str>,
}

fn uses_fallback(model: &str) -> bool {
    FALLBACK_MODELS.contains(&model)
}

/// Parses a stored `native` content array; anything else falls back to plain text.
fn native_blocks(m: &ChatMessage) -> Option<&RawValue> {
    let raw = m.native.as_deref()?;
    if !raw.trim_start().starts_with('[') {
        return None;
    }
    serde_json::from_str::<&RawValue>(raw).ok()
}

/// JSON body for `POST /v1/messages`. Never contains sampling parameters.
pub fn request_body(req: &PreparedRequest) -> Result<String, AgentError> {
    let blocks: Vec<_> = req.system.iter().filter(|b| !b.text.is_empty()).collect();
    // A breakpoint closes each run of cacheable blocks; keep the last four (they cover the most).
    let mut breakpoints: Vec<usize> = (0..blocks.len())
        .filter(|&i| blocks[i].cache && blocks.get(i + 1).is_none_or(|n| !n.cache))
        .collect();
    let excess = breakpoints.len().saturating_sub(MAX_CACHE_BREAKPOINTS);
    breakpoints.drain(..excess);
    let system = blocks
        .iter()
        .enumerate()
        .map(|(i, b)| SystemText {
            kind: "text",
            text: &b.text,
            cache_control: breakpoints
                .contains(&i)
                .then_some(CacheControl { kind: "ephemeral" }),
        })
        .collect();
    let mut messages = Vec::with_capacity(req.messages.len());
    for m in &req.messages {
        let msg = match m.role {
            ChatRole::User => Message {
                role: "user",
                content: Content::Text(&m.text),
            },
            ChatRole::Assistant => match native_blocks(m) {
                Some(raw) => Message {
                    role: "assistant",
                    content: Content::Native(raw),
                },
                None if m.text.is_empty() => continue,
                None => Message {
                    role: "assistant",
                    content: Content::Text(&m.text),
                },
            },
        };
        messages.push(msg);
    }
    let body = Body {
        model: &req.model,
        max_tokens: if req.max_tokens == 0 {
            DEFAULT_MAX_TOKENS
        } else {
            req.max_tokens
        },
        stream: true,
        system,
        messages,
        thinking: Thinking {
            kind: "adaptive",
            display: "summarized",
        },
        output_config: OutputConfig {
            effort: req.effort.as_deref().unwrap_or(DEFAULT_EFFORT),
        },
        fallbacks: uses_fallback(&req.model).then_some("default"),
    };
    serde_json::to_string(&body).map_err(|e| AgentError::Protocol {
        provider: ID.to_owned(),
        message: e.to_string(),
    })
}

#[async_trait::async_trait]
impl AgentAdapter for Anthropic {
    fn id(&self) -> &str {
        ID
    }

    async fn stream(
        &self,
        request: PreparedRequest,
        events: mpsc::Sender<AgentEvent>,
        cancel: CancellationToken,
    ) -> Result<CompletedTurn, AgentError> {
        let body = request_body(&request)?;
        let url = format!("{}/v1/messages", self.base_url);
        let fallback = uses_fallback(&request.model);
        let make = || {
            let mut rb = self
                .client
                .post(&url)
                .header("x-api-key", self.api_key.expose())
                .header("anthropic-version", API_VERSION)
                .header("content-type", "application/json")
                .header("accept", "text/event-stream");
            if fallback {
                rb = rb.header("anthropic-beta", FALLBACK_BETA);
            }
            rb.body(body.clone())
        };
        run_sse(
            ID,
            &request.model,
            make,
            StreamState::default,
            &events,
            &cancel,
        )
        .await
    }
}

#[derive(Debug)]
enum Block {
    Text(String),
    Thinking {
        thinking: String,
        signature: String,
    },
    /// Replayed verbatim (e.g. `redacted_thinking`).
    Opaque(Value),
    /// Unknown block types (`fallback`, server tools, ...): ignored.
    Ignored,
}

/// Decoder for the Messages SSE stream.
#[derive(Debug, Default)]
struct StreamState {
    blocks: BTreeMap<u64, Block>,
    usage: TokenUsage,
    stop_reason: Option<String>,
    stop_detail: Option<String>,
}

fn protocol(message: impl Into<String>) -> AgentError {
    AgentError::Protocol {
        provider: ID.to_owned(),
        message: message.into(),
    }
}

fn u(v: &Value, key: &str) -> Option<u64> {
    v.get(key).and_then(Value::as_u64)
}

fn str_of(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn status_for_error_type(kind: &str) -> u16 {
    match kind {
        "invalid_request_error" => 400,
        "authentication_error" => 401,
        "billing_error" => 402,
        "permission_error" => 403,
        "not_found_error" => 404,
        "request_too_large" => 413,
        "rate_limit_error" => 429,
        "timeout_error" => 504,
        "overloaded_error" => 529,
        _ => 500,
    }
}

impl StreamState {
    fn apply_usage(&mut self, usage: &Value) -> AgentEvent {
        if let Some(n) = u(usage, "input_tokens") {
            self.usage.input = n;
        }
        if let Some(n) = u(usage, "cache_creation_input_tokens") {
            self.usage.cache_write = n;
        }
        if let Some(n) = u(usage, "cache_read_input_tokens") {
            self.usage.cache_read = n;
        }
        if let Some(n) = u(usage, "output_tokens") {
            self.usage.output = n;
        }
        AgentEvent::Usage { usage: self.usage }
    }

    fn native(&self) -> String {
        let blocks: Vec<Value> = self
            .blocks
            .values()
            .filter_map(|b| match b {
                Block::Text(t) if !t.is_empty() => {
                    Some(serde_json::json!({"type": "text", "text": t}))
                }
                Block::Thinking {
                    thinking,
                    signature,
                } => Some(serde_json::json!({
                    "type": "thinking", "thinking": thinking, "signature": signature
                })),
                Block::Opaque(v) => Some(v.clone()),
                _ => None,
            })
            .collect();
        Value::Array(blocks).to_string()
    }
}

impl Decoder for StreamState {
    fn event(&mut self, ev: &SseEvent, out: &mut Vec<AgentEvent>) -> Result<bool, AgentError> {
        let v: Value =
            serde_json::from_str(&ev.data).map_err(|e| protocol(format!("bad event JSON: {e}")))?;
        let kind = v.get("type").and_then(Value::as_str).unwrap_or_default();
        let index = u(&v, "index").unwrap_or(0);
        match kind {
            "message_start" => {
                if let Some(usage) = v.pointer("/message/usage") {
                    out.push(self.apply_usage(usage));
                }
            }
            "content_block_start" => {
                let cb = v.get("content_block").cloned().unwrap_or(Value::Null);
                let block = match cb.get("type").and_then(Value::as_str) {
                    Some("text") => Block::Text(str_of(&cb, "text")),
                    Some("thinking") => Block::Thinking {
                        thinking: str_of(&cb, "thinking"),
                        signature: str_of(&cb, "signature"),
                    },
                    Some("redacted_thinking") => Block::Opaque(cb),
                    _ => Block::Ignored,
                };
                self.blocks.insert(index, block);
            }
            "content_block_delta" => {
                let d = v.get("delta").cloned().unwrap_or(Value::Null);
                let block = self.blocks.get_mut(&index);
                match (d.get("type").and_then(Value::as_str), block) {
                    (Some("text_delta"), Some(Block::Text(t))) => {
                        let s = str_of(&d, "text");
                        t.push_str(&s);
                        out.push(AgentEvent::TextDelta { text: s });
                    }
                    (Some("thinking_delta"), Some(Block::Thinking { thinking, .. })) => {
                        let s = str_of(&d, "thinking");
                        thinking.push_str(&s);
                        out.push(AgentEvent::ThinkingDelta { text: s });
                    }
                    (Some("signature_delta"), Some(Block::Thinking { signature, .. })) => {
                        signature.push_str(&str_of(&d, "signature"));
                    }
                    _ => {} // citations, tool input or deltas of ignored blocks
                }
            }
            "message_delta" => {
                if let Some(r) = v.pointer("/delta/stop_reason").and_then(Value::as_str) {
                    self.stop_reason = Some(r.to_owned());
                }
                if let Some(details) = v.pointer("/delta/stop_details").filter(|d| !d.is_null()) {
                    self.stop_detail = details
                        .get("category")
                        .and_then(Value::as_str)
                        .or_else(|| details.get("explanation").and_then(Value::as_str))
                        .map(str::to_owned);
                }
                if let Some(usage) = v.get("usage") {
                    out.push(self.apply_usage(usage));
                }
            }
            "message_stop" => return Ok(true),
            "error" => {
                let e = v.get("error").cloned().unwrap_or(Value::Null);
                let kind = str_of(&e, "type");
                let message = str_of(&e, "message");
                return Err(if kind == "rate_limit_error" {
                    AgentError::RateLimited {
                        provider: ID.to_owned(),
                        retry_after_s: None,
                    }
                } else {
                    AgentError::Api {
                        provider: ID.to_owned(),
                        status: status_for_error_type(&kind),
                        message: if message.is_empty() { kind } else { message },
                    }
                });
            }
            _ => {} // ping, content_block_stop, future event types
        }
        Ok(false)
    }

    fn finish(self, terminal: bool) -> Result<CompletedTurn, AgentError> {
        if !terminal {
            return Err(protocol("stream ended before message_stop"));
        }
        let (stop_reason, detail) = match self.stop_reason.as_deref() {
            Some("end_turn") => (StopReason::EndTurn, None),
            Some("max_tokens") => (StopReason::MaxTokens, None),
            Some("refusal") => (StopReason::Refusal, self.stop_detail.clone()),
            Some(other) => (StopReason::Other, Some(other.to_owned())),
            None => (StopReason::Other, None),
        };
        let text: String = self
            .blocks
            .values()
            .filter_map(|b| match b {
                Block::Text(t) => Some(t.as_str()),
                _ => None,
            })
            .collect();
        Ok(CompletedTurn {
            message: ChatMessage {
                role: ChatRole::Assistant,
                text,
                native: Some(self.native()),
                at: now_ms(),
            },
            usage: self.usage,
            stop_reason,
            detail,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapter::SystemBlock;
    use crate::testkit::{Reply, drain, serve};
    use std::time::Duration;

    fn user(text: &str) -> ChatMessage {
        ChatMessage {
            role: ChatRole::User,
            text: text.into(),
            native: None,
            at: 1,
        }
    }

    fn req(model: &str) -> PreparedRequest {
        PreparedRequest {
            model: model.into(),
            system: vec![
                SystemBlock {
                    text: "rules".into(),
                    cache: false,
                },
                SystemBlock {
                    text: "ctx".into(),
                    cache: true,
                },
            ],
            messages: vec![user("hi")],
            max_tokens: 0,
            effort: None,
        }
    }

    const RECORDED: &str = "event: message_start\n\
data: {\"type\":\"message_start\",\"message\":{\"id\":\"msg_1\",\"type\":\"message\",\"role\":\"assistant\",\"model\":\"claude-opus-5-5\",\"content\":[],\"stop_reason\":null,\"usage\":{\"input_tokens\":12,\"cache_creation_input_tokens\":2000,\"cache_read_input_tokens\":300,\"output_tokens\":1}}}\n\n\
event: ping\ndata: {\"type\":\"ping\"}\n\n\
event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"thinking\",\"thinking\":\"\",\"signature\":\"\"}}\n\n\
event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"Let me think.\"}}\n\n\
event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"signature_delta\",\"signature\":\"EqQBsig==\"}}\n\n\
event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":0}\n\n\
event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":1,\"content_block\":{\"type\":\"fallback\",\"from\":{\"model\":\"x\"}}}\n\n\
event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":1}\n\n\
event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":2,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n\
: keep-alive comment\n\n\
event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":2,\"delta\":{\"type\":\"text_delta\",\"text\":\"Hello \u{1F30D}\"}}\n\n\
event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":2,\"delta\":{\"type\":\"text_delta\",\"text\":\" world\"}}\n\n\
event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":2}\n\n\
event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\",\"stop_details\":null},\"usage\":{\"output_tokens\":42}}\n\n\
event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n";

    #[test]
    fn body_shape_caching_and_no_sampling_params() {
        let b: Value = serde_json::from_str(&request_body(&req("claude-opus-5-5")).expect("body"))
            .expect("json");
        assert_eq!(b["max_tokens"], 64_000);
        assert_eq!(b["stream"], true);
        assert_eq!(
            b["thinking"],
            serde_json::json!({"type":"adaptive","display":"summarized"})
        );
        assert_eq!(b["output_config"]["effort"], "high");
        assert_eq!(b["fallbacks"], "default");
        assert!(b["system"][0].get("cache_control").is_none());
        assert_eq!(b["system"][1]["cache_control"]["type"], "ephemeral");
        assert_eq!(
            b["messages"][0],
            serde_json::json!({"role":"user","content":"hi"})
        );
        for banned in ["temperature", "top_p", "top_k"] {
            assert!(b.get(banned).is_none());
        }
        let mut r = req("claude-haiku-5-5");
        r.max_tokens = 1000;
        r.effort = Some("low".into());
        let b: Value = serde_json::from_str(&request_body(&r).expect("body")).expect("json");
        assert!(b.get("fallbacks").is_none());
        assert_eq!(
            (
                b["max_tokens"].as_u64(),
                b["output_config"]["effort"].as_str()
            ),
            (Some(1000), Some("low"))
        );
    }

    #[test]
    fn at_most_four_breakpoints_on_the_last_runs() {
        let mut r = req("claude-opus-5");
        r.system = (0..12)
            .map(|i| SystemBlock {
                text: format!("b{i}"),
                cache: i % 2 == 0,
            })
            .chain([SystemBlock {
                text: String::new(),
                cache: true,
            }])
            .collect();
        let b: Value = serde_json::from_str(&request_body(&r).expect("body")).expect("json");
        let sys = b["system"].as_array().expect("arr");
        assert_eq!(sys.len(), 12, "empty block dropped");
        let marked: Vec<usize> = (0..sys.len())
            .filter(|&i| sys[i].get("cache_control").is_some())
            .collect();
        assert_eq!(marked, vec![4, 6, 8, 10]);
    }

    #[test]
    fn native_assistant_blocks_replay_unchanged() {
        let native =
            r#"[{"type":"thinking","thinking":"t","signature":"zz=="},{"type":"text","text":"a"}]"#;
        let mut r = req("claude-opus-5-5");
        r.messages = vec![
            user("q1"),
            ChatMessage {
                role: ChatRole::Assistant,
                text: "a".into(),
                native: Some(native.into()),
                at: 2,
            },
            ChatMessage {
                role: ChatRole::Assistant,
                text: String::new(),
                native: None,
                at: 3,
            },
            ChatMessage {
                role: ChatRole::Assistant,
                text: "plain".into(),
                native: Some("not json".into()),
                at: 4,
            },
            user("q2"),
        ];
        let body = request_body(&r).expect("body");
        assert!(body.contains(&format!(r#"{{"role":"assistant","content":{native}}}"#)));
        assert!(body.contains(r#"{"role":"assistant","content":"plain"}"#));
        let b: Value = serde_json::from_str(&body).expect("json");
        assert_eq!(b["messages"].as_array().map(Vec::len), Some(4));
    }

    #[test]
    fn catalogue() {
        let m = models();
        assert_eq!(m.len(), 5);
        assert_eq!(m[0].id, DEFAULT_MODEL);
        assert!(
            m.iter()
                .all(|x| x.context_tokens == Some(1_000_000) && x.price.is_some())
        );
    }

    #[tokio::test]
    async fn streams_recorded_turn() {
        let fx = serve(vec![Reply::sse(RECORDED)]).await;
        let a = Anthropic::new(
            crate::http::build_client().expect("client"),
            Secret::new("sk-test"),
        )
        .with_base_url(format!("{}/", fx.url));
        assert_eq!(a.id(), "anthropic");
        let (tx, mut rx) = mpsc::channel(64);
        let turn = a
            .stream(req("claude-opus-5-5"), tx, CancellationToken::new())
            .await
            .expect("turn");
        assert_eq!(turn.message.text, "Hello \u{1F30D} world");
        assert_eq!(turn.stop_reason, StopReason::EndTurn);
        assert_eq!(
            turn.usage,
            TokenUsage {
                input: 12,
                output: 42,
                cache_read: 300,
                cache_write: 2000,
                cost_micro_usd: 0
            }
        );
        let native: Value =
            serde_json::from_str(turn.message.native.as_deref().expect("native")).expect("json");
        assert_eq!(
            native,
            serde_json::json!([
                {"type":"thinking","thinking":"Let me think.","signature":"EqQBsig=="},
                {"type":"text","text":"Hello \u{1F30D} world"}
            ])
        );
        let evs = drain(&mut rx);
        assert!(
            matches!(evs.first(), Some(AgentEvent::Started { model }) if model == "claude-opus-5-5")
        );
        assert!(evs.contains(&AgentEvent::ThinkingDelta {
            text: "Let me think.".into()
        }));
        assert!(evs.contains(&AgentEvent::TextDelta {
            text: " world".into()
        }));
        assert!(matches!(
            evs.last(),
            Some(AgentEvent::Completed {
                stop_reason: StopReason::EndTurn,
                ..
            })
        ));
        assert_eq!(
            evs.iter()
                .filter(|e| matches!(e, AgentEvent::Usage { .. }))
                .count(),
            2
        );

        let r = &fx.captured()[0];
        assert_eq!(r.request_line, "POST /v1/messages HTTP/1.1");
        assert_eq!(r.header("x-api-key"), Some("sk-test"));
        assert_eq!(r.header("anthropic-version"), Some("2026-10-21"));
        assert_eq!(r.header("anthropic-beta"), Some(FALLBACK_BETA));
        assert_eq!(r.json()["model"], "claude-opus-5-5");
    }

    #[tokio::test]
    async fn refusal_maps_category() {
        let body = "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":5,\"output_tokens\":0}}}\n\n\
event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"refusal\",\"stop_details\":{\"type\":\"refusal\",\"category\":\"cyber\",\"explanation\":\"x\"}},\"usage\":{\"output_tokens\":3}}\n\n\
event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n";
        let fx = serve(vec![Reply::sse(body)]).await;
        let a = Anthropic::new(
            crate::http::build_client().expect("client"),
            Secret::new("k"),
        )
        .with_base_url(&fx.url);
        let (tx, _rx) = mpsc::channel(64);
        let t = a
            .stream(req("claude-haiku-5-5"), tx, CancellationToken::new())
            .await
            .expect("turn");
        assert_eq!(
            (t.stop_reason, t.detail.as_deref()),
            (StopReason::Refusal, Some("cyber"))
        );
        assert_eq!(fx.captured()[0].header("anthropic-beta"), None);
    }

    #[tokio::test]
    async fn http_errors_map() {
        let fx = serve(vec![
            Reply::status(401, &[], r#"{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#),
            Reply::status(429, &[("retry-after", "17")], "{}"),
        ])
        .await;
        let a = Anthropic::new(
            crate::http::build_client().expect("client"),
            Secret::new("k"),
        )
        .with_base_url(&fx.url);
        let (tx, mut rx) = mpsc::channel(64);
        let e = a
            .stream(req("claude-opus-5"), tx.clone(), CancellationToken::new())
            .await;
        assert_eq!(
            e,
            Err(AgentError::Api {
                provider: "anthropic".into(),
                status: 401,
                message: "invalid x-api-key".into()
            })
        );
        let evs = drain(&mut rx);
        assert!(matches!(evs.last(), Some(AgentEvent::Error { code, .. }) if code == "api"));
        let e = a
            .stream(req("claude-opus-5"), tx, CancellationToken::new())
            .await;
        assert_eq!(
            e,
            Err(AgentError::RateLimited {
                provider: "anthropic".into(),
                retry_after_s: Some(17)
            })
        );
    }

    #[tokio::test]
    async fn retries_once_on_overload_then_gives_up() {
        let overloaded_sse = "event: error\ndata: {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\",\"message\":\"Overloaded\"}}\n\n";
        let fx = serve(vec![
            Reply::status(
                529,
                &[],
                r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#,
            ),
            Reply::sse(RECORDED),
            Reply::sse(overloaded_sse),
            Reply::sse(overloaded_sse),
            Reply::Drop,
            Reply::sse(RECORDED),
        ])
        .await;
        let a = Anthropic::new(
            crate::http::build_client().expect("client"),
            Secret::new("k"),
        )
        .with_base_url(&fx.url);
        let (tx, _rx) = mpsc::channel(256);
        let ok = a
            .stream(req("claude-opus-5-5"), tx.clone(), CancellationToken::new())
            .await;
        assert!(ok.is_ok(), "{ok:?}");
        let e = a
            .stream(req("claude-opus-5-5"), tx.clone(), CancellationToken::new())
            .await;
        assert!(
            matches!(e, Err(AgentError::Api { status: 529, .. })),
            "{e:?}"
        );
        let ok = a
            .stream(req("claude-opus-5-5"), tx, CancellationToken::new())
            .await;
        assert!(ok.is_ok(), "connection drop retried: {ok:?}");
        assert_eq!(fx.captured().len(), 6);
    }

    #[tokio::test]
    async fn truncated_stream_and_bad_json_are_protocol_errors() {
        let cut = &RECORDED[..RECORDED.find("event: message_stop").expect("pos")];
        let fx = serve(vec![Reply::sse(cut), Reply::sse("data: {nope\n\n")]).await;
        let a = Anthropic::new(
            crate::http::build_client().expect("client"),
            Secret::new("k"),
        )
        .with_base_url(&fx.url);
        let (tx, _rx) = mpsc::channel(256);
        for _ in 0..2 {
            let e = a
                .stream(req("claude-opus-5-5"), tx.clone(), CancellationToken::new())
                .await;
            assert!(matches!(e, Err(AgentError::Protocol { .. })), "{e:?}");
        }
    }

    #[tokio::test]
    async fn cancel_stops_promptly() {
        let first = &RECORDED[..RECORDED.find("event: content_block_start").expect("pos")];
        let fx = serve(vec![Reply::slow(first, RECORDED, Duration::from_secs(30))]).await;
        let a = Anthropic::new(
            crate::http::build_client().expect("client"),
            Secret::new("k"),
        )
        .with_base_url(&fx.url);
        let (tx, mut rx) = mpsc::channel(64);
        let cancel = CancellationToken::new();
        let c2 = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(150)).await;
            c2.cancel();
        });
        let t0 = std::time::Instant::now();
        let e = a.stream(req("claude-opus-5-5"), tx, cancel).await;
        assert_eq!(e, Err(AgentError::Cancelled));
        assert!(t0.elapsed() < Duration::from_secs(5));
        let evs = drain(&mut rx);
        assert!(matches!(evs.last(), Some(AgentEvent::Error { code, .. }) if code == "cancelled"));
    }
}
