//! Adversarial review tests (testkit review). Each test states the real-Ollama behaviour it expects; a failure is a
//! fidelity or safety gap in the fake, not a flaky test.

mod common;

use std::time::Duration;

use cb_testkit::{
    EvictionKind, FakeLoaded, FakeModel, FakeOllama, OllamaScript, ScriptedReply,
    assert_no_unapproved_foreign_eviction,
};
use common::{get, open, post};
use serde_json::{Value, json};

const NINE: &str = "qwen3.5:9b";
const FOUR: &str = "qwen3.5:4b";
const EMBED: &str = "qwen3-embedding:0.6b";

fn chat_model(name: &str, size: u64) -> FakeModel {
    FakeModel {
        name: name.into(),
        size,
        capabilities: vec!["completion".into(), "thinking".into()],
        thinking_values: vec![json!(false), json!(true)],
    }
}

/// The embedder exactly as the default pull registry and `/api/tags` describe it: embedding only.
fn embed_model() -> FakeModel {
    FakeModel {
        name: EMBED.into(),
        size: 639_152_592,
        capabilities: vec!["embedding".into()],
        thinking_values: vec![],
    }
}

fn script() -> OllamaScript {
    OllamaScript {
        models: vec![
            chat_model(NINE, 6_600_000_000),
            chat_model(FOUR, 3_324_173_934),
            embed_model(),
        ],
        ..OllamaScript::default()
    }
}

fn url(fake: &FakeOllama, path: &str) -> String {
    format!("{}{path}", fake.base_url())
}

fn chat(model: &str, num_ctx: u32) -> Value {
    json!({
        "model": model,
        "messages": [{"role": "system", "content": "s"}, {"role": "user", "content": "u"}],
        "stream": true, "think": false,
        "options": {"num_ctx": num_ctx}, "keep_alive": "10m", "truncate": false, "shift": false
    })
}

