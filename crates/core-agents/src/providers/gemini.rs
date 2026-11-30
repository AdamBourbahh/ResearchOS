//! Google Gemini `streamGenerateContent?alt=sse`. The key goes in `x-goog-api-key`,
//! never in the URL.

use core_domain::{AgentEvent, ChatMessage, ChatRole, StopReason, TokenUsage};
use serde::Serialize;
use serde_json::Value;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::adapter::{AgentAdapter, AgentError, CompletedTurn, PreparedRequest};
use crate::http::{Decoder, now_ms, run_sse};
use crate::keystore::Secret;
use crate::sse::SseEvent;

pub const ID: &str = "gemini";
pub const DEFAULT_BASE_URL: &str = "https://generativelanguage.googleapis.com/v1beta";
pub const MODELS: &[&str] = &["gemini-2.5-pro", "gemini-2.5-flash"];

#[derive(Debug, Clone)]
pub struct Gemini {
    client: reqwest::Client,
    base_url: String,
    api_key: Secret,
}

impl Gemini {
    pub fn new(client: reqwest::Client, api_key: Secret) -> Self {
        Self {
            client,
            base_url: DEFAULT_BASE_URL.to_owned(),
            api_key,
        }
    }

    pub fn with_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = base_url.into().trim_end_matches('/').to_owned();
        self
    }
}

/// Model ids are spliced into the URL path, so only a safe charset is accepted.
pub fn valid_model_id(model: &str) -> bool {
    !model.is_empty()
        && model.len() <= 128
        && model
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

#[derive(Serialize)]
struct Part<'a> {
    text: &'a str,
}

#[derive(Serialize)]
struct Content<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    role: Option<&'static str>,
    parts: Vec<Part<'a>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ThinkingConfig {
    include_thoughts: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GenerationConfig {
    thinking_config: ThinkingConfig,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_output_tokens: Option<u32>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Body<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    system_instruction: Option<Content<'a>>,
    contents: Vec<Content<'a>>,
    generation_config: GenerationConfig,
}

/// JSON body for `streamGenerateContent`.
pub fn request_body(req: &PreparedRequest) -> Result<String, AgentError> {
    let system: Vec<Part<'_>> = req
        .system
        .iter()
        .filter(|b| !b.text.is_empty())
        .map(|b| Part { text: &b.text })
        .collect();
    let contents = req
        .messages
        .iter()
        .filter(|m| !m.text.is_empty())
        .map(|m| Content {
            role: Some(match m.role {
                ChatRole::User => "user",
                ChatRole::Assistant => "model",
            }),
            parts: vec![Part { text: &m.text }],
        })
        .collect();
    let body = Body {
        system_instruction: (!system.is_empty()).then_some(Content {
            role: None,
            parts: system,
        }),
        contents,
        generation_config: GenerationConfig {
            thinking_config: ThinkingConfig {
                include_thoughts: true,
            },
            max_output_tokens: (req.max_tokens > 0).then_some(req.max_tokens),
        },
    };
    serde_json::to_string(&body).map_err(|e| AgentError::Protocol {
        provider: ID.to_owned(),
        message: e.to_string(),
    })
}

#[async_trait::async_trait]
impl AgentAdapter for Gemini {
    fn id(&self) -> &str {
        ID
    }

    async fn stream(
        &self,
        request: PreparedRequest,
        events: mpsc::Sender<AgentEvent>,
        cancel: CancellationToken,
    ) -> Result<CompletedTurn, AgentError> {
        if !valid_model_id(&request.model) {
            return Err(AgentError::Api {
                provider: ID.to_owned(),
                status: 400,
                message: format!("invalid model id {:?}", request.model),
            });
        }
        let body = request_body(&request)?;
        let url = format!(
            "{}/models/{}:streamGenerateContent?alt=sse",
            self.base_url, request.model
        );
        let make = || {
            self.client
                .post(&url)
                .header("x-goog-api-key", self.api_key.expose())
                .header("content-type", "application/json")
                .header("accept", "text/event-stream")
                .body(body.clone())
        };
        run_sse(
            ID,
            &request.model,
            make,
            GeminiStream::default,
            &events,
            &cancel,
        )
        .await
    }
}

