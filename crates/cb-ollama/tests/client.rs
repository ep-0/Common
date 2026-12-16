//! `OllamaClient` against FakeOllama over real HTTP (§12 cb-ollama): every endpoint, errors before and during the
//! stream (with HTTP 200), EOF without `done`, cancellation closing the socket within 50 ms, load/unload, embeddings,
//! pulls, and the base URL every clone shares. Every test ends with the request invariants and
//! `assert_no_unapproved_foreign_eviction` (§13).

mod common;

use std::time::Duration;

use cb_ollama::{
    ChatDelta, ChatRequest, DoneReason, EmbedRequest, Expiry, KeepAlive, LoadOptions, OllamaClient,
    OllamaError, PullAggregator, SamplingOptions, Think, WireMessage,
};
use cb_testkit::{
    FakeModel, FakeOllama, OllamaScript, ScriptedReply, assert_no_unapproved_foreign_eviction,
    assert_ollama_invariants,
};
use common::{RawReply, RawServer, collect, texts, time_until};
use futures::StreamExt as _;
use serde_json::json;
use tokio_util::sync::CancellationToken;

const NINE: &str = "qwen3.5:9b";
const FOUR: &str = "qwen3.5:4b";
const EMBED: &str = "qwen3-embedding:0.6b";
const DEEP: &str = "qwen3.6:35b-a3b";

/// The cancellation budget of §12: dropping the stream or cancelling the token closes the TCP connection within it.
const CLOSE_WITHIN: Duration = Duration::from_millis(50);

fn chat_model(name: &str, size: u64) -> FakeModel {
    FakeModel {
        name: name.into(),
        size,
        capabilities: vec![
            "completion".into(),
            "vision".into(),
            "tools".into(),
            "thinking".into(),
        ],
        thinking_values: vec![json!(false), json!(true)],
    }
}

fn embed_model() -> FakeModel {
    FakeModel {
        name: EMBED.into(),
        size: 639_152_592,
        capabilities: vec!["embedding".into()],
        thinking_values: vec![],
    }
}

fn script(replies: Vec<(&str, Vec<ScriptedReply>)>) -> OllamaScript {
    OllamaScript {
        models: vec![
            chat_model(NINE, 6_600_000_000),
            chat_model(FOUR, 3_324_173_934),
            embed_model(),
        ],
        replies: replies
            .into_iter()
            .map(|(k, r)| (k.to_owned(), r))
            .collect(),
        ..OllamaScript::default()
    }
}

/// The Primary profile on the GPU (§7.3: 16384, `num_thread` 8) and its keep-alive.
fn primary() -> LoadOptions {
    LoadOptions::new(16384, None, Some(8), None)
}

fn primary_keep_alive() -> KeepAlive {
    KeepAlive::Duration("15m".into())
}

/// The CPU embedder profile (§7.4: `num_gpu` 0, `num_thread` 4).
fn embedder() -> LoadOptions {
    LoadOptions::new(8192, Some(0), Some(4), None)
}

fn embedder_keep_alive() -> KeepAlive {
    KeepAlive::Duration("30m".into())
}

fn message(role: &str, content: &str) -> WireMessage {
    WireMessage {
        role: role.into(),
        content: content.into(),
    }
}

/// A dialogue turn to the Primary; `prompt_id` selects the scripted reply.
fn turn(prompt_id: &str, think: bool) -> ChatRequest {
    ChatRequest::new(
        NINE,
        vec![
            message(
                "system",
                &format!("{prompt_id}: you are a thinking partner."),
            ),
            message(
                "user",
                "What does Montaigne mean by \u{201c}Que sais-je?\u{201d}",
            ),
        ],
        Think::Bool(think),
        &primary(),
    )
    .sampling(SamplingOptions {
        temperature: Some(0.7),
        top_p: Some(0.8),
        top_k: Some(20),
        presence_penalty: Some(1.0),
        num_predict: Some(600),
        ..SamplingOptions::default()
    })
    .keep_alive(primary_keep_alive())
}

fn client(fake: &FakeOllama) -> OllamaClient {
    OllamaClient::new(&fake.base_url()).expect("FakeOllama's URL parses")
}

/// The checks every FakeOllama test ends with.
fn finish(fake: &FakeOllama) {
    assert_ollama_invariants(&fake.requests());
    assert_no_unapproved_foreign_eviction(&fake.foreign_evictions(), &[]);
}

fn now() -> jiff::Timestamp {
    jiff::Timestamp::now()
}

/// A request body as the server parses it from the wire (`f32` options are written as their shortest decimal form,
/// "0.7", which `serde_json::to_value` would widen to 0.699999988).
fn wire(body: &impl serde::Serialize) -> serde_json::Value {
    let text = serde_json::to_string(body).expect("serializes");
    serde_json::from_str(&text).expect("parses back")
}

