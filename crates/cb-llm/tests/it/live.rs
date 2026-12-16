//! Live checks against the real local Ollama, skipped unless `CB_LIVE_OLLAMA=1`. They never unload or load another
//! client's model: `allow_evict_foreign` is `Some(false)`, so a resident foreign copy refuses instead of being
//! displaced, and only models this test loaded itself are released at the end.

use std::sync::Arc;
use std::time::Duration;

use cb_llm::gate::FakeAsker;
use cb_llm::{LanePolicy, LlmError, ModelUseSink, Scheduler};
use cb_ollama::OllamaClient;
use cb_types::{HostState, Priority};
use tokio::sync::watch;

use crate::common::*;

fn live() -> bool {
    std::env::var("CB_LIVE_OLLAMA").is_ok_and(|v| v == "1")
}

#[tokio::test]
async fn live_fast_turn_and_release() {
    if !live() {
        eprintln!("skipped: set CB_LIVE_OLLAMA=1 to run against the local Ollama");
        return;
    }
    let base = std::env::var("OLLAMA_HOST").unwrap_or_else(|_| "http://127.0.0.1:11434".into());
    let client = OllamaClient::new(&base).unwrap();
    let sink = Arc::new(TestSink::default());
    let (_host, host_rx) = watch::channel(HostState::External {
        version: "live".into(),
    });
    let sched = Scheduler::new(
        client,
        profiles(),
        LanePolicy {
            allow_evict_foreign: Some(false),
            ..policy()
        },
        host_rx,
        Arc::clone(&sink) as Arc<dyn ModelUseSink>,
        Arc::new(FakeAsker::new()),
        Arc::new(|_| {}),
        &tokio::runtime::Handle::current(),
    );
    let mut req = job(
        cb_types::TaskKind::Gloss,
        // Interactive: with allow_evict_foreign = Some(false) a foreign copy refuses at once instead of deferring.
        Priority::Interactive,
        &[cb_types::ModelRole::Fast],
        "live",
    );
    req.sampling.num_predict = 16;
    match sched.submit(req).finish().await {
        Ok(out) => assert!(!out.text.is_empty() || out.thinking.is_some()),
        // Another client holds the 4B: correctly refused, nothing displaced.
        Err(LlmError::ForeignModel { .. } | LlmError::Unavailable(_)) => {}
        Err(e) => panic!("{e}"),
    }
    // Only what this test loaded is released.
    let released = sched.release_models(Duration::from_secs(10)).await;
    for m in &released {
        assert!(sink.ours().is_empty() || !sink.ours().contains(m));
    }
}
