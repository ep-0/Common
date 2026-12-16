//! Recorded Ollama streams (§12 cb-ollama): the NDJSON decoder is fed every split point, byte by byte, across UTF-8
//! boundaries and with several lines per chunk; the same streams then go through `OllamaClient` from a raw HTTP server
//! that cuts its chunked body at chosen sizes, so HTTP chunk boundaries fall inside lines and characters.

mod common;

use cb_ollama::{
    ChatDelta, ChatRequest, DoneReason, KeepAlive, LoadOptions, NdjsonDecoder, OllamaClient,
    OllamaError, PullAggregator, RawMetrics, Think, WireMessage,
};
use common::{RawReply, RawServer, collect, recorded, texts};
use futures::StreamExt as _;
use serde_json::Value;
use tokio_util::sync::CancellationToken;

const STREAMS: [&str; 4] = [
    "chat_thinking.ndjson",
    "chat_error.ndjson",
    "pull.ndjson",
    "pull_error.ndjson",
];

/// The thinking and content of `chat_thinking.ndjson`, as the model wrote them.
const THINKING: &str = "The user quotes Montaigne \u{2014} \u{201c}Que sais-je?\u{201d} caf\u{e9}, na\u{ef}ve, \u{65e5}\u{672c}\u{8a9e}, \u{1f642}.\nEscaped: \"quoted\", \u{e9}, \u{1f600}, tab\tend.";
const CONTENT: &str = "Montaigne\u{2019}s question\u{2014} \u{201c}What do I know?\u{201d} \u{1f914}\n\n\u{3a3}\u{3bf}\u{3c6}\u{3af}\u{3b1}.";

fn decode_all(chunks: &[&[u8]]) -> Vec<Result<Value, OllamaError>> {
    let mut d = NdjsonDecoder::new();
    let mut out = Vec::new();
    for c in chunks {
        out.extend(d.push(c));
    }
    d.finish().expect("a recorded stream ends with a newline");
    out
}

/// A deterministic xorshift generator for chunk sizes.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % n as u64).expect("below n")
    }
}

#[test]
fn recorded_streams_hold_multibyte_characters_to_split() {
    let chat = recorded("chat_thinking.ndjson");
    // Inside a multi-byte sequence: a continuation byte.
    let continuation = chat.iter().filter(|b| (0x80..0xC0).contains(*b)).count();
    assert!(continuation > 20, "{continuation}");
    assert!(std::str::from_utf8(&chat).is_ok());
}

#[test]
fn every_split_point_decodes_like_the_whole_stream() {
    for name in STREAMS {
        let bytes = recorded(name);
        let whole = decode_all(&[&bytes]);
        assert!(whole.len() >= 2, "{name}");
        assert!(whole.iter().all(Result::is_ok), "{name}: {whole:?}");

        for i in 0..=bytes.len() {
            let (a, b) = bytes.split_at(i);
            assert_eq!(decode_all(&[a, b]), whole, "{name} split at byte {i}");
        }
        for i in (0..=bytes.len()).step_by(7) {
            for j in (i..=bytes.len()).step_by(11) {
                let parts = [&bytes[..i], &bytes[i..j], &bytes[j..]];
                assert_eq!(decode_all(&parts), whole, "{name} split at {i} and {j}");
            }
        }

        let byte_by_byte: Vec<&[u8]> = bytes.chunks(1).collect();
        assert_eq!(decode_all(&byte_by_byte), whole, "{name} byte by byte");

        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        for trial in 0..200 {
            let mut parts = Vec::new();
            let mut rest = bytes.as_slice();
            while !rest.is_empty() {
                let n = 1 + rng.below(rest.len().min(300));
                let (head, tail) = rest.split_at(n);
                parts.push(head);
                rest = tail;
            }
            assert_eq!(decode_all(&parts), whole, "{name} random chunking #{trial}");
        }
    }
}

