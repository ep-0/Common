//! Adversarial review tests for cb-ollama (reviewer-owned; not part of the `ollama` unit's own suite).
//!
//! The review's findings were fixed in the `ollama` fix pass: the tests that asserted the recommended behaviour (and
//! were `#[ignore]`d while it was missing) now run by default, and the test that pinned the old eviction asserts the
//! fixed behaviour instead. The rest pin down behaviour that held up under attack.
//!
//! Nothing here talks to the user's Ollama: every server is FakeOllama or a raw TCP server on 127.0.0.1:0.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use cb_ollama::{
    ChatDelta, ChatRequest, DoneReason, EmbedRequest, KeepAlive, LoadOptions, OllamaClient,
    OllamaError, Think, WireMessage,
};
use cb_testkit::{
    EvictionKind, FakeLoaded, FakeModel, FakeOllama, OllamaScript,
    assert_no_unapproved_foreign_eviction,
};
use futures::StreamExt as _;
use serde_json::json;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio_util::sync::CancellationToken;

const NINE: &str = "qwen3.5:9b";
const FOUR: &str = "qwen3.5:4b";

fn primary() -> LoadOptions {
    LoadOptions::new(16384, None, Some(8), None)
}

fn user(text: &str) -> WireMessage {
    WireMessage {
        role: "user".into(),
        content: text.into(),
    }
}

fn chat(model: &str) -> ChatRequest {
    ChatRequest::new(model, vec![user("hi")], Think::Bool(false), &primary())
        .keep_alive(KeepAlive::Duration("15m".into()))
}

/// Reads one request head (and its Content-Length body) so the client's write completes.
async fn read_request(socket: &mut TcpStream) {
    let mut buf = Vec::new();
    let mut piece = [0_u8; 4096];
    let head_end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        let n = socket.read(&mut piece).await.unwrap_or(0);
        if n == 0 {
            return;
        }
        buf.extend_from_slice(&piece[..n]);
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_ascii_lowercase();
    let length: usize = head
        .lines()
        .find_map(|l| l.strip_prefix("content-length:"))
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(0);
    while buf.len() < head_end + length {
        let n = socket.read(&mut piece).await.unwrap_or(0);
        if n == 0 {
            return;
        }
        buf.extend_from_slice(&piece[..n]);
    }
}

fn chunk(bytes: &[u8]) -> Vec<u8> {
    let mut frame = format!("{:x}\r\n", bytes.len()).into_bytes();
    frame.extend_from_slice(bytes);
    frame.extend_from_slice(b"\r\n");
    frame
}

/// A one-connection server whose reply is written by `serve`; returns the base URL and the server task.
async fn raw_server<F, Fut>(serve: F) -> (String, tokio::task::JoinHandle<()>)
where
    F: FnOnce(TcpStream) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("bind a loopback port");
    let url = format!(
        "http://{}",
        listener.local_addr().expect("the bound address")
    );
    let task = tokio::spawn(async move {
        if let Ok((mut socket, _)) = listener.accept().await {
            read_request(&mut socket).await;
            serve(socket).await;
        }
    });
    (url, task)
}

// ---- Finding: an error status whose body never ends hangs chat_stream (no timeout on the error-body read) ----------

