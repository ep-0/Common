//! Live checks against a real Ollama, skipped unless `CB_LIVE_OLLAMA=1` (never in CI).
//!
//! The default live checks are read-only (`/api/version`, `/api/tags`, `/api/ps`, `/api/show`): they load nothing and
//! unload nothing. The address is `CB_LIVE_OLLAMA_URL`, default `http://127.0.0.1:11434`.
//!
//! The model checks load a model, so they run only when the server has NO model resident (checked with `/api/ps`
//! right before every request that may load one). A load then cannot displace another client's model: none is in VRAM
//! and the server is far below its model limit (§7.4). There is still a moment between that check and the request in
//! which another client could load a model, so run them only on a machine where nothing else is using Ollama. Each
//! check loads with a short keep-alive and lets the model expire by itself (nothing is ever unloaded). They need:
//! - `CB_LIVE_OLLAMA_MODEL=<installed chat model>`: a streamed chat, cancellation, and the server's wording for a
//!   prompt longer than `num_ctx` (printed, so it can be recorded in tests/data);
//! - `CB_LIVE_OLLAMA_EMBED_MODEL=<installed embedding model>`: `load` through the empty-embed fallback (Ollama's
//!   "does not support chat" wording).

use std::time::Duration;

use cb_ollama::{
    ChatDelta, ChatRequest, KeepAlive, LoadOptions, OllamaClient, OllamaError, SamplingOptions,
    Think, WireMessage,
};
use futures::StreamExt as _;
use tokio_util::sync::CancellationToken;

fn live() -> Option<OllamaClient> {
    if std::env::var("CB_LIVE_OLLAMA").ok().as_deref() != Some("1") {
        eprintln!("skipped: set CB_LIVE_OLLAMA=1 to run against a real Ollama");
        return None;
    }
    let url =
        std::env::var("CB_LIVE_OLLAMA_URL").unwrap_or_else(|_| "http://127.0.0.1:11434".into());
    Some(OllamaClient::new(&url).expect("a valid CB_LIVE_OLLAMA_URL"))
}

#[tokio::test]
async fn live_read_only_endpoints() {
    let Some(c) = live() else { return };
    let version = c.version(Duration::from_secs(15)).await.expect("version");
    assert!(version.split('.').count() >= 2, "{version}");
    let tags = c.tags().await.expect("tags");
    for m in &tags {
        assert!(!m.name.is_empty() && !m.digest.is_empty(), "{m:?}");
        let show = c.show(&m.name).await.expect("show");
        assert!(!show.capabilities.is_empty(), "{}: {show:?}", m.name);
        if show.capabilities.iter().any(|c| c == "thinking") {
            assert!(!show.thinking_values.is_empty(), "{}: {show:?}", m.name);
        }
    }
    for running in c.ps().await.expect("ps") {
        assert!(running.vram_ratio() <= 1.0, "{running:?}");
        assert!(
            running.remaining(jiff::Timestamp::now()).is_some(),
            "unparseable expires_at {:?}",
            running.expires_at
        );
    }
    assert!(matches!(
        c.show("cb-live-test-missing:0b").await,
        Err(OllamaError::ModelNotFound(_))
    ));
}

/// Whether the server has no model resident; `false` (with a note) otherwise. Checked right before every request that
/// may load a model, so a load never competes with another client's model for VRAM or the model limit.
async fn nothing_resident(c: &OllamaClient) -> bool {
    let resident = c.ps().await.expect("ps");
    if resident.is_empty() {
        return true;
    }
    let names: Vec<&str> = resident.iter().map(|m| m.name.as_str()).collect();
    eprintln!(
        "skipped: models are resident ({names:?}); the live model checks run only on an idle server"
    );
    false
}

/// The model named by `var`, if it is installed and nothing at all is resident.
async fn idle_server_model(c: &OllamaClient, var: &str) -> Option<String> {
    let Ok(model) = std::env::var(var) else {
        eprintln!("skipped: set {var}=<installed model> to run this check");
        return None;
    };
    let tags = c.tags().await.expect("tags");
    if !tags.iter().any(|m| m.name == model) {
        eprintln!("skipped: {model} is not installed");
        return None;
    }
    nothing_resident(c).await.then_some(model)
}

