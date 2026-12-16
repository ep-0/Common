//! The user's API keys travel only in request headers (`x-api-key` for Semantic Scholar, `Authorization: Bearer` for
//! CORE), never in the URL; a key that cannot be sent as a header is treated as no key. FakeScholar records paths but
//! not headers, so these tests read the raw request from a one-shot loopback server.

#[path = "sources_support.rs"]
mod support;

use cb_scholar::{QueryKind, SourceCtx, SourceError, sources};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

use support::{keys, q};

/// Serves one request with `body` (JSON) and returns the request head it read.
async fn one_shot(body: &'static str) -> (String, JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a loopback port");
    let base = format!(
        "http://{}",
        listener.local_addr().expect("the bound address")
    );
    let task = tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.expect("one connection");
        let mut head = Vec::new();
        let mut buf = [0u8; 1024];
        while !head.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = sock.read(&mut buf).await.expect("the request");
            if n == 0 {
                break;
            }
            head.extend_from_slice(&buf[..n]);
        }
        let reply = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        sock.write_all(reply.as_bytes())
            .await
            .expect("the reply is written");
        sock.shutdown().await.ok();
        String::from_utf8_lossy(&head).into_owned()
    });
    (base, task)
}

fn ctx(base: &str, keys: cb_types::Secrets) -> SourceCtx {
    SourceCtx {
        http: reqwest::Client::new(),
        endpoints: support::endpoints_at(base),
        keys,
        user_agent: support::UA.into(),
    }
}

fn header<'h>(head: &'h str, name: &str) -> Option<&'h str> {
    head.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.trim().eq_ignore_ascii_case(name).then(|| v.trim())
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn semantic_scholar_sends_its_key_in_x_api_key() {
    let (base, server) = one_shot(r#"{"total":0,"offset":0,"data":[]}"#).await;
    let resp = sources::semantic_scholar::source()
        .search(
            &q("stoicism virtue", QueryKind::Keyword, 5),
            &ctx(&base, keys(Some("  s2-secret-key  "), None)),
        )
        .await
        .unwrap();
    assert!(resp.hits.is_empty());
    let head = server.await.unwrap();
    let request_line = head.lines().next().unwrap();
    assert!(
        request_line.starts_with("GET /paper/search?query=stoicism+virtue"),
        "{request_line}"
    );
    assert!(!request_line.contains("secret"), "{request_line}");
    assert_eq!(header(&head, "x-api-key"), Some("s2-secret-key"), "trimmed");
    assert_eq!(header(&head, "user-agent"), Some(support::UA));
    assert_eq!(header(&head, "authorization"), None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn core_sends_its_key_as_a_bearer_token() {
    let (base, server) = one_shot(r#"{"totalHits":0,"results":[]}"#).await;
    let resp = sources::core::source()
        .search(
            &q("stoicism virtue", QueryKind::Keyword, 5),
            &ctx(&base, keys(None, Some("core-secret-key"))),
        )
        .await
        .unwrap();
    assert!(resp.hits.is_empty());
    let head = server.await.unwrap();
    let request_line = head.lines().next().unwrap();
    assert!(
        request_line.starts_with("GET /search/works/?q=stoicism+virtue"),
        "{request_line}"
    );
    assert!(!request_line.contains("secret"));
    assert_eq!(
        header(&head, "authorization"),
        Some("Bearer core-secret-key")
    );
    assert_eq!(header(&head, "x-api-key"), None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_key_that_cannot_be_a_header_is_no_key() {
    // Nothing listens: a request would fail with Timeout, not Disabled.
    let ctx = |k| ctx("http://127.0.0.1:1", k);
    let query = q("stoicism virtue", QueryKind::Keyword, 5);
    assert_eq!(
        sources::semantic_scholar::source()
            .search(&query, &ctx(keys(Some("bad\nkey"), None)))
            .await
            .unwrap_err(),
        SourceError::Disabled
    );
    assert_eq!(
        sources::core::source()
            .search(&query, &ctx(keys(None, Some("bad\u{7f}key"))))
            .await
            .unwrap_err(),
        SourceError::Disabled
    );
}
