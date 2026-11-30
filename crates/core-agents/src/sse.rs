//! Incremental Server-Sent Events parser (WHATWG `text/event-stream` framing).
//!
//! Bytes are buffered per line, so chunk boundaries may fall anywhere (inside a line,
//! between `\r` and `\n`, inside a multi-byte UTF-8 character).

/// One dispatched event. `data` lines are joined with `\n`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseEvent {
    pub event: Option<String>,
    pub data: String,
}

#[derive(Debug, Default)]
pub struct SseParser {
    line: Vec<u8>,
    pending_cr: bool,
    first_line: bool,
    event: Option<String>,
    data: String,
    has_data: bool,
}

impl SseParser {
    pub fn new() -> Self {
        Self {
            first_line: true,
            ..Self::default()
        }
    }

    /// Feeds a chunk and returns every event completed by it.
    pub fn push(&mut self, chunk: &[u8]) -> Vec<SseEvent> {
        let mut out = Vec::new();
        for &b in chunk {
            match b {
                b'\n' if self.pending_cr => self.pending_cr = false,
                b'\r' | b'\n' => {
                    self.pending_cr = b == b'\r';
                    self.end_line(&mut out);
                }
                _ => {
                    self.pending_cr = false;
                    self.line.push(b);
                }
            }
        }
        out
    }

    /// End of stream: flushes a trailing unterminated line and a pending event.
    pub fn finish(&mut self) -> Option<SseEvent> {
        let mut out = Vec::new();
        if !self.line.is_empty() {
            self.end_line(&mut out);
        }
        self.dispatch(&mut out);
        out.pop()
    }

    fn end_line(&mut self, out: &mut Vec<SseEvent>) {
        let raw = std::mem::take(&mut self.line);
        let mut line = String::from_utf8_lossy(&raw).into_owned();
        if self.first_line {
            self.first_line = false;
            if let Some(rest) = line.strip_prefix('\u{FEFF}') {
                line = rest.to_owned();
            }
        }
        if line.is_empty() {
            self.dispatch(out);
            return;
        }
        if line.starts_with(':') {
            return; // comment / keep-alive
        }
        let (field, value) = match line.split_once(':') {
            Some((f, v)) => (f, v.strip_prefix(' ').unwrap_or(v)),
            None => (line.as_str(), ""),
        };
        match field {
            "event" => self.event = Some(value.to_owned()),
            "data" => {
                if self.has_data {
                    self.data.push('\n');
                }
                self.data.push_str(value);
                self.has_data = true;
            }
            _ => {} // id, retry and unknown fields are irrelevant here
        }
    }

    fn dispatch(&mut self, out: &mut Vec<SseEvent>) {
        let event = self.event.take();
        if self.has_data {
            self.has_data = false;
            out.push(SseEvent {
                event,
                data: std::mem::take(&mut self.data),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(event: Option<&str>, data: &str) -> SseEvent {
        SseEvent {
            event: event.map(str::to_owned),
            data: data.to_owned(),
        }
    }

    #[test]
    fn parses_named_events() {
        let mut p = SseParser::new();
        let out = p.push(b"event: ping\ndata: {}\n\nevent: a\ndata: 1\n\n");
        assert_eq!(out, vec![ev(Some("ping"), "{}"), ev(Some("a"), "1")]);
        assert_eq!(p.finish(), None);
    }

    #[test]
    fn every_chunk_boundary_gives_the_same_events() {
        let stream = "event: x\r\ndata: h\u{e9}llo\r\n\r\n: keep-alive\n\ndata: a\ndata: b\n\n";
        let mut whole = SseParser::new();
        let expected = whole.push(stream.as_bytes());
        assert_eq!(
            expected,
            vec![ev(Some("x"), "h\u{e9}llo"), ev(None, "a\nb")]
        );
        let bytes = stream.as_bytes();
        for split in 0..=bytes.len() {
            let mut p = SseParser::new();
            let mut got = p.push(&bytes[..split]);
            got.extend(p.push(&bytes[split..]));
            assert_eq!(got, expected, "split at {split}");
        }
        // Byte by byte.
        let mut p = SseParser::new();
        let got: Vec<_> = bytes.iter().flat_map(|b| p.push(&[*b])).collect();
        assert_eq!(got, expected);
    }

    #[test]
    fn cr_only_lines_comments_and_keepalives() {
        let mut p = SseParser::new();
        let out = p.push(b":ok\r\rdata:no-space\rdata:  two\r\r: ping\n\n");
        assert_eq!(out, vec![ev(None, "no-space\n two")]);
    }

    #[test]
    fn empty_events_are_not_dispatched_and_event_name_resets() {
        let mut p = SseParser::new();
        let out = p.push(b"event: lonely\n\ndata: x\n\n");
        assert_eq!(out, vec![ev(None, "x")]);
    }

    #[test]
    fn bom_and_unterminated_tail_flush_on_finish() {
        let mut p = SseParser::new();
        assert!(p.push(b"\xEF\xBB\xBFdata: [DONE]").is_empty());
        assert_eq!(p.finish(), Some(ev(None, "[DONE]")));
        assert_eq!(p.finish(), None);
    }

    #[test]
    fn field_without_colon_and_empty_data() {
        let mut p = SseParser::new();
        let out = p.push(b"data\n\n");
        assert_eq!(out, vec![ev(None, "")]);
    }
}