fn request(model: &str, prompt: &str, num_ctx: u32, num_predict: i32) -> ChatRequest {
    ChatRequest::new(
        model,
        vec![WireMessage {
            role: "user".into(),
            content: prompt.into(),
        }],
        Think::Bool(false),
        &LoadOptions::new(num_ctx, None, None, None),
    )
    .sampling(SamplingOptions {
        temperature: Some(0.0),
        num_predict: Some(num_predict),
        ..SamplingOptions::default()
    })
    .keep_alive(KeepAlive::Duration("1m".into()))
}

#[tokio::test]
async fn live_chat_streams_and_cancels() {
    let Some(c) = live() else { return };
    let Some(model) = idle_server_model(&c, "CB_LIVE_OLLAMA_MODEL").await else {
        return;
    };

    let mut stream = c
        .chat_stream(
            request(&model, "Say hello in five words.", 2048, 40),
            CancellationToken::new(),
        )
        .await
        .expect("chat");
    let mut content = String::new();
    let mut done = None;
    while let Some(item) = stream.next().await {
        match item.expect("delta") {
            ChatDelta::Content(t) => content.push_str(&t),
            ChatDelta::Thinking(_) => {}
            ChatDelta::Done { reason, metrics } => done = Some((reason, metrics)),
        }
    }
    let (_, metrics) = done.expect("a done line");
    assert!(!content.is_empty());
    assert!(
        metrics.eval_count.is_some() && metrics.total_duration.is_some(),
        "{metrics:?}"
    );

    // Cancellation mid-stream ends the stream with Cancelled. The model is ours now (same options: no reload); any
    // other resident model belongs to another client, so stop.
    let resident = c.ps().await.expect("ps");
    if resident.iter().any(|m| m.name != model) {
        eprintln!("skipped the cancellation check: another client loaded a model meanwhile");
        return;
    }
    let cancel = CancellationToken::new();
    let mut stream = c
        .chat_stream(
            request(
                &model,
                "Count from 1 to 500, one number per line.",
                2048,
                2000,
            ),
            cancel.clone(),
        )
        .await
        .expect("chat");
    assert!(stream.next().await.is_some());
    cancel.cancel();
    assert_eq!(stream.next().await, Some(Err(OllamaError::Cancelled)));
}

/// Records the server's wording for a prompt longer than `num_ctx` with `truncate:false` (the client maps it to
/// `ContextOverflow` by its words; FakeOllama was written from the same assumption).
#[tokio::test]
async fn live_context_overflow_is_recognised() {
    let Some(c) = live() else { return };
    let Some(model) = idle_server_model(&c, "CB_LIVE_OLLAMA_MODEL").await else {
        return;
    };
    let long = "word ".repeat(4000);
    let outcome = match c
        .chat_stream(request(&model, &long, 512, 8), CancellationToken::new())
        .await
    {
        Err(e) => Err(e),
        // Or as an error line once the stream started.
        Ok(mut stream) => {
            let mut outcome = Ok(());
            while let Some(item) = stream.next().await {
                if let Err(e) = item {
                    outcome = Err(e);
                    break;
                }
            }
            outcome
        }
    };
    eprintln!("Ollama's answer to an over-long prompt: {outcome:?}");
    assert!(
        matches!(outcome, Err(OllamaError::ContextOverflow(_))),
        "record this wording in tests/data and decode.rs: {outcome:?}"
    );
}

/// `load` of an embedding model: Ollama refuses the empty chat with 400 "does not support chat" (before loading
/// anything), and the client loads it through an empty `/api/embed` with the same options.
#[tokio::test]
async fn live_embedding_model_loads_through_the_embed_fallback() {
    let Some(c) = live() else { return };
    let Some(model) = idle_server_model(&c, "CB_LIVE_OLLAMA_EMBED_MODEL").await else {
        return;
    };
    let cpu = LoadOptions::new(2048, Some(0), Some(4), None);
    let loaded = c.load(&model, &cpu, KeepAlive::Duration("1m".into())).await;
    eprintln!("load({model}) through the fallback: {loaded:?}");
    loaded.expect("the embed fallback loads the model");
    let resident = c.ps().await.expect("ps");
    let ours = resident
        .iter()
        .find(|m| m.name == model)
        .unwrap_or_else(|| panic!("{model} is not resident: {resident:?}"));
    assert_eq!(ours.context_length, 2048, "{ours:?}");
    assert_eq!(ours.size_vram, 0, "num_gpu 0 keeps it on the CPU: {ours:?}");
}