/// cb_ollama::OllamaClient::unload is `POST /api/generate {model, keep_alive: 0}` (§4.5), and cb-llm's gate unloads the
/// embedder with it (Deep entry, EXTERNAL quit `release_models`, scenario e). Real Ollama's GenerateHandler and
/// ChatHandler handle the "expire the runner" request BEFORE any capability check, so an embedding-only model unloads
/// with `done_reason: "unload"`.
#[tokio::test]
async fn review_unload_of_an_installed_embedding_model_via_generate() {
    let fake = FakeOllama::start(script()).await;
    let embed = json!({"model": EMBED, "input": ["a"], "truncate": true,
        "options": {"num_ctx": 2048, "num_gpu": 0}, "keep_alive": "30m"});
    assert_eq!(post(&url(&fake, "/api/embed"), &embed).await.status, 200);
    assert_eq!(
        get(&url(&fake, "/api/ps")).await.json()["models"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    let unload = post(
        &url(&fake, "/api/generate"),
        &json!({"model": EMBED, "keep_alive": 0}),
    )
    .await;
    assert_eq!(
        unload.status,
        200,
        "unloading the embedder must work like real Ollama: {}",
        unload.text()
    );
    assert_eq!(unload.json()["done_reason"], "unload");
    assert_eq!(
        get(&url(&fake, "/api/ps")).await.json()["models"],
        json!([])
    );

    // The chat-shaped unload (messages: [], keep_alive: 0) is also handled before the capability check upstream.
    post(&url(&fake, "/api/embed"), &embed).await;
    let unload = post(
        &url(&fake, "/api/chat"),
        &json!({"model": EMBED, "messages": [], "keep_alive": 0}),
    )
    .await;
    assert_eq!(unload.status, 200, "{}", unload.text());
}

/// The lifecycle safety net (§7.4, §12): a `keep_alive:0` aimed at ANOTHER client's embedder must land in
/// `foreign_evictions()`, so `assert_no_unapproved_foreign_eviction` fails the test. On a shared server the foreign
/// embedder is also installed (listed in /api/tags), so tests script it in `OllamaScript::models`.
#[tokio::test]
async fn review_keep_alive_zero_at_a_foreign_installed_embedder_is_recorded() {
    let fake = FakeOllama::start(script()).await;
    fake.set_loaded(vec![FakeLoaded {
        name: EMBED.into(),
        size: 700_000_000,
        size_vram: 0,
        context_length: 2048,
        expires_at: None,
        foreign: true,
    }]);
    // A buggy gate unloads the foreign embedder without asking.
    let resp = post(
        &url(&fake, "/api/generate"),
        &json!({"model": EMBED, "keep_alive": 0}),
    )
    .await;
    let evictions = fake.foreign_evictions();
    assert_eq!(
        evictions,
        vec![(0, EMBED.to_owned(), EvictionKind::KeepAliveZero)],
        "real Ollama would have unloaded the user's embedder; the fake answered {} {} and recorded nothing, so the \
         foreign-model invariant passes vacuously",
        resp.status,
        resp.text()
    );
    let caught =
        std::panic::catch_unwind(|| assert_no_unapproved_foreign_eviction(&evictions, &[]));
    assert!(caught.is_err());
}

/// §12 cb-ollama: "dropping the stream closes the TCP connection within 50 ms, as observed by FakeOllama". Checks the
/// two places a stream can be dropped: during a scripted delay (before headers) and between slow chunks.
#[tokio::test]
async fn review_client_disconnects_are_seen_within_50ms() {
    let mut s = script();
    s.replies = vec![
        (
            "DELAYED".into(),
            vec![
                ScriptedReply::Delay(Duration::from_secs(60)),
                ScriptedReply::Content("late".into()),
            ],
        ),
        ("".into(), vec![ScriptedReply::Content("word ".repeat(100))]),
    ];
    s.tokens_per_s = 0.2; // one chunk every 5 s
    let fake = FakeOllama::start(s).await;

    // Dropped between chunks.
    let mut body = chat(NINE, 8192);
    let mut stream = open("POST", &url(&fake, "/api/chat"), Some(&body))
        .await
        .unwrap();
    assert!(stream.next_line().await.unwrap().is_some());
    let t = std::time::Instant::now();
    drop(stream);
    while fake.disconnects() < 1 && t.elapsed() < Duration::from_secs(2) {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    let between_chunks = t.elapsed();
    assert_eq!(fake.disconnects(), 1);

    // Dropped while the reply is still delayed (no headers yet).
    body["messages"][0]["content"] = json!("DELAYED");
    let u = url(&fake, "/api/chat");
    let pending = tokio::spawn(async move { open("POST", &u, Some(&body)).await.map(|_| ()) });
    while fake.requests().len() < 2 {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    tokio::time::sleep(Duration::from_millis(20)).await;
    let t = std::time::Instant::now();
    pending.abort();
    while fake.disconnects() < 2 && t.elapsed() < Duration::from_secs(2) {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    let during_delay = t.elapsed();
    assert_eq!(fake.disconnects(), 2);
    assert!(
        between_chunks < Duration::from_millis(50) && during_delay < Duration::from_millis(50),
        "between chunks {between_chunks:?}, during delay {during_delay:?}"
    );
}

/// Real Ollama's scheduler never evicts a runner that is serving a request: `findRunnerToUnload` prefers idle runners
/// and otherwise waits for the busy one to finish ("waiting for pending requests to complete and unload to occur").
/// A GPU load that needs the VRAM of a model that is still streaming therefore waits.
#[tokio::test]
async fn review_capacity_eviction_does_not_kill_a_streaming_model() {
    let mut s = script();
    s.max_loaded = 1;
    s.replies = vec![("".into(), vec![ScriptedReply::Content("word ".repeat(50))])];
    s.tokens_per_s = 20.0; // 2.5 s stream
    let fake = FakeOllama::start(s).await;
    let mut stream = open("POST", &url(&fake, "/api/chat"), Some(&chat(NINE, 8192)))
        .await
        .unwrap();
    assert!(stream.next_line().await.unwrap().is_some());

    // While the 9B is mid-stream, a request for the 4B needs its slot.
    let t = std::time::Instant::now();
    let other = tokio::spawn({
        let u = url(&fake, "/api/chat");
        async move { post(&u, &chat(FOUR, 4096)).await.status }
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    let ps = get(&url(&fake, "/api/ps")).await.json();
    let names: Vec<String> = ps["models"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["name"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        names,
        [NINE],
        "the busy 9B must stay resident until its stream ends; the fake evicted it mid-stream after {:?}",
        t.elapsed()
    );
    drop(stream);
    let _ = other.await;
}