#[tokio::test]
async fn metadata_endpoints_decode_ollamas_replies() {
    let fake = FakeOllama::start(script(vec![])).await;
    let c = client(&fake);
    assert_eq!(c.version(Duration::from_secs(10)).await.unwrap(), "0.40.22");

    let tags = c.tags().await.unwrap();
    assert_eq!(tags.len(), 3);
    let nine = &tags[0];
    assert_eq!(nine.name, NINE);
    assert_eq!(nine.size, 6_600_000_000);
    assert_eq!(nine.digest.len(), 64);
    assert_eq!(nine.family, "qwen35");
    assert_eq!(nine.parameter_size, "9B");
    assert_eq!(nine.quantization, "Q4_K_M");
    assert!(nine.context_length.is_some_and(|n| n > 0));
    assert_eq!(nine.capabilities, chat_model(NINE, 0).capabilities);
    assert_eq!(tags[2].capabilities, vec!["embedding".to_owned()]);

    let show = c.show(NINE).await.unwrap();
    assert_eq!(show.capabilities, chat_model(NINE, 0).capabilities);
    assert_eq!(show.thinking_values, vec![json!(false), json!(true)]);
    assert_eq!(show.thinking_default, Some(json!(true)));
    assert_eq!(show.requires.as_deref(), Some("0.30.0"));
    assert_eq!(show.context_length, Some(262_144));
    assert!(show.parameters.contains("temperature"));
    let show = c.show(EMBED).await.unwrap();
    assert_eq!(show.embedding_length, Some(1024));
    assert!(show.thinking_values.is_empty());
    assert_eq!(show.thinking_default, None);

    assert_eq!(
        c.show("nope:1b").await,
        Err(OllamaError::ModelNotFound("nope:1b".into()))
    );
    assert!(c.ps().await.unwrap().is_empty());

    let reqs = fake.requests();
    let paths: Vec<&str> = reqs.iter().map(|r| r.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "/api/version",
            "/api/tags",
            "/api/show",
            "/api/show",
            "/api/show",
            "/api/ps"
        ]
    );
    assert_eq!(reqs[2].body, json!({"model": NINE}));
    finish(&fake);
}

#[tokio::test]
async fn chat_streams_thinking_then_content_then_done_with_metrics() {
    let fake = FakeOllama::start(script(vec![(
        "DIALOGUE",
        vec![ScriptedReply::WithThinking {
            thinking: "He doubts even his doubt.".into(),
            content: "That knowing begins with doubt.".into(),
        }],
    )]))
    .await;
    let c = client(&fake);

    let items = collect(
        c.chat_stream(turn("DIALOGUE", true), CancellationToken::new())
            .await
            .unwrap(),
    )
    .await;
    let (thinking, content) = texts(&items);
    assert_eq!(thinking, "He doubts even his doubt.");
    assert_eq!(content, "That knowing begins with doubt.");
    let pieces = items.len() - 1;
    let Some(Ok(ChatDelta::Done { reason, metrics })) = items.last() else {
        panic!("{items:?}");
    };
    assert_eq!(*reason, DoneReason::Stop);
    // A first load: over a second, in nanoseconds.
    assert!(
        metrics.load_duration.unwrap() > 1_000_000_000,
        "{metrics:?}"
    );
    assert_eq!(metrics.eval_count, Some(u32::try_from(pieces).unwrap()));
    assert!(metrics.prompt_eval_count.unwrap() > 0);
    assert!(metrics.total_duration.unwrap() >= metrics.load_duration.unwrap());
    assert!(metrics.eval_duration.is_some() && metrics.prompt_eval_duration.is_some());
    assert!(
        items[..pieces]
            .iter()
            .all(|i| matches!(i, Ok(ChatDelta::Thinking(_) | ChatDelta::Content(_))))
    );

    // What went over the wire is exactly the serialized request.
    let reqs = fake.requests();
    assert_eq!(reqs[0].path, "/api/chat");
    assert_eq!(reqs[0].body, wire(&turn("DIALOGUE", true)));
    assert_eq!(reqs[0].body["options"]["temperature"], json!(0.7));

    // The model is resident now: the second turn does not reload it.
    let items = collect(
        c.chat_stream(turn("DIALOGUE", true), CancellationToken::new())
            .await
            .unwrap(),
    )
    .await;
    let Some(Ok(ChatDelta::Done { metrics, .. })) = items.last() else {
        panic!("{items:?}");
    };
    assert!(metrics.load_duration.unwrap() < 100_000_000, "{metrics:?}");

    let ps = c.ps().await.unwrap();
    assert_eq!(ps.len(), 1);
    assert_eq!(ps[0].name, NINE);
    assert_eq!(ps[0].context_length, 16384);
    assert!((ps[0].vram_ratio() - 1.0).abs() < f32::EPSILON);
    match ps[0].remaining(now()) {
        Some(Expiry::In(left)) => assert!(
            left > Duration::from_secs(14 * 60) && left <= Duration::from_secs(15 * 60),
            "{left:?}"
        ),
        other => panic!("{other:?} from {:?}", ps[0].expires_at),
    }
    assert_eq!(fake.disconnects(), 0);
    finish(&fake);
}