#[derive(Debug, Default)]
struct GeminiStream {
    text: String,
    finish: Option<String>,
    usage: TokenUsage,
}

fn n(v: &Value, key: &str) -> u64 {
    v.get(key).and_then(Value::as_u64).unwrap_or(0)
}

/// `usageMetadata` -> `TokenUsage` (prompt count includes cached tokens; thoughts are output).
pub fn usage_from(m: &Value) -> TokenUsage {
    let prompt = n(m, "promptTokenCount");
    let cached = n(m, "cachedContentTokenCount").min(prompt);
    TokenUsage {
        input: prompt - cached,
        output: n(m, "candidatesTokenCount").saturating_add(n(m, "thoughtsTokenCount")),
        cache_read: cached,
        cache_write: 0,
        cost_micro_usd: 0,
    }
}

impl Decoder for GeminiStream {
    fn event(&mut self, ev: &SseEvent, out: &mut Vec<AgentEvent>) -> Result<bool, AgentError> {
        let v: Value = serde_json::from_str(&ev.data).map_err(|e| AgentError::Protocol {
            provider: ID.to_owned(),
            message: format!("bad chunk JSON: {e}"),
        })?;
        if let Some(err) = v.get("error") {
            return Err(AgentError::Api {
                provider: ID.to_owned(),
                status: err
                    .get("code")
                    .and_then(Value::as_u64)
                    .and_then(|c| u16::try_from(c).ok())
                    .unwrap_or(500),
                message: err
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("stream error")
                    .to_owned(),
            });
        }
        if let Some(reason) = v
            .pointer("/promptFeedback/blockReason")
            .and_then(Value::as_str)
        {
            self.finish = Some(format!("BLOCKED:{reason}"));
        }
        if let Some(cand) = v.pointer("/candidates/0") {
            let parts = cand
                .pointer("/content/parts")
                .and_then(Value::as_array)
                .map_or(&[][..], Vec::as_slice);
            for p in parts {
                let Some(t) = p
                    .get("text")
                    .and_then(Value::as_str)
                    .filter(|t| !t.is_empty())
                else {
                    continue;
                };
                if p.get("thought").and_then(Value::as_bool) == Some(true) {
                    out.push(AgentEvent::ThinkingDelta { text: t.to_owned() });
                } else {
                    self.text.push_str(t);
                    out.push(AgentEvent::TextDelta { text: t.to_owned() });
                }
            }
            if let Some(r) = cand.get("finishReason").and_then(Value::as_str) {
                self.finish = Some(r.to_owned());
            }
        }
        if let Some(m) = v.get("usageMetadata") {
            self.usage = usage_from(m);
            out.push(AgentEvent::Usage { usage: self.usage });
        }
        Ok(false)
    }

