//! Output decoding: UTF-8 with carry-over between reads, and the structured JSON-lines
//! parser for Claude Code (`--output-format stream-json`) and Codex (`exec --json`).
//! Unknown event types are ignored; non-JSON lines become terminal output.

use core_domain::{AgentEvent, ChatMessage, ChatRole, CliEvent, StopReason, TokenUsage};
use serde_json::Value;

/// Lossy UTF-8 decoder that keeps an incomplete trailing sequence for the next read.
#[derive(Debug, Default)]
pub struct Utf8Carry {
    pending: Vec<u8>,
}

impl Utf8Carry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Decode `bytes` (after any carried-over prefix); invalid bytes become U+FFFD.
    pub fn push(&mut self, bytes: &[u8]) -> String {
        self.pending.extend_from_slice(bytes);
        let buf = std::mem::take(&mut self.pending);
        let mut out = String::with_capacity(buf.len());
        let mut rest = buf.as_slice();
        loop {
            match std::str::from_utf8(rest) {
                Ok(s) => {
                    out.push_str(s);
                    break;
                }
                Err(e) => {
                    let (valid, tail) = rest.split_at(e.valid_up_to());
                    // `valid` was just checked by from_utf8.
                    out.push_str(std::str::from_utf8(valid).unwrap_or_default());
                    match e.error_len() {
                        Some(n) => {
                            out.push(char::REPLACEMENT_CHARACTER);
                            rest = &tail[n..];
                        }
                        None => {
                            self.pending = tail.to_vec();
                            break;
                        }
                    }
                }
            }
        }
        out
    }

    /// Flush a dangling incomplete sequence at end of stream.
    pub fn finish(&mut self) -> String {
        let rest = std::mem::take(&mut self.pending);
        String::from_utf8_lossy(&rest).into_owned()
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn u64_at(v: &Value, key: &str) -> u64 {
    v.get(key).and_then(Value::as_u64).unwrap_or(0)
}

fn str_at<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

/// Anthropic-style usage: `input_tokens` excludes cache reads/writes.
fn claude_usage(u: &Value) -> TokenUsage {
    TokenUsage {
        input: u64_at(u, "input_tokens"),
        output: u64_at(u, "output_tokens"),
        cache_read: u64_at(u, "cache_read_input_tokens"),
        cache_write: u64_at(u, "cache_creation_input_tokens"),
        cost_micro_usd: 0,
    }
}

/// OpenAI-style usage: `input_tokens` includes `cached_input_tokens`.
fn codex_usage(u: &Value) -> TokenUsage {
    let cached = u64_at(u, "cached_input_tokens");
    TokenUsage {
        input: u64_at(u, "input_tokens").saturating_sub(cached),
        output: u64_at(u, "output_tokens"),
        cache_read: cached,
        cache_write: 0,
        cost_micro_usd: 0,
    }
}

fn usd_to_micro(usd: f64) -> u64 {
    if usd.is_finite() && usd > 0.0 {
        // Saturating float-to-int cast; costs are far below u64::MAX micro-USD.
        (usd * 1_000_000.0).round() as u64
    } else {
        0
    }
}

fn stop_reason(s: &str) -> StopReason {
    match s {
        "end_turn" | "stop_sequence" | "tool_use" => StopReason::EndTurn,
        "max_tokens" => StopReason::MaxTokens,
        "refusal" => StopReason::Refusal,
        _ => StopReason::Other,
    }
}

/// Stateful converter from CLI JSON lines to [`CliEvent`]s.
#[derive(Debug, Default)]
pub struct StructuredParser {
    started: bool,
    completed: bool,
    text: String,
    usage: TokenUsage,
}

impl StructuredParser {
    pub fn new() -> Self {
        Self::default()
    }

    /// Text accumulated from all `TextDelta`s so far.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Convert one output line (without its newline).
    pub fn line(&mut self, line: &str) -> Vec<CliEvent> {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return Vec::new();
        }
        let value = match serde_json::from_str::<Value>(trimmed) {
            Ok(v @ Value::Object(_)) => v,
            _ => {
                return vec![CliEvent::Output {
                    data: format!("{line}\n"),
                }];
            }
        };
        let mut out = Vec::new();
        self.dispatch(&value, &mut out);
        out.into_iter()
            .map(|event| CliEvent::Agent { event })
            .collect()
    }

    fn start(&mut self, model: &str, out: &mut Vec<AgentEvent>) {
        if !self.started {
            self.started = true;
            out.push(AgentEvent::Started {
                model: model.to_owned(),
            });
        }
    }

    fn text_delta(&mut self, text: &str, out: &mut Vec<AgentEvent>) {
        if text.is_empty() {
            return;
        }
        // Separate consecutive assistant messages so the deltas concatenate to the
        // displayed transcript.
        let text = if self.text.is_empty() {
            text.to_owned()
        } else {
            format!("\n\n{text}")
        };
        self.text.push_str(&text);
        out.push(AgentEvent::TextDelta { text });
    }

    fn complete(
        &mut self,
        stop_reason: StopReason,
        usage: TokenUsage,
        detail: Option<String>,
        out: &mut Vec<AgentEvent>,
    ) {
        if self.completed {
            return;
        }
        self.completed = true;
        self.usage = usage;
        out.push(AgentEvent::Completed {
            stop_reason,
            message: ChatMessage {
                role: ChatRole::Assistant,
                text: self.text.clone(),
                native: None,
                at: now_ms(),
            },
            usage,
            detail,
        });
    }

    fn dispatch(&mut self, v: &Value, out: &mut Vec<AgentEvent>) {
        if let Some(msg) = v.get("msg").filter(|m| m.is_object()) {
            return self.codex_legacy(msg, out);
        }
        match str_at(v, "type").unwrap_or_default() {
            // ---- Claude Code stream-json ----
            "system" => {
                if str_at(v, "subtype") == Some("init") {
                    self.start(str_at(v, "model").unwrap_or("claude"), out);
                }
            }
            "assistant" => {
                let Some(message) = v.get("message") else {
                    return;
                };
                self.start(str_at(message, "model").unwrap_or("claude"), out);
                for block in message
                    .get("content")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    match str_at(block, "type") {
                        Some("text") => self.text_delta(str_at(block, "text").unwrap_or(""), out),
                        Some("thinking") => {
                            if let Some(t) = str_at(block, "thinking").filter(|t| !t.is_empty()) {
                                out.push(AgentEvent::ThinkingDelta { text: t.to_owned() });
                            }
                        }
                        _ => {}
                    }
                }
                if let Some(u) = message.get("usage").filter(|u| u.is_object()) {
                    out.push(AgentEvent::Usage {
                        usage: claude_usage(u),
                    });
                }
            }
            "result" => {
                let mut usage = v.get("usage").map(claude_usage).unwrap_or(self.usage);
                usage.cost_micro_usd = v
                    .get("total_cost_usd")
                    .and_then(Value::as_f64)
                    .map_or(0, usd_to_micro);
                if self.text.is_empty()
                    && let Some(r) = str_at(v, "result")
                    && v.get("is_error").and_then(Value::as_bool) != Some(true)
                {
                    self.text_delta(r, out);
                }
                let is_error = v.get("is_error").and_then(Value::as_bool) == Some(true);
                let subtype = str_at(v, "subtype").unwrap_or("success");
                let (reason, detail) = if is_error {
                    (
                        StopReason::Error,
                        Some(str_at(v, "result").unwrap_or(subtype).to_owned()),
                    )
                } else if subtype != "success" {
                    (StopReason::Other, Some(subtype.to_owned()))
                } else {
                    (
                        str_at(v, "stop_reason").map_or(StopReason::EndTurn, stop_reason),
                        None,
                    )
                };
                self.complete(reason, usage, detail, out);
            }
            // ---- Codex exec --json (thread/turn/item events) ----
            "thread.started" => self.start(str_at(v, "model").unwrap_or("codex"), out),
            "item.completed" => {
                let Some(item) = v.get("item") else { return };
                let kind = str_at(item, "type").or_else(|| str_at(item, "item_type"));
                match kind {
                    Some("agent_message" | "assistant_message") => {
                        self.start("codex", out);
                        self.text_delta(str_at(item, "text").unwrap_or(""), out);
                    }
                    Some("reasoning") => {
                        if let Some(t) = str_at(item, "text").filter(|t| !t.is_empty()) {
                            out.push(AgentEvent::ThinkingDelta { text: t.to_owned() });
                        }
                    }
                    _ => {}
                }
            }
            "turn.completed" => {
                let usage = v.get("usage").map(codex_usage).unwrap_or(self.usage);
                self.start("codex", out);
                self.complete(StopReason::EndTurn, usage, None, out);
            }
            "turn.failed" => {
                let message = v
                    .get("error")
                    .and_then(|e| str_at(e, "message"))
                    .unwrap_or("turn failed");
                out.push(AgentEvent::Error {
                    code: "turnFailed".into(),
                    message: message.to_owned(),
                });
            }
            "error" => out.push(AgentEvent::Error {
                code: "cli".into(),
                message: str_at(v, "message").unwrap_or("error").to_owned(),
            }),
            _ => {}
        }
    }

    /// Older Codex releases: `{"id":..,"msg":{"type":..}}`.
    fn codex_legacy(&mut self, msg: &Value, out: &mut Vec<AgentEvent>) {
        match str_at(msg, "type").unwrap_or_default() {
            "session_configured" => self.start(str_at(msg, "model").unwrap_or("codex"), out),
            "agent_message" => {
                self.start("codex", out);
                self.text_delta(str_at(msg, "message").unwrap_or(""), out);
            }
            "agent_reasoning" => {
                if let Some(t) = str_at(msg, "text").filter(|t| !t.is_empty()) {
                    out.push(AgentEvent::ThinkingDelta { text: t.to_owned() });
                }
            }
            "token_count" => {
                let src = msg
                    .get("info")
                    .and_then(|i| i.get("total_token_usage"))
                    .unwrap_or(msg);
                self.usage = codex_usage(src);
                out.push(AgentEvent::Usage { usage: self.usage });
            }
            "task_complete" => {
                if self.text.is_empty()
                    && let Some(t) = str_at(msg, "last_agent_message")
                {
                    self.start("codex", out);
                    self.text_delta(t, out);
                }
                let usage = self.usage;
                self.complete(StopReason::EndTurn, usage, None, out);
            }
            "error" => out.push(AgentEvent::Error {
                code: "cli".into(),
                message: str_at(msg, "message").unwrap_or("error").to_owned(),
            }),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLAUDE_FIXTURE: &str = include_str!("fixtures/claude_stream.jsonl");
    const CODEX_FIXTURE: &str = include_str!("fixtures/codex_exec.jsonl");
    const CODEX_LEGACY_FIXTURE: &str = include_str!("fixtures/codex_legacy.jsonl");

    fn run(fixture: &str) -> (Vec<AgentEvent>, Vec<String>) {
        let mut p = StructuredParser::new();
        let mut agent = Vec::new();
        let mut output = Vec::new();
        for line in fixture.lines() {
            for e in p.line(line) {
                match e {
                    CliEvent::Agent { event } => agent.push(event),
                    CliEvent::Output { data } => output.push(data),
                    CliEvent::Exited { .. } => unreachable!("parser never exits"),
                }
            }
        }
        (agent, output)
    }

    #[test]
    fn utf8_carry_handles_split_sequences() {
        let mut c = Utf8Carry::new();
        let bytes = "aé€😀".as_bytes();
        let mut out = String::new();
        for b in bytes {
            out.push_str(&c.push(std::slice::from_ref(b)));
        }
        out.push_str(&c.finish());
        assert_eq!(out, "aé€😀");
        assert_eq!(c.push(b"x\xffy"), "x\u{fffd}y");
        assert_eq!(c.push(b"\xe2\x82"), "");
        assert_eq!(c.finish(), "\u{fffd}");
        assert_eq!(c.finish(), "");
    }

    #[test]
    fn claude_stream_json_fixture() {
        let (events, output) = run(CLAUDE_FIXTURE);
        assert_eq!(output, ["npm warn: not json\n"]);
        assert_eq!(
            events[0],
            AgentEvent::Started {
                model: "claude-opus-5-5".into()
            }
        );
        let deltas: String = events
            .iter()
            .filter_map(|e| match e {
                AgentEvent::TextDelta { text } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(deltas, "Let me look.\n\nThe note says hello.");
        assert!(
            events.iter().any(
                |e| matches!(e, AgentEvent::ThinkingDelta { text } if text == "Reading notes")
            )
        );
        assert!(
            events
                .iter()
                .any(|e| matches!(e, AgentEvent::Usage { usage } if usage.cache_read == 900))
        );
        let AgentEvent::Completed {
            stop_reason,
            message,
            usage,
            detail,
        } = events.last().expect("last")
        else {
            panic!("no completion: {events:?}");
        };
        assert_eq!(*stop_reason, StopReason::EndTurn);
        assert_eq!(message.text, deltas);
        assert_eq!(message.role, ChatRole::Assistant);
        assert_eq!(*detail, None);
        assert_eq!(
            *usage,
            TokenUsage {
                input: 30,
                output: 120,
                cache_read: 1800,
                cache_write: 500,
                cost_micro_usd: 12_346,
            }
        );
    }

    #[test]
    fn claude_error_result() {
        let mut p = StructuredParser::new();
        let ev = p.line(
            r#"{"type":"result","subtype":"error_during_execution","is_error":true,"result":"boom","total_cost_usd":0.001,"usage":{"input_tokens":5,"output_tokens":0}}"#,
        );
        let [
            CliEvent::Agent {
                event:
                    AgentEvent::Completed {
                        stop_reason,
                        detail,
                        usage,
                        ..
                    },
            },
        ] = ev.as_slice()
        else {
            panic!("{ev:?}");
        };
        assert_eq!(*stop_reason, StopReason::Error);
        assert_eq!(detail.as_deref(), Some("boom"));
        assert_eq!(usage.cost_micro_usd, 1000);
        assert!(
            p.line(r#"{"type":"result"}"#).is_empty(),
            "single completion"
        );
    }

    #[test]
    fn codex_exec_fixture() {
        let (events, output) = run(CODEX_FIXTURE);
        assert!(output.is_empty());
        assert_eq!(
            events[0],
            AgentEvent::Started {
                model: "codex".into()
            }
        );
        assert!(
            events
                .iter()
                .any(|e| matches!(e, AgentEvent::ThinkingDelta { .. }))
        );
        let AgentEvent::Completed { message, usage, .. } = events.last().expect("last") else {
            panic!("{events:?}");
        };
        assert_eq!(message.text, "Ran the tests.\n\nAll 12 pass.");
        assert_eq!(
            *usage,
            TokenUsage {
                input: 315,
                output: 122,
                cache_read: 24_448,
                cache_write: 0,
                cost_micro_usd: 0
            }
        );
        let mut p = StructuredParser::new();
        let ev = p.line(r#"{"type":"turn.failed","error":{"message":"quota"}}"#);
        assert_eq!(
            ev,
            [CliEvent::Agent {
                event: AgentEvent::Error {
                    code: "turnFailed".into(),
                    message: "quota".into()
                }
            }]
        );
    }

    #[test]
    fn codex_legacy_fixture() {
        let (events, _) = run(CODEX_LEGACY_FIXTURE);
        assert_eq!(
            events[0],
            AgentEvent::Started {
                model: "gpt-5".into()
            }
        );
        assert!(events.iter().any(|e| matches!(e, AgentEvent::Usage { usage } if usage.input == 80 && usage.cache_read == 20)));
        let AgentEvent::Completed { message, usage, .. } = events.last().expect("last") else {
            panic!("{events:?}");
        };
        assert_eq!(message.text, "Hello from codex");
        assert_eq!(usage.output, 7);
    }

    #[test]
    fn unknown_and_non_object_lines() {
        let mut p = StructuredParser::new();
        assert!(p.line(r#"{"type":"mystery","x":1}"#).is_empty());
        assert!(p.line("   ").is_empty());
        assert_eq!(
            p.line("42"),
            [CliEvent::Output {
                data: "42\n".into()
            }]
        );
        assert_eq!(p.text(), "");
        assert_eq!(usd_to_micro(f64::NAN), 0);
        assert_eq!(stop_reason("max_tokens"), StopReason::MaxTokens);
        assert_eq!(stop_reason("refusal"), StopReason::Refusal);
        assert_eq!(stop_reason("weird"), StopReason::Other);
    }
}
