//! OpenAI-style `POST {base}/chat/completions` streaming: OpenAI, DeepSeek and any
//! compatible endpoint (Ollama, vLLM, OpenRouter, ...).

use core_domain::{AgentEvent, ChatMessage, ChatRole, StopReason, TokenUsage};
use serde::Serialize;
use serde_json::Value;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::adapter::{AgentAdapter, AgentError, CompletedTurn, PreparedRequest};
use crate::http::{Decoder, now_ms, run_sse};
use crate::keystore::Secret;
use crate::sse::SseEvent;

pub const OPENAI_ID: &str = "openai";
pub const OPENAI_BASE_URL: &str = "https://api.openai.com/v1";
pub const OPENAI_MODELS: &[&str] = &["gpt-5", "gpt-5-mini"];
pub const DEEPSEEK_ID: &str = "deepseek";
pub const DEEPSEEK_BASE_URL: &str = "https://api.deepseek.com/v1";
pub const DEEPSEEK_MODELS: &[&str] = &["deepseek-chat", "deepseek-reasoner"];

#[derive(Debug, Clone)]
pub struct OpenAiCompat {
    id: String,
    client: reqwest::Client,
    base_url: String,
    api_key: Option<Secret>,
}

impl OpenAiCompat {
    /// Any compatible endpoint; `id` is the provider id (`compat:<name>`), the key is
    /// optional for local servers.
    pub fn new(
        id: impl Into<String>,
        client: reqwest::Client,
        base_url: impl Into<String>,
        api_key: Option<Secret>,
    ) -> Self {
        Self {
            id: id.into(),
            client,
            base_url: base_url.into().trim_end_matches('/').to_owned(),
            api_key,
        }
    }

    pub fn openai(client: reqwest::Client, api_key: Secret) -> Self {
        Self::new(OPENAI_ID, client, OPENAI_BASE_URL, Some(api_key))
    }

    pub fn deepseek(client: reqwest::Client, api_key: Secret) -> Self {
        Self::new(DEEPSEEK_ID, client, DEEPSEEK_BASE_URL, Some(api_key))
    }

    /// Overrides the base URL (proxies, tests).
    pub fn with_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = base_url.into().trim_end_matches('/').to_owned();
        self
    }
}

/// `reasoning_effort` is only understood by OpenAI reasoning models.
pub fn supports_reasoning_effort(model: &str) -> bool {
    model.starts_with('o') || model.starts_with("gpt-5")
}

#[derive(Serialize)]
struct Msg<'a> {
    role: &'static str,
    content: &'a str,
}

#[derive(Serialize)]
struct StreamOptions {
    include_usage: bool,
}

#[derive(Serialize)]
struct Body<'a> {
    model: &'a str,
    stream: bool,
    stream_options: StreamOptions,
    messages: Vec<Msg<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reasoning_effort: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_completion_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_tokens: Option<u32>,
}

/// JSON body for `chat/completions`. `max_tokens == 0` leaves the provider default.
pub fn request_body(provider_id: &str, req: &PreparedRequest) -> Result<String, AgentError> {
    let system = req
        .system
        .iter()
        .map(|b| b.text.as_str())
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n");
    let mut messages = Vec::with_capacity(req.messages.len() + 1);
    if !system.is_empty() {
        messages.push(Msg {
            role: "system",
            content: &system,
        });
    }
    for m in &req.messages {
        match m.role {
            ChatRole::User => messages.push(Msg {
                role: "user",
                content: &m.text,
            }),
            ChatRole::Assistant if !m.text.is_empty() => messages.push(Msg {
                role: "assistant",
                content: &m.text,
            }),
            ChatRole::Assistant => {}
        }
    }
    let limit = (req.max_tokens > 0).then_some(req.max_tokens);
    let openai = provider_id == OPENAI_ID;
    let body = Body {
        model: &req.model,
        stream: true,
        stream_options: StreamOptions {
            include_usage: true,
        },
        messages,
        reasoning_effort: req
            .effort
            .as_deref()
            .filter(|_| supports_reasoning_effort(&req.model)),
        max_completion_tokens: limit.filter(|_| openai),
        max_tokens: limit.filter(|_| !openai),
    };
    serde_json::to_string(&body).map_err(|e| AgentError::Protocol {
        provider: provider_id.to_owned(),
        message: e.to_string(),
    })
}

