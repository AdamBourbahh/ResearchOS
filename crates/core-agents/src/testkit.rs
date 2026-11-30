//! Test-only fixture HTTP server: replays recorded SSE bodies over loopback, captures requests.

use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[derive(Debug, Clone)]
pub struct Captured {
    /// `POST /v1/messages` etc.
    pub request_line: String,
    /// Lower-cased header names.
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Captured {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    pub fn json(&self) -> serde_json::Value {
        serde_json::from_str(&self.body).expect("request body is JSON")
    }
}

#[derive(Debug, Clone)]
pub enum Reply {
    /// Status, extra headers, body chunks written with `delay` between them.
    Body {
        status: u16,
        headers: Vec<(String, String)>,
        chunks: Vec<String>,
        delay: Duration,
    },
    /// Read the request, then drop the connection without answering.
    Drop,
}

impl Reply {
    pub fn sse(body: &str) -> Self {
        Self::chunked(body, 7)
    }

    /// Splits `body` into `n`-byte chunks (on char boundaries) to exercise reassembly.
    pub fn chunked(body: &str, n: usize) -> Self {
        let mut chunks = Vec::new();
        let mut cur = String::new();
        for c in body.chars() {
            cur.push(c);
            if cur.len() >= n {
                chunks.push(std::mem::take(&mut cur));
            }
        }
        if !cur.is_empty() {
            chunks.push(cur);
        }
        Self::Body {
            status: 200,
            headers: vec![("content-type".into(), "text/event-stream".into())],
            chunks,
            delay: Duration::ZERO,
        }
    }

    pub fn status(status: u16, headers: &[(&str, &str)], body: &str) -> Self {
        Self::Body {
            status,
            headers: headers
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            chunks: vec![body.to_owned()],
            delay: Duration::ZERO,
        }
    }

    /// First chunk immediately, the rest after `delay` (for cancel / in-flight tests).
    pub fn slow(first: &str, rest: &str, delay: Duration) -> Self {
        Self::Body {
            status: 200,
            headers: vec![("content-type".into(), "text/event-stream".into())],
            chunks: vec![first.to_owned(), rest.to_owned()],
            delay,
        }
    }
}

#[derive(Debug)]
pub struct Fixture {
    pub url: String,
    pub requests: Arc<Mutex<Vec<Captured>>>,
}

impl Fixture {
    pub fn captured(&self) -> Vec<Captured> {
        self.requests.lock().clone()
    }
}

/// Serves `replies` in order, one per connection.
pub async fn serve(replies: Vec<Reply>) -> Fixture {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let url = format!("http://{}", listener.local_addr().expect("addr"));
    let requests = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&requests);
    tokio::spawn(async move {
        for reply in replies {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            let log = Arc::clone(&log);
            tokio::spawn(async move {
                let Some(req) = read_request(&mut sock).await else {
                    return;
                };
                log.lock().push(req);
                let Reply::Body {
                    status,
                    headers,
                    chunks,
                    delay,
                } = reply
                else {
                    return;
                };
                let mut head = format!("HTTP/1.1 {status} X\r\nconnection: close\r\n");
                for (k, v) in headers {
                    head.push_str(&format!("{k}: {v}\r\n"));
                }
                head.push_str("\r\n");
                if sock.write_all(head.as_bytes()).await.is_err() {
                    return;
                }
                for (i, c) in chunks.iter().enumerate() {
                    if i > 0 && !delay.is_zero() {
                        tokio::time::sleep(delay).await;
                    }
                    if sock.write_all(c.as_bytes()).await.is_err() || sock.flush().await.is_err() {
                        return;
                    }
                }
                let _ = sock.shutdown().await;
            });
        }
    });
    Fixture { url, requests }
}

async fn read_request(sock: &mut tokio::net::TcpStream) -> Option<Captured> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    let head_end = loop {
        let n = sock.read(&mut tmp).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break p + 4;
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
    let mut lines = head.split("\r\n");
    let request_line = lines.next()?.to_owned();
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_owned()))
        .collect();
    let len: usize = headers
        .iter()
        .find(|(k, _)| k == "content-length")
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(0);
    while buf.len() < head_end + len {
        let n = sock.read(&mut tmp).await.ok()?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
    }
    let body = String::from_utf8_lossy(&buf[head_end..]).into_owned();
    Some(Captured {
        request_line,
        headers,
        body,
    })
}

/// Collects every event currently buffered in the channel.
pub fn drain(
    rx: &mut tokio::sync::mpsc::Receiver<core_domain::AgentEvent>,
) -> Vec<core_domain::AgentEvent> {
    let mut v = Vec::new();
    while let Ok(e) = rx.try_recv() {
        v.push(e);
    }
    v
}