/// A 503 whose body starts but never finishes (a stuck proxy, or anything other than Ollama on a configured remote
/// host). The status is known as soon as the head arrives, yet `chat_stream` reads the error body to the end with no
/// limit in time or size before it reports the status, so it never returns.
#[tokio::test]
async fn review_error_status_with_a_never_ending_body_returns_promptly() {
    let (url, server) = raw_server(|mut s| async move {
        let head = "HTTP/1.1 503 Service Unavailable\r\nContent-Type: application/json\r\n\
                    Transfer-Encoding: chunked\r\n\r\n";
        let _ = s.write_all(head.as_bytes()).await;
        let _ = s.write_all(&chunk(br#"{"error":"server busy"#)).await;
        let _ = s.flush().await;
        // Never finishes the body.
        tokio::time::sleep(Duration::from_secs(120)).await;
    })
    .await;
    let c = OllamaClient::new(&url).unwrap();
    let outcome = tokio::time::timeout(
        Duration::from_secs(3),
        c.chat_stream(chat(NINE), CancellationToken::new()),
    )
    .await;
    server.abort();
    let result = outcome.expect("chat_stream hung for 3 s reading a 503 body that never ends");
    assert!(
        matches!(result, Err(OllamaError::Http { status: 503, .. })),
        "{:?}",
        result.err()
    );
}

// ---- Finding: unbounded memory from a 200 reply (embed has no timeout and no size cap) -----------------------------

/// `embed` (no timeout, only the caller's token) buffers the whole reply with `Response::bytes()`. A reply that keeps
/// coming is held in memory without limit. The server below stops at 128 MiB so the test stays safe; a sane cap (an
/// embed reply for a 64-input batch at 1024 dims is about 1.5 MB) would reject it long before.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn review_embed_rejects_an_oversized_reply_instead_of_buffering_it() {
    const LIMIT: u64 = 128 * 1024 * 1024;
    let written = Arc::new(AtomicU64::new(0));
    let counter = Arc::clone(&written);
    let (url, server) = raw_server(move |mut s| async move {
        let head = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\n\r\n";
        if s.write_all(head.as_bytes()).await.is_err() {
            return;
        }
        let mut payload = vec![b'0'; 1024 * 1024];
        payload[0] = b'{';
        let frame = chunk(&payload);
        while counter.load(Ordering::SeqCst) < LIMIT {
            if s.write_all(&frame).await.is_err() {
                return;
            }
            counter.fetch_add(payload.len() as u64, Ordering::SeqCst);
        }
        // Hold the connection open: the body never ends.
        tokio::time::sleep(Duration::from_secs(120)).await;
    })
    .await;
    let c = OllamaClient::new(&url).unwrap();
    let req = EmbedRequest::new(
        "qwen3-embedding:0.6b",
        vec!["a".into()],
        None,
        &LoadOptions::new(2048, Some(0), Some(4), None),
    )
    .keep_alive(KeepAlive::Duration("30m".into()));
    let embed = tokio::spawn(async move { c.embed(req, CancellationToken::new()).await });

    let started = std::time::Instant::now();
    while !embed.is_finished()
        && written.load(Ordering::SeqCst) < LIMIT
        && started.elapsed() < Duration::from_secs(30)
    {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let consumed = written.load(Ordering::SeqCst);
    let finished = embed.is_finished();
    embed.abort();
    server.abort();
    assert!(
        finished && consumed < LIMIT,
        "embed was still buffering after the server wrote {} MiB (finished: {finished})",
        consumed / (1024 * 1024)
    );
}

// ---- Finding: load() / chat_stream() can be turned into an unload of another client's model -----------------------

fn script() -> OllamaScript {
    let model = |name: &str, size: u64| FakeModel {
        name: name.into(),
        size,
        capabilities: vec!["completion".into(), "thinking".into()],
        thinking_values: vec![json!(false), json!(true)],
    };
    OllamaScript {
        models: vec![model(NINE, 6_600_000_000), model(FOUR, 3_324_173_934)],
        ..OllamaScript::default()
    }
}

fn foreign(name: &str) -> FakeLoaded {
    FakeLoaded {
        name: name.into(),
        size: 3_324_173_934,
        size_vram: 3_324_173_934,
        context_length: 4096,
        expires_at: None,
        foreign: true,
    }
}

/// `load(model, opts, KeepAlive::Seconds(0.0))` sends an empty-messages chat with `keep_alive: 0`, which Ollama (and
/// FakeOllama) answer by EXPIRING the runner: the method named `load` unloads whatever copy is resident, foreign or
/// not, and only then reports `Err(Decode)`. Settings validation keeps 0 out of profiles today, but nothing in
/// cb-ollama refuses it, and the xtask lifecycle guard looks only for `.unload(`.
#[tokio::test]
async fn review_load_refuses_a_zero_keep_alive_without_sending() {
    let fake = FakeOllama::start(script()).await;
    fake.set_loaded(vec![foreign(NINE)]);
    let c = OllamaClient::new(&fake.base_url()).unwrap();
    let result = c.load(NINE, &primary(), KeepAlive::Seconds(0.0)).await;
    let evictions = fake.foreign_evictions();
    let sent = fake.requests().len();
    assert!(
        sent == 0 && evictions.is_empty(),
        "load() returned {result:?} after sending {sent} request(s); foreign evictions: {evictions:?}"
    );
}

/// The same hole through the streaming API: `ChatRequest::new` accepts an empty message list and `keep_alive(0)`, so
/// `chat_stream` sends Ollama's "expire the runner" request and yields `Done { reason: Unload }`.
#[tokio::test]
async fn review_chat_stream_refuses_a_load_only_or_unload_shaped_request() {
    let fake = FakeOllama::start(script()).await;
    fake.set_loaded(vec![foreign(FOUR)]);
    let c = OllamaClient::new(&fake.base_url()).unwrap();
    let req = ChatRequest::new(FOUR, Vec::new(), Think::Bool(false), &primary())
        .keep_alive(KeepAlive::Duration("0s".into()));
    let outcome = match c.chat_stream(req, CancellationToken::new()).await {
        Ok(stream) => format!("{:?}", stream.collect::<Vec<_>>().await),
        Err(e) => format!("Err({e:?})"),
    };
    let evictions = fake.foreign_evictions();
    assert!(
        evictions.is_empty() && fake.requests().is_empty(),
        "chat_stream answered {outcome}; foreign evictions: {evictions:?}"
    );
}

/// Formerly pinned the bug (the wire unloaded the foreign copy and `assert_no_unapproved_foreign_eviction` failed).
/// Since the fix the zero keep-alive is refused before sending: the foreign copy is still resident, nothing was
/// evicted, and the invariant holds. The same holds for an unload-shaped `chat_stream`.
#[tokio::test]
async fn review_load_with_zero_keep_alive_leaves_the_foreign_model_resident() {
    let fake = FakeOllama::start(script()).await;
    fake.set_loaded(vec![foreign(NINE)]);
    let c = OllamaClient::new(&fake.base_url()).unwrap();
    let result = c.load(NINE, &primary(), KeepAlive::Seconds(0.0)).await;
    assert!(
        matches!(&result, Err(OllamaError::Decode(m)) if m.starts_with("refused before sending")),
        "{result:?}"
    );
    assert!(!result.unwrap_err().is_transient());
    let req = ChatRequest::new(NINE, vec![user("bye")], Think::Bool(false), &primary())
        .keep_alive(KeepAlive::Seconds(0.0));
    assert!(matches!(
        c.chat_stream(req, CancellationToken::new()).await,
        Err(OllamaError::Decode(_))
    ));
    let ps = c.ps().await.unwrap();
    assert_eq!(
        ps.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(),
        [NINE]
    );
    let evictions = fake.foreign_evictions();
    assert!(
        !evictions
            .iter()
            .any(|(_, _, kind)| *kind == EvictionKind::KeepAliveZero),
        "{evictions:?}"
    );
    assert_no_unapproved_foreign_eviction(&evictions, &[]);
}

// ---- Finding: URLs that parse but can never work are accepted, and then fail as "transient" forever ----------------

/// `"localhost:11434"` (a common way to type an Ollama address) parses as a URL with scheme `localhost`, so `new`
/// accepts it; every request then fails with a builder error mapped to `Connect`, which `is_transient` says to retry.
/// Nothing is sent anywhere (reqwest refuses the scheme before connecting).
#[tokio::test]
async fn review_new_rejects_a_url_without_an_http_scheme() {
    for raw in ["localhost:9", "ftp://127.0.0.1:9", "127.0.0.1.example:9"] {
        let accepted = OllamaClient::new(raw);
        if let Ok(c) = &accepted {
            let err = c.version(Duration::from_secs(10)).await.unwrap_err();
            panic!(
                "{raw:?} was accepted; version() then fails with {err:?} (transient: {})",
                err.is_transient()
            );
        }
    }
}

// ---- Held up: a stream ends at `done` even if the server keeps the connection open or sends more -------------------

#[tokio::test]
async fn review_stream_ends_at_done_even_if_the_server_stalls_or_sends_more() {
    let (url, server) = raw_server(|mut s| async move {
        let head = "HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nTransfer-Encoding: chunked\r\n\r\n";
        let _ = s.write_all(head.as_bytes()).await;
        let body = concat!(
            "{\"message\":{\"role\":\"assistant\",\"content\":\"A\"},\"done\":false}\n",
            "{\"message\":{\"role\":\"assistant\",\"content\":\"\"},\"done\":true,\"done_reason\":\"stop\",\"eval_count\":1}\n",
            "{\"message\":{\"content\":\"after done\"},\"done\":false}\n",
            "not json at all\n",
        );
        let _ = s.write_all(&chunk(body.as_bytes())).await;
        let _ = s.flush().await;
        tokio::time::sleep(Duration::from_secs(120)).await;
    })
    .await;
    let c = OllamaClient::new(&url).unwrap();
    let stream = c
        .chat_stream(chat(NINE), CancellationToken::new())
        .await
        .unwrap();
    let items = tokio::time::timeout(Duration::from_secs(3), stream.collect::<Vec<_>>())
        .await
        .expect("the stream ends at done without waiting for the body to end");
    server.abort();
    assert_eq!(items.len(), 2, "{items:?}");
    assert_eq!(items[0], Ok(ChatDelta::Content("A".into())));
    assert!(
        matches!(
            &items[1],
            Ok(ChatDelta::Done {
                reason: DoneReason::Stop,
                metrics
            }) if metrics.eval_count == Some(1)
        ),
        "{items:?}"
    );
}

/// A mid-stream line that is not JSON fails the stream with `Decode` (not transient), and nothing after it is
/// delivered; an `{"error": {..}}` object (non-string) is still an error.
#[tokio::test]
async fn review_garbage_mid_stream_is_a_decode_error_and_ends_the_stream() {
    let (url, server) = raw_server(|mut s| async move {
        let head = "HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nTransfer-Encoding: chunked\r\n\r\n";
        let _ = s.write_all(head.as_bytes()).await;
        let body = concat!(
            "{\"message\":{\"content\":\"A\"},\"done\":false}\n",
            "\u{feff}<html>oops</html>\n",
            "{\"message\":{\"content\":\"B\"},\"done\":true}\n",
        );
        let _ = s.write_all(&chunk(body.as_bytes())).await;
        let _ = s.write_all(b"0\r\n\r\n").await;
        let _ = s.flush().await;
        tokio::time::sleep(Duration::from_millis(200)).await;
    })
    .await;
    let c = OllamaClient::new(&url).unwrap();
    let items: Vec<_> = c
        .chat_stream(chat(NINE), CancellationToken::new())
        .await
        .unwrap()
        .collect()
        .await;
    server.abort();
    assert_eq!(items.len(), 2, "{items:?}");
    assert!(
        matches!(&items[1], Err(OllamaError::Decode(_))),
        "{items:?}"
    );
    assert!(!items[1].as_ref().unwrap_err().is_transient());
}