#[tokio::test]
async fn length_ends_with_done_length() {
    let fake = FakeOllama::start(script(vec![
        (
            "CUT",
            vec![ScriptedReply::Length("a reply that ran out".into())],
        ),
        (
            "LONG",
            vec![ScriptedReply::Content("one two three four five six".into())],
        ),
    ]))
    .await;
    let c = client(&fake);
    let items = collect(
        c.chat_stream(turn("CUT", false), CancellationToken::new())
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(texts(&items).1, "a reply that ran out");
    assert!(matches!(
        items.last(),
        Some(Ok(ChatDelta::Done {
            reason: DoneReason::Length,
            ..
        }))
    ));

    // num_predict counts generated pieces: two of six, then "length".
    let req = turn("LONG", false).sampling(SamplingOptions {
        num_predict: Some(2),
        ..SamplingOptions::default()
    });
    let items = collect(c.chat_stream(req, CancellationToken::new()).await.unwrap()).await;
    assert_eq!(items.len(), 3, "{items:?}");
    assert!(matches!(
        items.last(),
        Some(Ok(ChatDelta::Done {
            reason: DoneReason::Length,
            ..
        }))
    ));
    finish(&fake);
}

#[tokio::test]
async fn an_error_line_mid_stream_under_http_200_is_a_stream_error() {
    let message = "an error was encountered while running the model";
    let fake = FakeOllama::start(script(vec![(
        "",
        vec![ScriptedReply::MidStreamError(message.into())],
    )]))
    .await;
    let c = client(&fake);
    // HTTP 200: the stream starts.
    let mut stream = c
        .chat_stream(turn("ANY", false), CancellationToken::new())
        .await
        .unwrap();
    let mut items = Vec::new();
    while let Some(item) = stream.next().await {
        items.push(item);
    }
    let (last, before) = items.split_last().unwrap();
    assert!(!before.is_empty());
    assert!(
        before
            .iter()
            .all(|i| matches!(i, Ok(ChatDelta::Content(_))))
    );
    assert_eq!(last, &Err(OllamaError::StreamError(message.into())));
    assert!(last.as_ref().unwrap_err().is_transient());
    // Nothing after the error.
    assert!(stream.next().await.is_none());
    finish(&fake);
}

#[tokio::test]
async fn eof_without_done_is_incomplete() {
    let fake = FakeOllama::start(script(vec![("", vec![ScriptedReply::DisconnectAfter(3)])])).await;
    let c = client(&fake);
    let items = collect(
        c.chat_stream(turn("ANY", false), CancellationToken::new())
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(items.len(), 4, "{items:?}");
    assert!(
        items[..3]
            .iter()
            .all(|i| matches!(i, Ok(ChatDelta::Content(_))))
    );
    assert_eq!(items[3], Err(OllamaError::Incomplete));
    finish(&fake);
}

#[tokio::test]
async fn errors_before_the_stream_are_mapped() {
    let fake = FakeOllama::start(script(vec![(
        "OVERFLOW",
        vec![ScriptedReply::ContextOverflow],
    )]))
    .await;
    let c = client(&fake);
    let overflow = c
        .chat_stream(turn("OVERFLOW", false), CancellationToken::new())
        .await
        .err()
        .unwrap();
    assert_eq!(
        overflow,
        OllamaError::ContextOverflow("the input length exceeds the context length".into())
    );
    assert!(!overflow.is_transient());

    // A prompt longer than num_ctx with truncate:false.
    let tiny = LoadOptions::new(32, Some(0), Some(8), None);
    let long = ChatRequest::new(
        FOUR,
        vec![message("user", &"word ".repeat(400))],
        Think::Bool(false),
        &tiny,
    )
    .keep_alive(KeepAlive::Duration("10m".into()));
    assert!(matches!(
        c.chat_stream(long, CancellationToken::new()).await,
        Err(OllamaError::ContextOverflow(_))
    ));

    let missing = ChatRequest::new(
        "nope:1b",
        vec![message("user", "hi")],
        Think::Bool(false),
        &primary(),
    )
    .keep_alive(primary_keep_alive());
    assert_eq!(
        c.chat_stream(missing, CancellationToken::new()).await.err(),
        Some(OllamaError::ModelNotFound("nope:1b".into()))
    );

    // Chat with an embedding model: Ollama's 400 with its message.
    let not_chat = ChatRequest::new(
        EMBED,
        vec![message("user", "hi")],
        Think::Bool(false),
        &embedder(),
    )
    .keep_alive(embedder_keep_alive());
    let err = c
        .chat_stream(not_chat, CancellationToken::new())
        .await
        .err()
        .unwrap();
    assert!(
        matches!(&err, OllamaError::Http { status: 400, message } if message.contains("does not support chat")),
        "{err:?}"
    );
    assert!(!err.is_transient());
    finish(&fake);
}

/// A slow stream (2 tokens per second) the tests below abandon after its first piece.
async fn slow_stream() -> (FakeOllama, OllamaClient) {
    let mut s = script(vec![(
        "",
        vec![ScriptedReply::Content("word ".repeat(200))],
    )]);
    s.tokens_per_s = 2.0;
    let fake = FakeOllama::start(s).await;
    let c = client(&fake);
    (fake, c)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelling_the_token_closes_the_socket_within_50_ms() {
    let (fake, c) = slow_stream().await;
    let cancel = CancellationToken::new();
    let mut stream = c
        .chat_stream(turn("ANY", false), cancel.clone())
        .await
        .unwrap();
    assert!(matches!(
        stream.next().await,
        Some(Ok(ChatDelta::Content(_)))
    ));

    // Cancel while the consumer is not polling: the reader task closes the connection by itself.
    cancel.cancel();
    let took = time_until(Duration::from_secs(1), || fake.disconnects() == 1).await;
    let took = took.expect("FakeOllama saw the connection close");
    assert!(took < CLOSE_WITHIN, "closed after {took:?}");

    assert_eq!(stream.next().await, Some(Err(OllamaError::Cancelled)));
    assert!(stream.next().await.is_none());
    assert!(!OllamaError::Cancelled.is_transient());
    finish(&fake);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dropping_the_stream_closes_the_socket_within_50_ms() {
    let (fake, c) = slow_stream().await;
    let mut stream = c
        .chat_stream(turn("ANY", false), CancellationToken::new())
        .await
        .unwrap();
    assert!(matches!(
        stream.next().await,
        Some(Ok(ChatDelta::Content(_)))
    ));

    drop(stream);
    let took = time_until(Duration::from_secs(1), || fake.disconnects() == 1).await;
    let took = took.expect("FakeOllama saw the connection close");
    assert!(took < CLOSE_WITHIN, "closed after {took:?}");
    finish(&fake);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelling_before_the_first_token_drops_the_request() {
    let fake = FakeOllama::start(script(vec![(
        "",
        vec![
            ScriptedReply::Delay(Duration::from_secs(30)),
            ScriptedReply::Content("late".into()),
        ],
    )]))
    .await;
    let c = client(&fake);
    let cancel = CancellationToken::new();
    let call = tokio::spawn({
        let (c, cancel) = (c.clone(), cancel.clone());
        async move { c.chat_stream(turn("ANY", false), cancel).await.map(|_| ()) }
    });
    assert!(
        time_until(Duration::from_secs(10), || fake.requests().len() == 1)
            .await
            .is_some()
    );

    cancel.cancel();
    let result = tokio::time::timeout(Duration::from_secs(1), call)
        .await
        .expect("chat_stream returns at once")
        .unwrap();
    assert_eq!(result, Err(OllamaError::Cancelled));
    let took = time_until(Duration::from_secs(1), || fake.disconnects() == 1).await;
    let took = took.expect("FakeOllama saw the request abandoned");
    assert!(took < CLOSE_WITHIN, "closed after {took:?}");
    finish(&fake);
}

#[tokio::test]
async fn a_cancelled_token_sends_nothing() {
    let fake = FakeOllama::start(script(vec![])).await;
    let c = client(&fake);
    let cancel = CancellationToken::new();
    cancel.cancel();
    assert_eq!(
        c.chat_stream(turn("ANY", false), cancel.clone())
            .await
            .err(),
        Some(OllamaError::Cancelled)
    );
    let embed = EmbedRequest::new(EMBED, vec!["a".into()], None, &embedder());
    assert_eq!(
        c.embed(embed, cancel.clone()).await,
        Err(OllamaError::Cancelled)
    );
    let items: Vec<_> = c.pull(NINE, cancel).collect().await;
    assert_eq!(items, vec![Err(OllamaError::Cancelled)]);
    assert!(fake.requests().is_empty());
    finish(&fake);
}

#[tokio::test]
async fn a_server_that_goes_away_mid_stream_leaves_it_incomplete() {
    let (fake, c) = slow_stream().await;
    let mut stream = c
        .chat_stream(turn("ANY", false), CancellationToken::new())
        .await
        .unwrap();
    assert!(matches!(
        stream.next().await,
        Some(Ok(ChatDelta::Content(_)))
    ));
    fake.set_available(false);
    let rest: Vec<_> = tokio::time::timeout(Duration::from_secs(5), stream.collect::<Vec<_>>())
        .await
        .expect("the stream ends when the server goes away");
    let last = rest.last().unwrap();
    assert_eq!(last, &Err(OllamaError::Incomplete));
    assert!(last.as_ref().unwrap_err().is_transient());

    // Nothing listens any more: a connection error, also transient.
    let err = c.version(Duration::from_secs(10)).await.unwrap_err();
    assert!(matches!(err, OllamaError::Connect(_)), "{err:?}");
    assert!(err.is_transient());
    finish(&fake);
}

#[tokio::test]
async fn embed_returns_one_unit_vector_per_input_in_order() {
    let fake = FakeOllama::start(script(vec![])).await;
    let c = client(&fake);
    let inputs = vec![
        "The quick brown fox".to_owned(),
        "Que sais-je?".to_owned(),
        "the QUICK brown fox!".to_owned(),
    ];
    let req = EmbedRequest::new(EMBED, inputs.clone(), Some(256), &embedder())
        .keep_alive(embedder_keep_alive());
    let vectors = c
        .embed(req.clone(), CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(vectors.len(), 3);
    for v in &vectors {
        assert_eq!(v.len(), 256);
        let norm: f32 = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        assert!((norm - 1.0).abs() < 1e-3, "{norm}");
    }
    assert_eq!(vectors[0], vectors[2], "same words, same vector");
    assert_ne!(vectors[0], vectors[1]);

    let reqs = fake.requests();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].path, "/api/embed");
    assert_eq!(reqs[0].body, wire(&req));
    assert_eq!(reqs[0].body["truncate"], true);
    assert_eq!(reqs[0].body["dimensions"], 256);
    assert_eq!(
        reqs[0].body["options"],
        json!({"num_ctx": 8192, "num_gpu": 0, "num_thread": 4})
    );
    assert_eq!(reqs[0].body["keep_alive"], "30m");

    // No inputs, no request.
    let empty =
        EmbedRequest::new(EMBED, Vec::new(), None, &embedder()).keep_alive(embedder_keep_alive());
    assert_eq!(
        c.embed(empty, CancellationToken::new()).await,
        Ok(Vec::new())
    );
    assert_eq!(fake.requests().len(), 1);

    let missing = EmbedRequest::new("nope:1b", inputs, None, &embedder());
    assert_eq!(
        c.embed(missing, CancellationToken::new()).await,
        Err(OllamaError::ModelNotFound("nope:1b".into()))
    );
    finish(&fake);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelling_an_embed_drops_the_request() {
    let mut s = script(vec![]);
    // Every request waits 30 s (GPU discovery), so the embed is still in flight when it is cancelled.
    s.gpu_discovery_delay = Duration::from_secs(30);
    let fake = FakeOllama::start(s).await;
    let c = client(&fake);
    let cancel = CancellationToken::new();
    let req = EmbedRequest::new(EMBED, vec!["a".into()], None, &embedder())
        .keep_alive(embedder_keep_alive());
    let call = tokio::spawn({
        let (c, cancel) = (c.clone(), cancel.clone());
        async move { c.embed(req, cancel).await }
    });
    assert!(
        time_until(Duration::from_secs(10), || fake.requests().len() == 1)
            .await
            .is_some()
    );
    cancel.cancel();
    let result = tokio::time::timeout(Duration::from_secs(1), call)
        .await
        .expect("embed returns at once")
        .unwrap();
    assert_eq!(result, Err(OllamaError::Cancelled));
    let took = time_until(Duration::from_secs(1), || fake.disconnects() == 1).await;
    assert!(took.is_some_and(|t| t < CLOSE_WITHIN), "{took:?}");
    finish(&fake);
}

#[tokio::test]
async fn load_then_unload_through_the_wire() {
    let fake = FakeOllama::start(script(vec![(
        "",
        vec![ScriptedReply::Content("Hi.".into())],
    )]))
    .await;
    let c = client(&fake);

    // Ollama's load reply carries no durations.
    let metrics = c
        .load(NINE, &primary(), primary_keep_alive())
        .await
        .unwrap();
    assert_eq!(metrics, cb_ollama::RawMetrics::default());
    let ps = c.ps().await.unwrap();
    assert_eq!(ps.len(), 1);
    assert_eq!((ps[0].name.as_str(), ps[0].context_length), (NINE, 16384));

    // The same options afterwards: no reload.
    let items = collect(
        c.chat_stream(turn("ANY", false), CancellationToken::new())
            .await
            .unwrap(),
    )
    .await;
    let Some(Ok(ChatDelta::Done { metrics, .. })) = items.last() else {
        panic!("{items:?}");
    };
    assert!(metrics.load_duration.unwrap() < 100_000_000, "{metrics:?}");

    c.unload(NINE, Duration::from_secs(10)).await.unwrap();
    assert!(c.ps().await.unwrap().is_empty());
    assert_eq!(
        c.unload("nope:1b", Duration::from_secs(10)).await,
        Err(OllamaError::ModelNotFound("nope:1b".into()))
    );
    // Not resident: a trivial unload.
    c.unload(FOUR, Duration::from_secs(10)).await.unwrap();

    let reqs = fake.requests();
    assert_eq!(reqs[0].path, "/api/chat");
    assert_eq!(
        reqs[0].body,
        json!({"model": NINE, "messages": [], "stream": false,
               "options": {"num_ctx": 16384, "num_thread": 8}, "keep_alive": "15m"})
    );
    let unload = reqs.iter().find(|r| r.path == "/api/generate").unwrap();
    assert_eq!(
        unload.body,
        json!({"model": NINE, "stream": false, "keep_alive": 0})
    );
    finish(&fake);
}

#[tokio::test]
async fn an_embedding_model_loads_through_an_empty_embed() {
    let fake = FakeOllama::start(script(vec![])).await;
    let c = client(&fake);
    c.load(EMBED, &embedder(), embedder_keep_alive())
        .await
        .unwrap();
    let ps = c.ps().await.unwrap();
    assert_eq!(ps.len(), 1);
    assert_eq!(
        (ps[0].name.as_str(), ps[0].context_length, ps[0].size_vram),
        (EMBED, 8192, 0)
    );

    let reqs = fake.requests();
    // The chat attempt is refused before anything loads; the empty embed carries the same options and keep-alive.
    assert_eq!(reqs[0].path, "/api/chat");
    assert_eq!(reqs[1].path, "/api/embed");
    assert_eq!(
        reqs[1].body,
        json!({"model": EMBED, "input": [], "truncate": true,
               "options": {"num_ctx": 8192, "num_gpu": 0, "num_thread": 4}, "keep_alive": "30m"})
    );
    finish(&fake);
}

#[tokio::test]
async fn deep_loads_with_draft_num_predict_zero() {
    let mut s = script(vec![]);
    s.models.push(chat_model(DEEP, 23_000_000_000));
    s.vram_bytes = 64 * 1024 * 1024 * 1024;
    let fake = FakeOllama::start(s).await;
    let c = client(&fake);
    let deep = LoadOptions::new(8192, None, None, Some(0));
    c.load(DEEP, &deep, KeepAlive::Duration("15m".into()))
        .await
        .unwrap();
    assert_eq!(
        fake.requests()[0].body["options"],
        json!({"num_ctx": 8192, "draft_num_predict": 0})
    );
    finish(&fake);
}

#[tokio::test]
async fn pull_streams_progress_until_success() {
    let fake = FakeOllama::start(script(vec![])).await;
    let c = client(&fake);

    // Nothing is sent until the stream is polled.
    let mut stream = c.pull(DEEP, CancellationToken::new());
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(fake.requests().is_empty());

    let mut agg = PullAggregator::new();
    let mut statuses = Vec::new();
    let mut summary = None;
    while let Some(item) = stream.next().await {
        let p = item.unwrap();
        statuses.push(p.status.clone());
        summary = Some(agg.push(&p));
    }
    let summary = summary.unwrap();
    assert_eq!(
        statuses.first().map(String::as_str),
        Some("pulling manifest")
    );
    assert_eq!(statuses.last().map(String::as_str), Some("success"));
    assert!(summary.done);
    assert_eq!(summary.completed, 23_000_000_000);
    assert_eq!(summary.total, 23_000_000_000);
    assert!(c.tags().await.unwrap().iter().any(|m| m.name == DEEP));

    // An unknown model: an error line under HTTP 200 ("pull model manifest: file does not exist"), which no retry
    // can get past.
    let items: Vec<_> = c.pull("nope:1b", CancellationToken::new()).collect().await;
    assert_eq!(items.len(), 2, "{items:?}");
    assert_eq!(items[1], Err(OllamaError::ModelNotFound("nope:1b".into())));
    assert!(!items[1].as_ref().unwrap_err().is_transient());
    assert_eq!(
        fake.requests()[0].body,
        json!({"model": DEEP, "stream": true})
    );
    finish(&fake);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelling_a_pull_closes_the_connection() {
    let fake = FakeOllama::start(script(vec![])).await;
    let c = client(&fake);
    let cancel = CancellationToken::new();
    let mut stream = c.pull(DEEP, cancel.clone());
    assert_eq!(
        stream.next().await.unwrap().unwrap().status,
        "pulling manifest"
    );
    cancel.cancel();
    let took = time_until(Duration::from_secs(1), || fake.disconnects() == 1).await;
    assert!(took.is_some_and(|t| t < CLOSE_WITHIN), "{took:?}");
    assert_eq!(stream.next().await, Some(Err(OllamaError::Cancelled)));
    assert!(stream.next().await.is_none());
    finish(&fake);
}

#[tokio::test]
async fn every_clone_follows_set_base_url() {
    let a = FakeOllama::start(script(vec![])).await;
    let b = FakeOllama::start(OllamaScript {
        version: "0.40.14".into(),
        ..script(vec![])
    })
    .await;
    let client = OllamaClient::new(&a.base_url()).unwrap();
    let clone = client.clone();
    let pull_before = clone.pull(NINE, CancellationToken::new());
    assert_eq!(
        clone.version(Duration::from_secs(10)).await.unwrap(),
        "0.40.22"
    );

    // The supervisor moves the server to a private port: every clone follows.
    client.set_base_url(&format!("{}/", b.base_url()));
    assert_eq!(clone.base_url(), b.base_url());
    assert_eq!(
        clone.version(Duration::from_secs(10)).await.unwrap(),
        "0.40.14"
    );
    assert_eq!(
        client
            .clone()
            .version(Duration::from_secs(10))
            .await
            .unwrap(),
        "0.40.14"
    );
    // A pull created before the move starts on the current server.
    let items: Vec<_> = pull_before.collect().await;
    assert!(items.iter().all(Result::is_ok));
    assert_eq!(a.requests().len(), 1);
    assert_eq!(
        b.requests()
            .iter()
            .map(|r| r.path.as_str())
            .collect::<Vec<_>>(),
        ["/api/version", "/api/version", "/api/pull"]
    );
    finish(&a);
    finish(&b);
}

#[tokio::test]
async fn nothing_listening_is_a_transient_connect_error() {
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let c = OllamaClient::new(&format!("http://127.0.0.1:{port}")).unwrap();
    let err = c.version(Duration::from_secs(10)).await.unwrap_err();
    assert!(matches!(err, OllamaError::Connect(_)), "{err:?}");
    assert!(err.is_transient());
    assert!(matches!(c.ps().await, Err(OllamaError::Connect(_))));
}

#[tokio::test]
async fn a_slow_answer_times_out() {
    let mut s = script(vec![]);
    s.gpu_discovery_delay = Duration::from_secs(30);
    let fake = FakeOllama::start(s).await;
    let c = client(&fake);
    let started = std::time::Instant::now();
    let err = c.version(Duration::from_millis(300)).await.unwrap_err();
    assert_eq!(err, OllamaError::Timeout);
    assert!(err.is_transient());
    assert!(started.elapsed() < Duration::from_secs(5));
    let started = std::time::Instant::now();
    assert_eq!(
        c.unload(NINE, Duration::from_millis(300)).await,
        Err(OllamaError::Timeout)
    );
    assert!(started.elapsed() < Duration::from_secs(5));
    finish(&fake);
}

/// Whether `result` is the client's refusal (nothing sent; never transient).
fn is_refusal<T: std::fmt::Debug>(result: &Result<T, OllamaError>) -> bool {
    match result {
        Err(e @ OllamaError::Decode(m)) => {
            m.starts_with("refused before sending") && !e.is_transient()
        }
        _ => false,
    }
}

/// §7.4 / §0.6: a chat, embed or load whose effect on the wire would be an unload (keep-alive 0), a forever-load
/// (negative), a load-only chat (no messages) or a load at Ollama's default context (`num_ctx` 0) never leaves the
/// client.
#[tokio::test]
async fn requests_that_would_unload_or_pin_a_model_are_refused_without_sending() {
    let fake = FakeOllama::start(script(vec![])).await;
    let c = client(&fake);
    let bad_keep_alives = [
        KeepAlive::Seconds(0.0),
        KeepAlive::Seconds(1e-12),
        KeepAlive::Seconds(-1.0),
        KeepAlive::Seconds(f64::NAN),
        KeepAlive::Seconds(f64::INFINITY),
        KeepAlive::Duration("0".into()),
        KeepAlive::Duration("0s".into()),
        KeepAlive::Duration("-1m".into()),
        KeepAlive::Duration("-1".into()),
        KeepAlive::Duration("forever".into()),
    ];
    for k in bad_keep_alives {
        let load = c.load(NINE, &primary(), k.clone()).await;
        assert!(is_refusal(&load), "load {k:?}: {load:?}");
        let chat = c
            .chat_stream(
                turn("ANY", false).keep_alive(k.clone()),
                CancellationToken::new(),
            )
            .await
            .map(|_| ());
        assert!(is_refusal(&chat), "chat {k:?}: {chat:?}");
        let embed =
            EmbedRequest::new(EMBED, vec!["a".into()], None, &embedder()).keep_alive(k.clone());
        let embed = c.embed(embed, CancellationToken::new()).await;
        assert!(is_refusal(&embed), "embed {k:?}: {embed:?}");
    }

    // A chat without messages is a load (or, with keep-alive 0, an unload): only `load` may send one.
    let load_only = ChatRequest::new(NINE, Vec::new(), Think::Bool(false), &primary())
        .keep_alive(primary_keep_alive());
    let result = c
        .chat_stream(load_only, CancellationToken::new())
        .await
        .map(|_| ());
    assert!(is_refusal(&result), "{result:?}");

    // num_ctx 0 would load the model at Ollama's own default context.
    let no_ctx = LoadOptions::new(0, None, Some(8), None);
    assert!(is_refusal(
        &c.load(NINE, &no_ctx, primary_keep_alive()).await
    ));
    let chat = ChatRequest::new(
        NINE,
        vec![message("user", "hi")],
        Think::Bool(false),
        &no_ctx,
    )
    .keep_alive(primary_keep_alive());
    assert!(is_refusal(
        &c.chat_stream(chat, CancellationToken::new())
            .await
            .map(|_| ())
    ));
    let embed =
        EmbedRequest::new(EMBED, vec!["a".into()], None, &no_ctx).keep_alive(embedder_keep_alive());
    assert!(is_refusal(&c.embed(embed, CancellationToken::new()).await));

    assert!(fake.requests().is_empty(), "{:?}", fake.requests());
    finish(&fake);
}

/// A reply longer than the endpoint's limit is an error, not an ever-growing buffer.
#[tokio::test]
async fn oversized_replies_are_refused_not_buffered() {
    let reply = RawReply {
        status: 200,
        content_type: "application/json",
        body: [
            &b"{\"models\":["[..],
            &vec![b' '; 2 * 1024 * 1024][..],
            &b"]}"[..],
        ]
        .concat(),
        chunk: 64 * 1024,
        terminate: true,
        content_encoding: None,
    };
    let server = RawServer::start(reply).await;
    let c = OllamaClient::new(&server.base_url()).unwrap();
    for result in [
        c.ps().await.map(|_| ()),
        c.version(Duration::from_secs(10)).await.map(|_| ()),
    ] {
        assert!(
            matches!(&result, Err(OllamaError::Decode(m)) if m.contains("larger than")),
            "{result:?}"
        );
    }
    // The listing endpoints allow more: the same reply decodes as an empty model list.
    assert_eq!(c.tags().await, Ok(Vec::new()));
}

/// An error status is reported with the start of its body; a long body is not read to its end.
#[tokio::test]
async fn a_long_error_body_is_cut_and_the_status_reported() {
    let reply = RawReply {
        status: 503,
        content_type: "text/plain",
        body: vec![b'x'; 4 * 1024 * 1024],
        chunk: 16 * 1024,
        terminate: true,
        content_encoding: None,
    };
    let server = RawServer::start(reply).await;
    let c = OllamaClient::new(&server.base_url()).unwrap();
    let started = std::time::Instant::now();
    let err = c
        .chat_stream(turn("ANY", false), CancellationToken::new())
        .await
        .err()
        .unwrap();
    assert!(started.elapsed() < Duration::from_secs(5));
    let OllamaError::Http { status, message } = &err else {
        panic!("{err:?}");
    };
    assert_eq!(*status, 503);
    assert!(
        message.starts_with("xxx") && message.chars().count() <= 301,
        "{} chars",
        message.len()
    );
    assert!(err.is_transient());
}

#[test]
fn shared_types_are_send_and_the_client_is_clone() {
    fn check<T: Send + Sync + Clone + 'static>() {}
    check::<OllamaClient>();
    fn check_send<T: Send + 'static>() {}
    check_send::<cb_ollama::ChatStream>();
    // Every endpoint's future is Send (cb-ollama-host boxes `version` and `tags` as Prober futures; cb-llm runs the
    // rest on its lane tasks).
    fn send<F: std::future::Future + Send>(_: &F) {}
    let c = OllamaClient::new("http://127.0.0.1:11434").unwrap();
    send(&c.version(Duration::from_secs(10)));
    send(&c.tags());
    send(&c.ps());
    send(&c.show("m"));
    send(&c.chat_stream(turn("x", false), CancellationToken::new()));
    send(&c.embed(
        EmbedRequest::new(EMBED, Vec::new(), None, &embedder()),
        CancellationToken::new(),
    ));
    send(&c.load(NINE, &primary(), primary_keep_alive()));
    send(&c.unload(NINE, Duration::from_secs(1)));
}
