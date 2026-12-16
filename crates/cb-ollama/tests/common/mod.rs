//! Shared helpers of cb-ollama's integration tests: recorded streams, a raw HTTP/1.1 server that replays one body in
//! HTTP chunks of a chosen size (so chunk boundaries fall inside lines and UTF-8 sequences), and stream collectors.

#![allow(
    dead_code,
    reason = "each test binary uses a different part of the helpers"
)]

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cb_ollama::{ChatDelta, ChatStream, OllamaError};
use futures::StreamExt as _;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

/// `crates/cb-ollama/tests/data/<name>`.
pub fn recorded(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("data")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// Every item of a chat stream, in order, until it ends.
pub async fn collect(mut stream: ChatStream) -> Vec<Result<ChatDelta, OllamaError>> {
    let mut out = Vec::new();
    while let Some(item) = stream.next().await {
        out.push(item);
    }
    out
}

/// The thinking and content texts of a list of deltas, checking that thinking never follows content.
pub fn texts(items: &[Result<ChatDelta, OllamaError>]) -> (String, String) {
    let mut thinking = String::new();
    let mut content = String::new();
    for item in items {
        match item {
            Ok(ChatDelta::Thinking(t)) => {
                assert!(content.is_empty(), "thinking after content: {items:?}");
                thinking.push_str(t);
            }
            Ok(ChatDelta::Content(c)) => content.push_str(c),
            Ok(ChatDelta::Done { .. }) | Err(_) => {}
        }
    }
    (thinking, content)
}

/// What the raw server answers to every request.
#[derive(Clone, Debug)]
pub struct RawReply {
    pub status: u16,
    pub content_type: &'static str,
    pub body: Vec<u8>,
    /// HTTP chunk size (`Transfer-Encoding: chunked`); 0 = the whole body in one chunk.
    pub chunk: usize,
    /// Send the terminating zero-size chunk; false = close the connection after the last chunk (a server that died).
    pub terminate: bool,
    /// A `Content-Encoding` header (the body is sent as given).
    pub content_encoding: Option<&'static str>,
}

impl RawReply {
    pub fn ndjson(body: Vec<u8>, chunk: usize) -> Self {
        Self {
            status: 200,
            content_type: "application/x-ndjson",
            body,
            chunk,
            terminate: true,
            content_encoding: None,
        }
    }
}

/// A one-reply HTTP/1.1 server on 127.0.0.1:0 that records each request's path and body.
pub struct RawServer {
    base_url: String,
    requests: Arc<Mutex<Vec<(String, String)>>>,
    task: JoinHandle<()>,
}

impl RawServer {
    pub async fn start(reply: RawReply) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.expect("bind");
        let addr = listener.local_addr().expect("local address");
        let requests = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::clone(&requests);
        let task = tokio::spawn(async move {
            loop {
                let Ok((socket, _)) = listener.accept().await else {
                    return;
                };
                let reply = reply.clone();
                let recorded = Arc::clone(&recorded);
                tokio::spawn(async move {
                    // A client that goes away mid-reply is fine.
                    let _ = serve(socket, &reply, &recorded).await;
                });
            }
        });
        Self {
            base_url: format!("http://{addr}"),
            requests,
            task,
        }
    }

    pub fn base_url(&self) -> String {
        self.base_url.clone()
    }

    /// `(path, body)` of every request so far.
    pub fn requests(&self) -> Vec<(String, String)> {
        self.requests.lock().expect("requests lock").clone()
    }
}

impl Drop for RawServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn serve(
    mut socket: TcpStream,
    reply: &RawReply,
    recorded: &Mutex<Vec<(String, String)>>,
) -> std::io::Result<()> {
    socket.set_nodelay(true)?;
    let mut buf = Vec::new();
    let head_end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        let mut piece = [0_u8; 4096];
        let n = socket.read(&mut piece).await?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&piece[..n]);
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
    let path = head
        .split_whitespace()
        .nth(1)
        .unwrap_or_default()
        .to_owned();
    let length: usize = head
        .lines()
        .filter_map(|l| l.split_once(':'))
        .find(|(n, _)| n.trim().eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.trim().parse().ok())
        .unwrap_or(0);
    while buf.len() < head_end + length {
        let mut piece = [0_u8; 4096];
        let n = socket.read(&mut piece).await?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&piece[..n]);
    }
    let body = String::from_utf8_lossy(&buf[head_end..]).into_owned();
    recorded.lock().expect("requests lock").push((path, body));

    let encoding = reply
        .content_encoding
        .map(|e| format!("Content-Encoding: {e}\r\n"))
        .unwrap_or_default();
    let head = format!(
        "HTTP/1.1 {} Status\r\nContent-Type: {}\r\n{encoding}Transfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
        reply.status, reply.content_type
    );
    socket.write_all(head.as_bytes()).await?;
    let size = if reply.chunk == 0 {
        reply.body.len().max(1)
    } else {
        reply.chunk
    };
    for piece in reply.body.chunks(size) {
        let mut frame = format!("{:x}\r\n", piece.len()).into_bytes();
        frame.extend_from_slice(piece);
        frame.extend_from_slice(b"\r\n");
        socket.write_all(&frame).await?;
        socket.flush().await?;
    }
    if reply.terminate {
        socket.write_all(b"0\r\n\r\n").await?;
    }
    socket.flush().await?;
    socket.shutdown().await?;
    // Let the client read everything before the socket is dropped.
    tokio::time::sleep(Duration::from_millis(50)).await;
    Ok(())
}

/// Polls `check` on the real clock until it holds; returns how long that took, or `None` after `limit`.
///
/// It yields between checks instead of sleeping: a 1 ms tokio sleep can last a whole Windows timer tick (15.6 ms),
/// which would blur a 50 ms latency measurement.
pub async fn time_until(limit: Duration, mut check: impl FnMut() -> bool) -> Option<Duration> {
    let start = std::time::Instant::now();
    loop {
        if check() {
            return Some(start.elapsed());
        }
        if start.elapsed() > limit {
            return None;
        }
        tokio::task::yield_now().await;
    }
}
