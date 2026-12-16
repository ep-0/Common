//! A minimal HTTP/1.1 client over tokio's TcpStream for the fakes' integration tests (the crate has no HTTP client
//! dependency): one request per connection, `Content-Length` or chunked bodies, incremental NDJSON line reading, and
//! dropping a connection mid-response.

#![allow(
    dead_code,
    reason = "each test binary uses a different part of the client"
)]

use std::time::Duration;

use serde_json::Value;
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::TcpStream;

/// A response whose head has been read; the body is read on demand.
pub struct Open {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    reader: BufReader<TcpStream>,
    mode: BodyMode,
    pending: Vec<u8>,
    done: bool,
}

#[derive(Clone, Copy, Debug)]
enum BodyMode {
    Length(usize),
    Chunked,
    UntilClose,
    Empty,
}

/// A complete response.
#[derive(Debug)]
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        find_header(&self.headers, name)
    }

    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body)
            .unwrap_or_else(|e| panic!("not JSON ({e}): {}", String::from_utf8_lossy(&self.body)))
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    /// The body's NDJSON lines.
    pub fn lines(&self) -> Vec<Value> {
        self.text()
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| {
                serde_json::from_str(l).unwrap_or_else(|e| panic!("bad NDJSON line ({e}): {l}"))
            })
            .collect()
    }
}

fn find_header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

/// `http://127.0.0.1:1234/x` -> (`127.0.0.1:1234`, `/x`).
fn split_url(url: &str) -> (String, String) {
    let rest = url.strip_prefix("http://").expect("an http:// URL");
    match rest.find('/') {
        Some(i) => (rest[..i].to_owned(), rest[i..].to_owned()),
        None => (rest.to_owned(), "/".to_owned()),
    }
}

/// Sends one request and reads the response head. `Err` = the connection failed (refused, reset, closed early).
pub async fn open(method: &str, url: &str, body: Option<&Value>) -> Result<Open, String> {
    let (host, path) = split_url(url);
    let mut stream = TcpStream::connect(&host)
        .await
        .map_err(|e| format!("connect: {e}"))?;
    let payload = body.map(Value::to_string).unwrap_or_default();
    let mut head = format!(
        "{method} {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: cb-testkit-tests\r\nAccept: */*\r\n"
    );
    if body.is_some() {
        head.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            payload.len()
        ));
    }
    head.push_str("Connection: close\r\n\r\n");
    stream
        .write_all(head.as_bytes())
        .await
        .map_err(|e| format!("write: {e}"))?;
    stream
        .write_all(payload.as_bytes())
        .await
        .map_err(|e| format!("write: {e}"))?;
    let mut reader = BufReader::new(stream);
    let mut status_line = String::new();
    let n = reader
        .read_line(&mut status_line)
        .await
        .map_err(|e| format!("read: {e}"))?;
    if n == 0 {
        return Err("connection closed before a response".to_owned());
    }
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| format!("bad status line {status_line:?}"))?;
    let mut headers = Vec::new();
    loop {
        let mut line = String::new();
        reader
            .read_line(&mut line)
            .await
            .map_err(|e| format!("read: {e}"))?;
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((n, v)) = line.split_once(':') {
            headers.push((n.trim().to_owned(), v.trim().to_owned()));
        }
    }
    let mode = if method == "HEAD" || status == 204 || status == 304 {
        BodyMode::Empty
    } else if find_header(&headers, "transfer-encoding")
        .is_some_and(|v| v.eq_ignore_ascii_case("chunked"))
    {
        BodyMode::Chunked
    } else if let Some(len) = find_header(&headers, "content-length").and_then(|v| v.parse().ok()) {
        BodyMode::Length(len)
    } else {
        BodyMode::UntilClose
    };
    Ok(Open {
        status,
        headers,
        reader,
        mode,
        pending: Vec::new(),
        done: false,
    })
}

impl Open {
    pub fn header(&self, name: &str) -> Option<&str> {
        find_header(&self.headers, name)
    }