#[async_trait::async_trait]
impl AgentAdapter for OpenAiCompat {
    fn id(&self) -> &str {
        &self.id
    }

    async fn stream(
        &self,
        request: PreparedRequest,
        events: mpsc::Sender<AgentEvent>,
        cancel: CancellationToken,
    ) -> Result<CompletedTurn, AgentError> {
        let body = request_body(&self.id, &request)?;
        let url = format!("{}/chat/completions", self.base_url);
        let make = || {
            let mut rb = self
                .client
                .post(&url)
                .header("content-type", "application/json")
                .header("accept", "text/event-stream");
            if let Some(k) = &self.api_key {
                rb = rb.bearer_auth(k.expose());
            }
            rb.body(body.clone())
        };
        let id = self.id.clone();
        run_sse(
            &self.id,
            &request.model,
            make,
            || ChatStream::new(&id),
            &events,
            &cancel,
        )
        .await
    }
}

#[derive(Debug)]
struct ChatStream {
    provider: String,
    text: String,
    finish: Option<String>,
    usage: TokenUsage,
}

impl ChatStream {
    fn new(provider: &str) -> Self {
        Self {
            provider: provider.to_owned(),
            text: String::new(),
            finish: None,
            usage: TokenUsage::default(),
        }
    }
}

fn n(v: Option<&Value>) -> u64 {
    v.and_then(Value::as_u64).unwrap_or(0)
}

/// OpenAI `usage` (or DeepSeek's `prompt_cache_hit_tokens`) -> `TokenUsage`.
pub fn usage_from(u: &Value) -> TokenUsage {
    let prompt = n(u.get("prompt_tokens"));
    let cached = u
        .pointer("/prompt_tokens_details/cached_tokens")
        .and_then(Value::as_u64)
        .or_else(|| u.get("prompt_cache_hit_tokens").and_then(Value::as_u64))
        .unwrap_or(0)
        .min(prompt);
    TokenUsage {
        input: prompt - cached,
        output: n(u.get("completion_tokens")),
        cache_read: cached,
        cache_write: 0,
        cost_micro_usd: 0,
    }
}

impl Decoder for ChatStream {
    fn event(&mut self, ev: &SseEvent, out: &mut Vec<AgentEvent>) -> Result<bool, AgentError> {
        let data = ev.data.trim();
        if data == "[DONE]" {
            return Ok(true);
        }
        if data.is_empty() {
            return Ok(false);
        }
        let v: Value = serde_json::from_str(data).map_err(|e| AgentError::Protocol {
            provider: self.provider.clone(),
            message: format!("bad chunk JSON: {e}"),
        })?;
        if let Some(err) = v.get("error") {
            let status = err
                .get("code")
                .and_then(Value::as_u64)
                .and_then(|c| u16::try_from(c).ok())
                .unwrap_or(500);
            return Err(AgentError::Api {
                provider: self.provider.clone(),
                status,
                message: err
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("stream error")
                    .to_owned(),
            });
        }
        if let Some(choice) = v.pointer("/choices/0") {
            let delta = choice.get("delta");
            let field = |k: &str| delta.and_then(|d| d.get(k)).and_then(Value::as_str);
            if let Some(t) = field("reasoning_content")
                .or_else(|| field("reasoning"))
                .filter(|t| !t.is_empty())
            {
                out.push(AgentEvent::ThinkingDelta { text: t.to_owned() });
            }
            if let Some(t) = field("content").filter(|t| !t.is_empty()) {
                self.text.push_str(t);
                out.push(AgentEvent::TextDelta { text: t.to_owned() });
            }
            if let Some(r) = choice.get("finish_reason").and_then(Value::as_str) {
                self.finish = Some(r.to_owned());
            }
        }
        if let Some(u) = v.get("usage").filter(|u| u.is_object()) {
            self.usage = usage_from(u);
            out.push(AgentEvent::Usage { usage: self.usage });
        }
        Ok(false)
    }

