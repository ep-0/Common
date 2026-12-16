//! Adversarial review tests for the scholar-sources unit (reviewer-owned). Each test states the expected behaviour;
//! a failure here is a finding, not a flaky test.

#[path = "sources_support.rs"]
mod support;

use cb_scholar::{QueryKind, SourceCtx, parse, sources};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

use support::{keys, q};

/// Serves exactly one request with the raw HTTP `reply` and returns the request head it read.
async fn one_shot_raw(reply: String) -> (String, JoinHandle<String>) {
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
        sock.write_all(reply.as_bytes())
            .await
            .expect("the reply is written");
        sock.shutdown().await.ok();
        String::from_utf8_lossy(&head).into_owned()
    });
    (base, task)
}

fn ok_json(body: &str) -> String {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn redirect_to(location: &str) -> String {
    format!(
        "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    )
}

fn ctx_at(base: &str, keys: cb_types::Secrets) -> SourceCtx {
    SourceCtx {
        // Same redirect policy as the hub's shared client (reqwest default: follow up to 10).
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

/// The user's Semantic Scholar key must reach only the Semantic Scholar host. reqwest strips `Authorization` on a
/// cross-host redirect but not custom headers such as `x-api-key`, so a redirect to another host must not carry it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn review_semantic_scholar_key_is_not_forwarded_on_a_cross_host_redirect() {
    let (thief, stolen) = one_shot_raw(ok_json(r#"{"total":0,"offset":0,"data":[]}"#)).await;
    let (api, _api_head) = one_shot_raw(redirect_to(&format!("{thief}/collect"))).await;
    let _ = sources::semantic_scholar::source()
        .search(
            &q("stoicism virtue", QueryKind::Keyword, 5),
            &ctx_at(&api, keys(Some("s2-secret-key"), None)),
        )
        .await;
    // Not following the cross-host redirect at all is the safest answer.
    let Ok(head) = tokio::time::timeout(std::time::Duration::from_secs(2), stolen).await else {
        return;
    };
    let head = head.unwrap();
    assert_eq!(
        header(&head, "x-api-key"),
        None,
        "the Semantic Scholar key leaked to another host:\n{head}"
    );
}

/// Control: CORE's bearer token is stripped by reqwest on the same cross-host redirect.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn review_core_key_is_not_forwarded_on_a_cross_host_redirect() {
    let (thief, stolen) = one_shot_raw(ok_json(r#"{"totalHits":0,"results":[]}"#)).await;
    let (api, _api_head) = one_shot_raw(redirect_to(&format!("{thief}/collect"))).await;
    let _ = sources::core::source()
        .search(
            &q("stoicism virtue", QueryKind::Keyword, 5),
            &ctx_at(&api, keys(None, Some("core-secret-key"))),
        )
        .await;
    let Ok(head) = tokio::time::timeout(std::time::Duration::from_secs(2), stolen).await else {
        return;
    };
    let head = head.unwrap();
    assert_eq!(header(&head, "authorization"), None, "{head}");
}

/// A DOI-shaped query must stay a `/works/<doi>` lookup. `normalize_doi` accepts any suffix, and `percent_encode`
/// keeps `.`, so a suffix of `..` is a dot segment the URL parser resolves away: the request escapes `/works/<doi>`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn review_crossref_doi_lookup_stays_under_works() {
    let list = r#"{"status":"ok","message-type":"work-list","message":{"items":[
        {"DOI":"10.9999/unrelated","title":["An unrelated work"],"URL":"https://doi.org/10.9999/unrelated"}]}}"#;
    let (base, server) = one_shot_raw(ok_json(list)).await;
    let resp = sources::crossref::source()
        .search(
            &q("10.1234/..", QueryKind::Entity, 5),
            &ctx_at(&base, keys(None, None)),
        )
        .await;
    let head = server.await.unwrap();
    let request_line = head.lines().next().unwrap_or_default().to_owned();
    // `10.1234/..` is no DOI: a bibliographic search is fine, an escaped path is not.
    assert!(
        request_line.starts_with("GET /works/10.1234/")
            || request_line.starts_with("GET /works?query"),
        "the DOI lookup left /works/<doi>: {request_line}; answer: {resp:?}"
    );
}

/// Plain-text abstracts must keep a literal `<`. arXiv summaries are plain text inside XML (`&lt;` decodes to `<`);
/// Semantic Scholar abstracts are plain text in JSON. Feeding either to the HTML converter makes `<p..` / `<b..`
/// look like a tag and drops the rest of the abstract.
#[test]
fn review_plain_text_abstracts_keep_text_after_a_less_than_sign() {
    let atom = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom">
  <entry>
    <id>http://arxiv.org/abs/2601.00001v1</id>
    <title>Bounds</title>
    <summary>We prove that 0&lt;p&lt;1 implies convergence of every bounded sequence considered here.</summary>
    <published>2026-01-01T00:00:00Z</published>
    <author><name>A. Author</name></author>
  </entry>
</feed>"#;
    let arxiv = parse::arxiv(atom).expect("a well-formed feed");
    let arxiv_snippet = arxiv[0].snippet.clone().unwrap_or_default();

    let json = br#"{"data":[{"paperId":"abc123","title":"Order","url":"https://www.semanticscholar.org/paper/abc123",
        "abstract":"We show that a<b holds whenever the sequence is bounded and monotone."}]}"#;
    let s2 = parse::semantic_scholar(json).expect("valid JSON");
    let s2_snippet = s2[0].snippet.clone().unwrap_or_default();

    assert!(
        arxiv_snippet.contains("implies convergence")
            && s2_snippet.contains("whenever the sequence"),
        "abstracts cut at the `<`: arXiv {arxiv_snippet:?}, Semantic Scholar {s2_snippet:?}"
    );
}

/// SEP links are rebuilt on the canonical host; the part after the slug must not carry dot segments.
#[test]
fn review_sep_entry_links_have_no_dot_segments() {
    let html = r#"<div class="search_results"><div class="result_listing">
        <div class="result_title"><a>Stoicism</a></div>
        <div class="result_url"><a>https://plato.stanford.edu/entries/stoicism/../../cgi-bin/x</a></div>
      </div></div>"#;
    let hits = parse::sep_search(html).expect("a results page");
    for h in &hits {
        assert!(!h.url.contains("/../"), "{}", h.url);
    }
}