    /// The next piece of the body (`Ok(None)` at its clean end; `Err` if the connection broke mid-body).
    async fn next_piece(&mut self) -> Result<Option<Vec<u8>>, String> {
        if self.done {
            return Ok(None);
        }
        match self.mode {
            BodyMode::Empty => {
                self.done = true;
                Ok(None)
            }
            BodyMode::Length(n) => {
                let mut buf = vec![0; n];
                self.reader
                    .read_exact(&mut buf)
                    .await
                    .map_err(|e| format!("body: {e}"))?;
                self.done = true;
                Ok(Some(buf))
            }
            BodyMode::UntilClose => {
                let mut buf = Vec::new();
                self.reader
                    .read_to_end(&mut buf)
                    .await
                    .map_err(|e| format!("body: {e}"))?;
                self.done = true;
                Ok(Some(buf))
            }
            BodyMode::Chunked => {
                let mut size_line = String::new();
                let n = self
                    .reader
                    .read_line(&mut size_line)
                    .await
                    .map_err(|e| format!("chunk size: {e}"))?;
                if n == 0 {
                    return Err("connection closed mid-body".to_owned());
                }
                let hex = size_line.trim().split(';').next().unwrap_or_default();
                let size = usize::from_str_radix(hex, 16)
                    .map_err(|e| format!("chunk size {hex:?}: {e}"))?;
                if size == 0 {
                    // Trailers end with an empty line.
                    loop {
                        let mut line = String::new();
                        let n = self
                            .reader
                            .read_line(&mut line)
                            .await
                            .map_err(|e| format!("trailer: {e}"))?;
                        if n == 0 || line.trim().is_empty() {
                            break;
                        }
                    }
                    self.done = true;
                    return Ok(None);
                }
                let mut buf = vec![0; size + 2];
                self.reader
                    .read_exact(&mut buf)
                    .await
                    .map_err(|e| format!("chunk: {e}"))?;
                buf.truncate(size);
                Ok(Some(buf))
            }
        }
    }

    /// The next NDJSON line (`Ok(None)` once the body ended cleanly; `Err` if the connection broke).
    pub async fn next_line(&mut self) -> Result<Option<Value>, String> {
        loop {
            if let Some(i) = self.pending.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = self.pending.drain(..=i).collect();
                let text = String::from_utf8_lossy(&line);
                if text.trim().is_empty() {
                    continue;
                }
                return serde_json::from_str(text.trim())
                    .map(Some)
                    .map_err(|e| format!("bad NDJSON line ({e}): {text}"));
            }
            match self.next_piece().await? {
                Some(piece) => self.pending.extend_from_slice(&piece),
                None if self.pending.iter().all(u8::is_ascii_whitespace) => return Ok(None),
                None => {
                    let rest = std::mem::take(&mut self.pending);
                    let text = String::from_utf8_lossy(&rest);
                    return serde_json::from_str(text.trim())
                        .map(Some)
                        .map_err(|e| format!("bad final line ({e}): {text}"));
                }
            }
        }
    }

    /// Reads the rest of the body.
    pub async fn finish(mut self) -> Result<Response, String> {
        let mut body = std::mem::take(&mut self.pending);
        while let Some(piece) = self.next_piece().await? {
            body.extend_from_slice(&piece);
        }
        Ok(Response {
            status: self.status,
            headers: self.headers,
            body,
        })
    }
}

/// One complete request; panics if the connection fails.
pub async fn request(method: &str, url: &str, body: Option<&Value>) -> Response {
    let open = open(method, url, body)
        .await
        .unwrap_or_else(|e| panic!("{method} {url}: {e}"));
    open.finish()
        .await
        .unwrap_or_else(|e| panic!("{method} {url}: {e}"))
}

pub async fn get(url: &str) -> Response {
    request("GET", url, None).await
}

pub async fn post(url: &str, body: &Value) -> Response {
    request("POST", url, Some(body)).await
}

/// Polls `check` (on real time) until it holds or `limit` passes.
pub async fn eventually(limit: Duration, mut check: impl FnMut() -> bool) -> bool {
    let start = std::time::Instant::now();
    loop {
        if check() {
            return true;
        }
        if start.elapsed() > limit {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}