    fn finish(self, terminal: bool) -> Result<CompletedTurn, AgentError> {
        if !terminal && self.finish.is_none() {
            return Err(AgentError::Protocol {
                provider: self.provider,
                message: "stream ended before [DONE]".into(),
            });
        }
        let (stop_reason, detail) = match self.finish.as_deref() {
            Some("stop") => (StopReason::EndTurn, None),
            Some("length") => (StopReason::MaxTokens, None),
            Some("content_filter") => (StopReason::Refusal, Some("content_filter".to_owned())),
            Some(other) => (StopReason::Other, Some(other.to_owned())),
            None => (StopReason::Other, None),
        };
        Ok(CompletedTurn {
            message: ChatMessage {
                role: ChatRole::Assistant,
                text: self.text,
                native: None,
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
            messages: vec![
                ChatMessage {
                    role: ChatRole::User,
                    text: "q1".into(),
                    native: None,
                    at: 1,
                },
                ChatMessage {
                    role: ChatRole::Assistant,
                    text: "a1".into(),
                    native: Some("[]".into()),
                    at: 2,
                },
                ChatMessage {
                    role: ChatRole::User,
                    text: "q2".into(),
                    native: None,
                    at: 3,
                },
            ],
            max_tokens: 0,
            effort: Some("high".into()),
        }
    }

    const OPENAI_SSE: &str = "data: {\"id\":\"c1\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"\"},\"finish_reason\":null}]}\r\n\r\n\
data: {\"id\":\"c1\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"Hi\"},\"finish_reason\":null}]}\r\n\r\n\
: OPENROUTER PROCESSING\r\n\r\n\
data: {\"id\":\"c1\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\" there\"},\"finish_reason\":null}]}\r\n\r\n\
data: {\"id\":\"c1\",\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"length\"}]}\r\n\r\n\
data: {\"id\":\"c1\",\"choices\":[],\"usage\":{\"prompt_tokens\":100,\"completion_tokens\":7,\"prompt_tokens_details\":{\"cached_tokens\":64}}}\r\n\r\n\
data: [DONE]\r\n\r\n";

    #[test]
    fn body_shape() {
        let b: Value = serde_json::from_str(&request_body("openai", &req("gpt-5")).expect("body"))
            .expect("json");
        assert_eq!(b["stream_options"]["include_usage"], true);
        assert_eq!(
            b["messages"],
            serde_json::json!([
                {"role":"system","content":"rules\n\nctx"},
                {"role":"user","content":"q1"},
                {"role":"assistant","content":"a1"},
                {"role":"user","content":"q2"}
            ])
        );
        assert_eq!(b["reasoning_effort"], "high");
        assert!(b.get("max_tokens").is_none() && b.get("max_completion_tokens").is_none());
        let mut r = req("deepseek-chat");
        r.max_tokens = 500;
        r.system.clear();
        let b: Value =
            serde_json::from_str(&request_body("deepseek", &r).expect("body")).expect("json");
        assert!(b.get("reasoning_effort").is_none());
        assert_eq!(b["max_tokens"], 500);
        assert_eq!(b["messages"][0]["role"], "user");
        r.model = "gpt-5-mini".into();
        let b: Value =
            serde_json::from_str(&request_body("openai", &r).expect("body")).expect("json");
        assert_eq!(b["max_completion_tokens"], 500);
        assert!(supports_reasoning_effort("o3") && !supports_reasoning_effort("gpt-4.1"));
    }

    #[test]
    fn usage_variants() {
        let o = usage_from(
            &serde_json::json!({"prompt_tokens":100,"completion_tokens":7,"prompt_tokens_details":{"cached_tokens":64}}),
        );
        assert_eq!((o.input, o.cache_read, o.output), (36, 64, 7));
        let d = usage_from(
            &serde_json::json!({"prompt_tokens":50,"completion_tokens":5,"prompt_cache_hit_tokens":40,"prompt_cache_miss_tokens":10}),
        );
        assert_eq!((d.input, d.cache_read), (10, 40));
        let bad = usage_from(&serde_json::json!({"prompt_tokens":5,"prompt_cache_hit_tokens":40}));
        assert_eq!((bad.input, bad.cache_read), (0, 5));
    }

    #[tokio::test]
    async fn streams_openai_chunks() {
        let fx = serve(vec![Reply::sse(OPENAI_SSE)]).await;
        let a = OpenAiCompat::openai(
            crate::http::build_client().expect("client"),
            Secret::new("sk-o"),
        )
        .with_base_url(&fx.url);
        assert_eq!(a.id(), "openai");
        let (tx, mut rx) = mpsc::channel(64);
        let t = a
            .stream(req("gpt-5"), tx, CancellationToken::new())
            .await
            .expect("turn");
        assert_eq!(t.message.text, "Hi there");
        assert_eq!(t.stop_reason, StopReason::MaxTokens);
        assert_eq!(
            (t.usage.input, t.usage.cache_read, t.usage.output),
            (36, 64, 7)
        );
        assert_eq!(t.message.native, None);
        let r = &fx.captured()[0];
        assert_eq!(r.request_line, "POST /chat/completions HTTP/1.1");
        assert_eq!(r.header("authorization"), Some("Bearer sk-o"));
        assert!(drain(&mut rx).contains(&AgentEvent::TextDelta {
            text: " there".into()
        }));
    }

    #[tokio::test]
    async fn local_endpoint_without_key_and_deepseek_reasoning() {
        let ds = "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"hmm\"},\"finish_reason\":null}]}\n\n\
data: {\"choices\":[{\"delta\":{\"content\":\"ok\"},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":9,\"completion_tokens\":2,\"prompt_cache_hit_tokens\":4}}\n\n";
        // No [DONE]: a finish_reason before EOF is enough (some local servers omit it).
        let fx = serve(vec![
            Reply::sse(ds),
            Reply::sse("data: {\"error\":{\"message\":\"model not loaded\",\"code\":404}}\n\n"),
        ])
        .await;
        let a = OpenAiCompat::new(
            "compat:ollama",
            crate::http::build_client().expect("client"),
            format!("{}/", fx.url),
            None,
        );
        let (tx, mut rx) = mpsc::channel(64);
        let t = a
            .stream(req("llama3"), tx.clone(), CancellationToken::new())
            .await
            .expect("turn");
        assert_eq!(
            (t.message.text.as_str(), t.stop_reason),
            ("ok", StopReason::EndTurn)
        );
        assert_eq!((t.usage.input, t.usage.cache_read), (5, 4));
        assert!(drain(&mut rx).contains(&AgentEvent::ThinkingDelta { text: "hmm".into() }));
        assert_eq!(fx.captured()[0].header("authorization"), None);
        let e = a.stream(req("llama3"), tx, CancellationToken::new()).await;
        assert!(
            matches!(e, Err(AgentError::Api { status: 404, ref message, .. }) if message == "model not loaded"),
            "{e:?}"
        );
    }

    #[tokio::test]
    async fn eof_without_finish_is_protocol_error() {
        let fx = serve(vec![Reply::sse(
            "data: {\"choices\":[{\"delta\":{\"content\":\"x\"}}]}\n\n",
        )])
        .await;
        let a = OpenAiCompat::deepseek(
            crate::http::build_client().expect("client"),
            Secret::new("k"),
        )
        .with_base_url(&fx.url);
        assert_eq!(a.id(), "deepseek");
        let (tx, _rx) = mpsc::channel(64);
        let e = a
            .stream(req("deepseek-chat"), tx, CancellationToken::new())
            .await;
        assert!(matches!(e, Err(AgentError::Protocol { .. })), "{e:?}");
    }
}