#[test]
fn crlf_line_endings_decode_the_same() {
    for name in STREAMS {
        let bytes = recorded(name);
        let whole = decode_all(&[&bytes]);
        let crlf: Vec<u8> = bytes
            .iter()
            .flat_map(|&b| {
                if b == b'\n' {
                    vec![b'\r', b'\n']
                } else {
                    vec![b]
                }
            })
            .collect();
        for i in 0..=crlf.len() {
            let (a, b) = crlf.split_at(i);
            assert_eq!(decode_all(&[a, b]), whole, "{name} (CRLF) split at {i}");
        }
    }
}

#[test]
fn the_recorded_chat_stream_carries_the_expected_text() {
    let lines = decode_all(&[&recorded("chat_thinking.ndjson")]);
    let mut thinking = String::new();
    let mut content = String::new();
    for line in lines {
        let line = line.unwrap();
        thinking.push_str(line["message"]["thinking"].as_str().unwrap_or_default());
        content.push_str(line["message"]["content"].as_str().unwrap_or_default());
    }
    assert_eq!(thinking, THINKING);
    assert_eq!(content, CONTENT);
}

fn request() -> ChatRequest {
    let load = LoadOptions::new(16384, None, Some(8), None);
    let msgs = vec![
        WireMessage {
            role: "system".into(),
            content: "You are a thinking partner.".into(),
        },
        WireMessage {
            role: "user".into(),
            content: "Que sais-je?".into(),
        },
    ];
    ChatRequest::new("qwen3.5:9b", msgs, Think::Bool(true), &load)
        .keep_alive(KeepAlive::Duration("15m".into()))
}

fn expected_done() -> ChatDelta {
    ChatDelta::Done {
        reason: DoneReason::Stop,
        metrics: RawMetrics {
            total_duration: Some(2_095_440_800),
            load_duration: Some(5_708_100),
            prompt_eval_count: Some(16),
            prompt_eval_cached_count: Some(12),
            prompt_eval_duration: Some(334_165_000),
            eval_count: Some(120),
            eval_duration: Some(1_701_373_000),
        },
    }
}

#[tokio::test]
async fn chat_stream_decodes_the_recorded_stream_at_any_http_chunk_size() {
    for chunk in [1, 2, 3, 5, 7, 13, 64, 0] {
        let server =
            RawServer::start(RawReply::ndjson(recorded("chat_thinking.ndjson"), chunk)).await;
        let client = OllamaClient::new(&server.base_url()).unwrap();
        let stream = client
            .chat_stream(request(), CancellationToken::new())
            .await
            .unwrap();
        let items = collect(stream).await;
        let (thinking, content) = texts(&items);
        assert_eq!(thinking, THINKING, "chunk size {chunk}");
        assert_eq!(content, CONTENT, "chunk size {chunk}");
        // 4 thinking pieces, 4 content pieces, then Done; nothing after it.
        assert_eq!(items.len(), 9, "chunk size {chunk}: {items:?}");
        assert_eq!(
            items.last(),
            Some(&Ok(expected_done())),
            "chunk size {chunk}"
        );

        let reqs = server.requests();
        assert_eq!(reqs.len(), 1);
        assert_eq!(reqs[0].0, "/api/chat");
        let sent: Value = serde_json::from_str(&reqs[0].1).unwrap();
        let wire: Value =
            serde_json::from_str(&serde_json::to_string(&request()).unwrap()).unwrap();
        assert_eq!(sent, wire);
    }
}

#[tokio::test]
async fn an_error_line_under_http_200_fails_the_stream() {
    for chunk in [1, 4, 0] {
        let server = RawServer::start(RawReply::ndjson(recorded("chat_error.ndjson"), chunk)).await;
        let client = OllamaClient::new(&server.base_url()).unwrap();
        // The status was 200, so the stream starts; the error arrives as a line.
        let stream = client
            .chat_stream(request(), CancellationToken::new())
            .await
            .unwrap();
        let items = collect(stream).await;
        assert_eq!(
            items,
            vec![
                Ok(ChatDelta::Content("Partial".into())),
                Ok(ChatDelta::Content(" r\u{e9}ponse".into())),
                Err(OllamaError::StreamError(
                    "an error was encountered while running the model: unexpected EOF".into()
                )),
            ],
            "chunk size {chunk}"
        );
    }
}