    fn finish(self, _terminal: bool) -> Result<CompletedTurn, AgentError> {
        let (stop_reason, detail) = match self.finish.as_deref() {
            None => {
                return Err(AgentError::Protocol {
                    provider: ID.to_owned(),
                    message: "stream ended without finishReason".into(),
                });
            }
            Some("STOP") => (StopReason::EndTurn, None),
            Some("MAX_TOKENS") => (StopReason::MaxTokens, None),
            Some(
                r @ ("SAFETY" | "RECITATION" | "BLOCKLIST" | "PROHIBITED_CONTENT" | "SPII"
                | "IMAGE_SAFETY"),
            ) => (StopReason::Refusal, Some(r.to_owned())),
            Some(r) => match r.strip_prefix("BLOCKED:") {
                Some(why) => (StopReason::Refusal, Some(why.to_owned())),
                None => (StopReason::Other, Some(r.to_owned())),
            },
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
            system: vec![SystemBlock {
                text: "be brief".into(),
                cache: true,
            }],
            messages: vec![
                ChatMessage {
                    role: ChatRole::User,
                    text: "q".into(),
                    native: None,
                    at: 1,
                },
                ChatMessage {
                    role: ChatRole::Assistant,
                    text: "a".into(),
                    native: None,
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
            effort: None,
        }
    }

    const RECORDED: &str = "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"plan\",\"thought\":true}],\"role\":\"model\"}}]}\r\n\r\n\
data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"Hello\"}],\"role\":\"model\"}}],\"usageMetadata\":{\"promptTokenCount\":20}}\r\n\r\n\
data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\" Gemini\"}],\"role\":\"model\"},\"finishReason\":\"STOP\"}],\"usageMetadata\":{\"promptTokenCount\":20,\"candidatesTokenCount\":3,\"cachedContentTokenCount\":8,\"thoughtsTokenCount\":10}}\r\n\r\n";

    #[test]
    fn body_and_model_validation() {
        let b: Value = serde_json::from_str(&request_body(&req("gemini-2.5-pro")).expect("body"))
            .expect("json");
        assert_eq!(
            b["systemInstruction"],
            serde_json::json!({"parts":[{"text":"be brief"}]})
        );
        assert_eq!(
            b["contents"][1],
            serde_json::json!({"role":"model","parts":[{"text":"a"}]})
        );
        assert_eq!(
            b["generationConfig"]["thinkingConfig"]["includeThoughts"],
            true
        );
        assert!(b["generationConfig"].get("maxOutputTokens").is_none());
        assert!(valid_model_id("gemini-2.5-flash"));
        assert!(!valid_model_id("x/../y?key=1"));
        let u = usage_from(
            &serde_json::json!({"promptTokenCount":20,"candidatesTokenCount":3,"cachedContentTokenCount":8,"thoughtsTokenCount":10}),
        );
        assert_eq!((u.input, u.cache_read, u.output), (12, 8, 13));
    }

    #[tokio::test]
    async fn streams_recorded_turn() {
        let fx = serve(vec![
            Reply::sse(RECORDED),
            Reply::sse("data: {\"promptFeedback\":{\"blockReason\":\"SAFETY\"}}\n\n"),
        ])
        .await;
        let g = Gemini::new(
            crate::http::build_client().expect("client"),
            Secret::new("g-key"),
        )
        .with_base_url(&fx.url);
        assert_eq!(g.id(), "gemini");
        let (tx, mut rx) = mpsc::channel(64);
        let t = g
            .stream(
                req("gemini-2.5-flash"),
                tx.clone(),
                CancellationToken::new(),
            )
            .await
            .expect("turn");
        assert_eq!(
            (t.message.text.as_str(), t.stop_reason),
            ("Hello Gemini", StopReason::EndTurn)
        );
        assert_eq!(
            (t.usage.input, t.usage.cache_read, t.usage.output),
            (12, 8, 13)
        );
        assert!(drain(&mut rx).contains(&AgentEvent::ThinkingDelta {
            text: "plan".into()
        }));
        let r = &fx.captured()[0];
        assert_eq!(
            r.request_line,
            "POST /models/gemini-2.5-flash:streamGenerateContent?alt=sse HTTP/1.1"
        );
        assert_eq!(r.header("x-goog-api-key"), Some("g-key"));
        assert!(!r.request_line.contains("g-key"));
        let t = g
            .stream(req("gemini-2.5-pro"), tx.clone(), CancellationToken::new())
            .await
            .expect("turn");
        assert_eq!(
            (t.stop_reason, t.detail.as_deref()),
            (StopReason::Refusal, Some("SAFETY"))
        );
        let e = g.stream(req("../x"), tx, CancellationToken::new()).await;
        assert!(matches!(e, Err(AgentError::Api { status: 400, .. })));
    }
}
