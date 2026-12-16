//! Adversarial review tests for the lifecycle gate (DESIGN §7.4, §0 principle 6). Each test demonstrates a defect
//! found in review; they are expected to FAIL until the gate is fixed.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)]

#[path = "it/common.rs"]
mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use cb_llm::gate::{Admission, CHOICE_ALLOW, FakeAsker, ModelGate, Placement, Purpose};
use cb_llm::{Asker, ModelUseSink};
use cb_ollama::{EmbedRequest, KeepAlive, LoadOptions, OllamaClient, Think};
use cb_testkit::{FakeOllama, OllamaScript};
use cb_types::{ChatMessage, EmbedProfile, ModelProfile, Sampling, UserQuestion};
use futures::StreamExt as _;
use futures::future::BoxFuture;
use tokio::sync::watch;

use common::*;

/// An asker whose questions stay open until the test answers them (like cb-core's: the dialog stays on screen until
/// the user clicks), counting every question asked.
struct HeldAsker {
    asked: AtomicUsize,
    answer: watch::Sender<Option<(String, bool)>>,
}

impl Asker for HeldAsker {
    fn ask(&self, _q: UserQuestion) -> BoxFuture<'static, Option<(String, bool)>> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        let mut rx = self.answer.subscribe();
        Box::pin(async move {
            loop {
                let current = rx.borrow_and_update().clone();
                if let Some(a) = current {
                    return Some(a);
                }
                if rx.changed().await.is_err() {
                    return None;
                }
            }
        })
    }
}

/// gate.rs `ask()`: the coalesced question future is removed from the map only by a waiter that finishes awaiting
/// it. When the only waiting request is cancelled (Stop in the dialogue, a dropped JobHandle, a preemption), the
/// entry stays; once the user answers the still-visible dialog, the NEXT request for that model (possibly hours
/// later) consumes that stale answer without asking. With "Unload it" this evicts another client's model without a
/// question for this request; with "Keep it" an explicit Retry is refused silently (§7.4: Retry must ask once more).
#[tokio::test]
#[ignore = "review finding (unfixed, prototype): see the test body"]
async fn review_a_cancelled_requests_answer_is_reused_by_a_later_request() {
    let fake = FakeOllama::start(OllamaScript {
        models: installed(),
        ..OllamaScript::default()
    })
    .await;
    fake.set_loaded(vec![foreign(LLAMA, true)]);
    let client = OllamaClient::new(&fake.base_url()).unwrap();
    let sink = Arc::new(TestSink::default());
    let (answer, _) = watch::channel(None);
    let asker = Arc::new(HeldAsker {
        asked: AtomicUsize::new(0),
        answer,
    });
    let gate = ModelGate::new(
        client,
        Arc::clone(&sink) as Arc<dyn ModelUseSink>,
        Arc::clone(&asker) as Arc<dyn Asker>,
        None,
    );
    let load = LoadOptions::new(16384, None, Some(8), None);

    // 1. An interactive turn needs the GPU: the gate asks about llama3:8b. The user presses Stop before answering.
    let g = gate.clone();
    let l = load.clone();
    let first =
        tokio::spawn(async move { g.admit(P9B, &l, Placement::Gpu, Purpose::Interactive).await });
    for _ in 0..200 {
        if asker.asked.load(Ordering::SeqCst) == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(asker.asked.load(Ordering::SeqCst), 1);
    first.abort();
    let _ = first.await;

    // 2. The dialog is still on screen; the user clicks "Unload it" (for a request that no longer exists).
    asker
        .answer
        .send_replace(Some((CHOICE_ALLOW.to_owned(), false)));
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(
        fake.foreign_evictions().is_empty(),
        "nothing acts on the dead question by itself"
    );

    // 3. Later, a NEW interactive request. It must ask its own question (no Remember was ticked).
    let second = tokio::time::timeout(
        Duration::from_secs(5),
        gate.admit(P9B, &load, Placement::Gpu, Purpose::Interactive),
    )
    .await;
    assert_eq!(
        asker.asked.load(Ordering::SeqCst),
        2,
        "the later request reused the stale answer of a cancelled request without asking: admission {second:?}, \
         foreign evictions {:?}",
        fake.foreign_evictions()
    );
}

/// gate.rs `obstacle()` (c): the capacity check counts only models already listed by `/api/ps`; loads the gate has
/// admitted but that the server has not listed yet (the `pending` map) are not counted. The three lanes admit
/// independently and concurrently, so two lanes can both be told `WillLoad` while together they exceed the server's
/// capacity with a foreign model resident: Ollama then LRU-evicts the other client's model without approval.
#[tokio::test]
#[ignore = "review finding (unfixed, prototype): see the test body"]
async fn review_concurrent_admissions_overcommit_capacity_and_evict_a_foreign_model() {
    let fake = FakeOllama::start(OllamaScript {
        models: installed(),
        ..OllamaScript::default()
    })
    .await;
    // Two of another client's models idle in RAM (llama3:8b least recently used); capacity 3.
    fake.set_loaded(vec![foreign(LLAMA, false), foreign(DEEP, false)]);
    let client = OllamaClient::new(&fake.base_url()).unwrap();
    let sink = Arc::new(TestSink::default());
    let gate = ModelGate::new(
        client.clone(),
        Arc::clone(&sink) as Arc<dyn ModelUseSink>,
        Arc::new(FakeAsker::new()) as Arc<dyn Asker>,
        None,
    );
    let fast = ModelProfile::recommended_fast();
    let fast_load = LoadOptions::new(fast.num_ctx, fast.num_gpu, fast.num_thread, None);
    let emb = EmbedProfile::recommended();
    let emb_load = LoadOptions::new(emb.num_ctx, Some(0), emb.num_thread, None);

    // The CPU lane (analyze) and the Embed lane admit at about the same time, before either load is listed.
    let a = gate
        .admit(F4B, &fast_load, Placement::Cpu, Purpose::Background)
        .await;
    let b = gate
        .admit(EMB, &emb_load, Placement::Cpu, Purpose::Background)
        .await;

    // What the lanes then send (exactly what runner.rs / embed.rs send after WillLoad).
    let mut chat = client
        .chat_stream(
            cb_llm::build_chat(
                &fast,
                &[ChatMessage::system("analyze"), ChatMessage::user("x")],
                Think::Bool(false),
                &Sampling {
                    temperature: 0.2,
                    top_p: 0.9,
                    top_k: 20,
                    min_p: 0.0,
                    presence_penalty: 0.0,
                    repeat_penalty: 1.0,
                    repeat_last_n: 64,
                    num_predict: 16,
                    seed: Some(1),
                    stop: Vec::new(),
                },
                None,
            ),
            tokio_util::sync::CancellationToken::new(),
        )
        .await
        .unwrap();
    while chat.next().await.is_some() {}
    client
        .embed(
            EmbedRequest::new(EMB, vec!["a note".into()], Some(emb.dims), &emb_load)
                .keep_alive(KeepAlive::Duration("30m".into())),
            tokio_util::sync::CancellationToken::new(),
        )
        .await
        .unwrap();

    assert!(
        fake.foreign_evictions().is_empty(),
        "both lanes were admitted ({a:?}, {b:?}) although together they exceed the capacity of 3 next to foreign \
         models; Ollama evicted another client's model: {:?}",
        fake.foreign_evictions()
    );
    // The second admission should have deferred (background work never displaces a foreign model).
    assert!(matches!(b, Admission::Defer { .. }), "{b:?}");
}