#[tokio::test]
async fn eof_without_done_is_incomplete() {
    let bytes = recorded("chat_thinking.ndjson");
    let lines: Vec<&[u8]> = bytes.split_inclusive(|b| *b == b'\n').collect();
    let without_done = lines[..lines.len() - 1].concat();
    let mut cut_mid_line = without_done.clone();
    cut_mid_line.extend_from_slice(&lines[lines.len() - 1][..40]);
    let mut no_trailing_newline = bytes.clone();
    assert_eq!(no_trailing_newline.pop(), Some(b'\n'));

    for (body, terminate, want_done) in [
        // A clean end of the body after the last content line: "EOF without done".
        (without_done.clone(), true, false),
        // The body ends inside the done line.
        (cut_mid_line.clone(), true, false),
        // The server dies: no terminating chunk.
        (without_done, false, false),
        (cut_mid_line, false, false),
        // A complete done line without its newline is still the end of a complete reply.
        (no_trailing_newline, true, true),
    ] {
        for chunk in [1, 9, 0] {
            let mut reply = RawReply::ndjson(body.clone(), chunk);
            reply.terminate = terminate;
            let server = RawServer::start(reply).await;
            let client = OllamaClient::new(&server.base_url()).unwrap();
            let stream = client
                .chat_stream(request(), CancellationToken::new())
                .await
                .unwrap();
            let items = collect(stream).await;
            let (thinking, content) = texts(&items);
            assert_eq!(thinking, THINKING);
            assert_eq!(content, CONTENT);
            let last = items.last().unwrap();
            if want_done {
                assert_eq!(last, &Ok(expected_done()));
            } else {
                assert_eq!(
                    last,
                    &Err(OllamaError::Incomplete),
                    "terminate {terminate}, chunk {chunk}"
                );
                assert!(OllamaError::Incomplete.is_transient());
            }
        }
    }
}

#[tokio::test]
async fn pull_progress_from_the_recorded_stream() {
    for chunk in [1, 17, 0] {
        let server = RawServer::start(RawReply::ndjson(recorded("pull.ndjson"), chunk)).await;
        let client = OllamaClient::new(&server.base_url()).unwrap();
        let mut stream = client.pull("qwen3-embedding:0.6b", CancellationToken::new());
        let mut agg = PullAggregator::new();
        let mut statuses = Vec::new();
        let mut last = None;
        while let Some(item) = stream.next().await {
            let p = item.unwrap();
            statuses.push(p.status.clone());
            last = Some(agg.push(&p));
        }
        let last = last.unwrap();
        assert_eq!(
            statuses.first().map(String::as_str),
            Some("pulling manifest")
        );
        assert_eq!(statuses.len(), 11);
        assert!(last.done);
        assert_eq!(
            (last.completed, last.total),
            (639_150_592 + 1400, 639_150_592 + 1400)
        );
        assert_eq!(last.eta_s, Some(0));

        let reqs = server.requests();
        assert_eq!(reqs[0].0, "/api/pull");
        let sent: Value = serde_json::from_str(&reqs[0].1).unwrap();
        assert_eq!(
            sent,
            serde_json::json!({"model": "qwen3-embedding:0.6b", "stream": true})
        );
    }

    // An error line under HTTP 200 is a failure, after the lines before it. The recorded one ("pull model manifest:
    // file does not exist") says the registry has no such model: permanent, so not a transient StreamError.
    let server = RawServer::start(RawReply::ndjson(recorded("pull_error.ndjson"), 3)).await;
    let client = OllamaClient::new(&server.base_url()).unwrap();
    let items: Vec<_> = client
        .pull("nope:1b", CancellationToken::new())
        .collect()
        .await;
    assert_eq!(items.len(), 2, "{items:?}");
    assert_eq!(items[0].as_ref().unwrap().status, "pulling manifest");
    assert_eq!(items[1], Err(OllamaError::ModelNotFound("nope:1b".into())));

    // Any other error line (a registry or network failure) stays a transient StreamError.
    let body =
        b"{\"status\":\"pulling manifest\"}\n{\"error\":\"max retries exceeded: EOF\"}\n".to_vec();
    let server = RawServer::start(RawReply::ndjson(body, 5)).await;
    let client = OllamaClient::new(&server.base_url()).unwrap();
    let items: Vec<_> = client
        .pull("qwen3.5:9b", CancellationToken::new())
        .collect()
        .await;
    assert_eq!(
        items.last(),
        Some(&Err(OllamaError::StreamError(
            "max retries exceeded: EOF".into()
        )))
    );
    assert!(items.last().unwrap().as_ref().unwrap_err().is_transient());

    // A pull that ends before "success" is incomplete.
    let bytes = recorded("pull.ndjson");
    let cut = bytes[..bytes.len() - "{\"status\":\"success\"}\n".len()].to_vec();
    let server = RawServer::start(RawReply::ndjson(cut, 0)).await;
    let client = OllamaClient::new(&server.base_url()).unwrap();
    let items: Vec<_> = client
        .pull("qwen3-embedding:0.6b", CancellationToken::new())
        .collect()
        .await;
    assert_eq!(items.last(), Some(&Err(OllamaError::Incomplete)));
}

#[tokio::test]
async fn a_body_that_does_not_decompress_is_a_decode_error_not_a_broken_connection() {
    let mut reply = RawReply::ndjson(b"this is not gzip data at all, sorry".to_vec(), 0);
    reply.content_encoding = Some("gzip");
    reply.content_type = "application/json";
    let server = RawServer::start(reply.clone()).await;
    let client = OllamaClient::new(&server.base_url()).unwrap();
    let err = client.tags().await.unwrap_err();
    assert!(matches!(err, OllamaError::Decode(_)), "{err:?}");

    reply.content_type = "application/x-ndjson";
    let server = RawServer::start(reply).await;
    let client = OllamaClient::new(&server.base_url()).unwrap();
    let items = collect(
        client
            .chat_stream(request(), CancellationToken::new())
            .await
            .unwrap(),
    )
    .await;
    assert!(
        matches!(items.as_slice(), [Err(OllamaError::Decode(_))]),
        "{items:?}"
    );
}

#[tokio::test]
async fn an_http_error_status_carries_the_servers_message() {
    let mut reply = RawReply::ndjson(br#"{"error":"server busy, please try again."}"#.to_vec(), 0);
    reply.status = 503;
    reply.content_type = "application/json; charset=utf-8";
    let server = RawServer::start(reply).await;
    let client = OllamaClient::new(&server.base_url()).unwrap();
    let err = client
        .chat_stream(request(), CancellationToken::new())
        .await
        .err()
        .unwrap();
    assert_eq!(
        err,
        OllamaError::Http {
            status: 503,
            message: "server busy, please try again.".into()
        }
    );
    assert!(err.is_transient());
    let err = client.tags().await.unwrap_err();
    assert!(
        matches!(err, OllamaError::Http { status: 503, .. }),
        "{err:?}"
    );

    // Something other than Ollama answering 200 with HTML.
    let mut reply = RawReply::ndjson(b"<html>hello</html>".to_vec(), 0);
    reply.content_type = "text/html";
    let server = RawServer::start(reply).await;
    let client = OllamaClient::new(&server.base_url()).unwrap();
    assert!(matches!(
        client.version(std::time::Duration::from_secs(10)).await,
        Err(OllamaError::Decode(_))
    ));
}
