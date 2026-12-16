//! The lifecycle-gate scenarios a) to k) of DESIGN §12. Each ends with `assert_no_unapproved_foreign_eviction`.

use std::time::Duration;

use cb_llm::gate::{FakeAnswer, FakeAsker};
use cb_llm::{EmbedKind, LanePolicy, LlmError};
use cb_testkit::{FakeLoaded, OllamaScript};
use cb_types::{ModelRole, Priority, TaskKind};

use crate::common::*;

fn foreign_err(model: &str) -> LlmError {
    LlmError::ForeignModel {
        model: model.to_owned(),
    }
}

/// a) `calibrate_primary` with a foreign qwen3.5:9b resident: "no" fails with ForeignModel and no request names the
/// 9B.
#[tokio::test]
async fn a_calibration_with_a_foreign_primary_denied() {
    let h = start(Setup {
        loaded: vec![foreign(P9B, true)],
        asker: FakeAsker::new().with_answers(P9B, [FakeAnswer::Deny]),
        ..Setup::default()
    })
    .await;
    let err = h.sched.calibrate_primary(25.0).await.unwrap_err();
    assert_eq!(err, foreign_err(P9B));
    assert!(h.naming(P9B).is_empty(), "{:?}", h.naming(P9B));
    assert_eq!(h.asker.questions().len(), 1);
    assert!(h.fake.foreign_evictions().is_empty());
    h.check();
}

/// a) ... "yes" sends exactly one approved keep_alive:0 for the foreign copy, then our own loads.
#[tokio::test]
async fn a_calibration_with_a_foreign_primary_allowed() {
    let h = start(Setup {
        loaded: vec![foreign(P9B, true)],
        asker: FakeAsker::new().with_answers(P9B, [FakeAnswer::Allow]),
        ..Setup::default()
    })
    .await;
    let cal = h.sched.calibrate_primary(25.0).await.unwrap();
    assert_eq!(cal.chosen_num_ctx, 16384);
    let reqs = h.naming(P9B);
    assert!(
        is_unload(&reqs[0]),
        "the first request is the approved unload"
    );
    assert_eq!(reqs.iter().filter(|r| is_unload(r)).count(), 1);
    assert!(reqs[1..].iter().all(|r| r.path == "/api/chat"));
    assert_eq!(h.asker.approved(), vec![P9B.to_owned()]);
    assert_eq!(h.sink.ours(), vec![P9B.to_owned()]);
    h.check();
}

/// b) Switching to R7 while another client's 4B runs on the GPU unloads nothing; the next dialogue turn asks.
#[tokio::test]
async fn b_r7_switch_with_a_foreign_4b_on_the_gpu() {
    let h = start(Setup {
        loaded: vec![foreign(F4B, true)],
        asker: FakeAsker::new().with_answers(F4B, [FakeAnswer::Deny]),
        ..Setup::default()
    })
    .await;
    let (p, pol) = r7_profiles();
    h.sched.update_profiles(p, pol).await;
    assert!(h.model_requests().is_empty(), "nothing unloaded or loaded");
    assert!(h.asker.questions().is_empty());
    let err = h.sched.submit(turn("dialogue")).finish().await.unwrap_err();
    assert_eq!(err, foreign_err(F4B));
    assert_eq!(h.asker.questions().len(), 1);
    assert!(h.naming(F4B).is_empty());
    h.check();
}

/// c) `enter_deep` with a foreign embedder asks; "no" refuses Deep with nothing unloaded.
#[tokio::test]
async fn c_enter_deep_with_a_foreign_embedder_denied() {
    let h = start(Setup {
        loaded: vec![foreign(EMB, false)],
        asker: FakeAsker::new().with_answers(EMB, [FakeAnswer::Deny]),
        ..Setup::default()
    })
    .await;
    // Our Primary is resident too: it must stay loaded when Deep is refused.
    h.sched.submit(turn("dialogue")).finish().await.unwrap();
    let before = h.model_requests().len();
    let err = h.sched.enter_deep().await.unwrap_err();
    assert_eq!(err, foreign_err(EMB));
    assert_eq!(h.asker.questions().len(), 1);
    assert_eq!(
        h.model_requests().len(),
        before,
        "nothing unloaded, nothing loaded"
    );
    assert!(!h.status().deep_active);
    h.check();
}

/// c') ... "yes": the foreign embedder and our Primary are unloaded, then Deep loads.
#[tokio::test]
async fn c_enter_deep_with_a_foreign_embedder_allowed() {
    let h = start(Setup {
        loaded: vec![foreign(EMB, false)],
        asker: FakeAsker::new().with_answers(EMB, [FakeAnswer::Allow]),
        ..Setup::default()
    })
    .await;
    h.sched.submit(turn("dialogue")).finish().await.unwrap();
    h.sched.enter_deep().await.unwrap();
    let mut unloads = h.unloads();
    unloads.sort();
    assert_eq!(unloads, vec![EMB.to_owned(), P9B.to_owned()]);
    assert!(h.status().deep_active);
    assert!(h.sink.ours().contains(&DEEP.to_owned()));
    h.check();
}

/// d) The Deep RAM watchdog when the Deep model is another client's: nothing is unloaded, Deep mode just ends.
#[tokio::test(start_paused = true)]
async fn d_deep_watchdog_never_unloads_a_foreign_deep_model() {
    let h = start(Setup::default()).await;
    h.sched.enter_deep().await.unwrap();
    assert!(h.status().deep_active);
    // A takeover: the resident Deep copy now belongs to another client.
    h.sink.take_over();
    let resident = h.fake.requests().len();
    h.fake.set_loaded(vec![FakeLoaded {
        name: DEEP.to_owned(),
        size: 23 * GIB,
        size_vram: 7 * GIB,
        context_length: 8192,
        expires_at: None,
        foreign: true,
    }]);
    h.ram.store(GIB, std::sync::atomic::Ordering::SeqCst);
    assert!(
        h.wait_status(Duration::from_secs(12), |s| !s.deep_active)
            .await
    );
    assert!(
        h.fake.requests()[resident..].iter().all(|r| !is_unload(r)),
        "no keep_alive:0 after the takeover"
    );
    assert!(h.fake.foreign_evictions().is_empty());
    h.check();
}

/// e) `release_models` with ours = {9B, embed} and a foreign 4B: exactly two keep_alive:0, none for the 4B, no
/// question.
#[tokio::test]
async fn e_release_models_unloads_only_ours() {
    let h = start(Setup {
        loaded: vec![foreign(F4B, false)],
        ..Setup::default()
    })
    .await;
    h.sched.submit(turn("dialogue")).finish().await.unwrap();
    h.sched
        .embed(
            vec!["a note".into()],
            EmbedKind::Document,
            Priority::Interactive,
        )
        .await
        .unwrap();
    assert_eq!(h.sink.ours(), vec![EMB.to_owned(), P9B.to_owned()]);
    let mut released = h.sched.release_models(Duration::from_secs(5)).await;
    released.sort();
    assert_eq!(released, vec![EMB.to_owned(), P9B.to_owned()]);
    let mut unloads = h.unloads();
    unloads.sort();
    assert_eq!(unloads, vec![EMB.to_owned(), P9B.to_owned()]);
    assert!(h.naming(F4B).is_empty());
    assert!(h.asker.questions().is_empty());
    h.check();
}

/// f) Background analyze with a foreign 4B: no question, it waits (`WaitReason::ForeignModel`), is re-checked at
/// 30 s and runs once the 4B has left `/api/ps`.
#[tokio::test(start_paused = true)]
async fn f_background_waits_for_a_foreign_4b() {
    let h = start(Setup {
        loaded: vec![foreign(F4B, false)],
        ..Setup::default()
    })
    .await;
    let t0 = tokio::time::Instant::now();
    let job = h.sched.submit(analyze("analyze"));
    assert!(
        h.wait_status(Duration::from_secs(1), |s| s.waiting_on_foreign
            == vec![F4B.to_owned()])
            .await
    );
    tokio::time::sleep(Duration::from_secs(25)).await;
    assert!(h.naming(F4B).is_empty());
    assert!(h.asker.questions().is_empty());
    h.fake.remove_loaded(F4B);
    let out = job.finish().await.unwrap();
    assert_eq!(out.model, F4B);
    let first = h.naming(F4B)[0].at;
    assert!(first >= t0 + Duration::from_secs(30), "re-checked at 30 s");
    assert!(first < t0 + Duration::from_secs(32));
    assert!(h.asker.questions().is_empty());
    assert!(h.status().waiting_on_foreign.is_empty());
    h.check();
}

/// g) Prewarm with a foreign model on the GPU sends no request.
#[tokio::test]
async fn g_prewarm_never_displaces_a_foreign_gpu_model() {
    let h = start(Setup {
        loaded: vec![foreign(LLAMA, true)],
        ..Setup::default()
    })
    .await;
    h.sched.prewarm(ModelRole::Primary);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(h.model_requests().is_empty());
    assert!(h.asker.questions().is_empty());
    // Prewarming the CPU 4B displaces nothing on the GPU: it loads.
    h.sched.prewarm(ModelRole::Fast);
    assert!(
        h.wait_request(Duration::from_secs(5), |r| model_of(r) == Some(F4B))
            .await
    );
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(h.sink.ours(), vec![F4B.to_owned()]);
    h.check();
}

/// h) An embed batch with a foreign embedder: no request until approved (background defers; an Interactive query
/// asks, and once approved both are served).
#[tokio::test]
async fn h_embed_waits_for_approval_of_a_foreign_embedder() {
    let h = start(Setup {
        loaded: vec![foreign(EMB, false)],
        asker: FakeAsker::new().with_answers(EMB, [FakeAnswer::Allow]),
        ..Setup::default()
    })
    .await;
    let sched = h.sched.clone();
    let background = tokio::spawn(async move {
        sched
            .embed(
                vec!["first note".into(), "second note".into()],
                EmbedKind::Document,
                Priority::Background,
            )
            .await
    });
    assert!(
        h.wait_status(Duration::from_secs(2), |s| s.waiting_on_foreign
            == vec![EMB.to_owned()])
            .await
    );
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(h.naming(EMB).is_empty());
    assert!(h.asker.questions().is_empty());
    let q = h
        .sched
        .embed(
            vec!["what did I write about rivers".into()],
            EmbedKind::Query {
                instruct: "Find notes",
            },
            Priority::Interactive,
        )
        .await
        .unwrap();
    assert_eq!(q.len(), 1);
    assert_eq!(q[0].len(), 512);
    let docs = tokio::time::timeout(Duration::from_secs(5), background)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(docs.len(), 2);
    let reqs = h.naming(EMB);
    assert!(is_unload(&reqs[0]), "the approved unload comes first");
    assert_eq!(h.asker.questions().len(), 1);
    assert_eq!(h.asker.approved(), vec![EMB.to_owned()]);
    // The query carried its instruction.
    let query = reqs
        .iter()
        .find(|r| r.path == "/api/embed" && r.body["input"].to_string().contains("rivers"))
        .unwrap();
    assert!(
        query.body["input"][0]
            .as_str()
            .unwrap()
            .starts_with("Instruct: Find notes\nQuery: ")
    );
    h.check();
}

/// i) A foreign llama3:8b holding VRAM plus an Interactive turn: asks (None), loads without asking (Some(true)),
/// refuses (Some(false)).
#[tokio::test]
async fn i_interactive_turn_next_to_a_foreign_gpu_model() {
    // None: asks, the user says yes.
    let h = start(Setup {
        loaded: vec![foreign(LLAMA, true)],
        asker: FakeAsker::new().with_answers(LLAMA, [FakeAnswer::Allow]),
        ..Setup::default()
    })
    .await;
    h.sched.submit(turn("dialogue")).finish().await.unwrap();
    assert_eq!(h.asker.questions().len(), 1);
    assert_eq!(h.unloads(), vec![LLAMA.to_owned()]);
    h.check();

    // Some(true): no question.
    let h = start(Setup {
        loaded: vec![foreign(LLAMA, true)],
        policy: LanePolicy {
            allow_evict_foreign: Some(true),
            ..policy()
        },
        ..Setup::default()
    })
    .await;
    h.sched.submit(turn("dialogue")).finish().await.unwrap();
    assert!(h.asker.questions().is_empty());
    h.check_with(&[LLAMA.to_owned()]);

    // Some(false): refused, no question, no request for the 9B.
    let h = start(Setup {
        loaded: vec![foreign(LLAMA, true)],
        policy: LanePolicy {
            allow_evict_foreign: Some(false),
            ..policy()
        },
        ..Setup::default()
    })
    .await;
    let err = h.sched.submit(turn("dialogue")).finish().await.unwrap_err();
    assert_eq!(err, foreign_err(LLAMA));
    assert!(h.asker.questions().is_empty());
    assert!(h.model_requests().is_empty());
    h.check();
}

/// i') "Remember" on a yes is honoured for the next question (allow_evict_foreign becomes Some(true)).
#[tokio::test]
async fn i_remembered_yes_stops_asking() {
    let h = start(Setup {
        loaded: vec![foreign(LLAMA, true), foreign(F4B, false)],
        asker: FakeAsker::new()
            .with_answers(LLAMA, [FakeAnswer::Allow])
            .with_remember(true),
        ..Setup::default()
    })
    .await;
    h.sched.submit(turn("dialogue")).finish().await.unwrap();
    assert_eq!(h.asker.questions().len(), 1);
    // The foreign 4B is now displaced without a question (remembered yes).
    let out = h
        .sched
        .submit(job(
            TaskKind::Critic,
            Priority::Interactive,
            &[ModelRole::Fast],
            "critic",
        ))
        .finish()
        .await
        .unwrap();
    assert_eq!(out.model, F4B);
    assert_eq!(h.asker.questions().len(), 1);
    h.check_with(&[LLAMA.to_owned(), F4B.to_owned()]);
}

/// j) `max_loaded = 2`: an unexpected LRU eviction of our embedder sets `eviction_observed`, switches to R6 and lowers
/// the capacity; then the capacity case defers background work.
#[tokio::test]
async fn j_observed_eviction_switches_to_r6_and_lowers_capacity() {
    let h = start(Setup {
        script: OllamaScript {
            models: installed(),
            max_loaded: 2,
            ..OllamaScript::default()
        },
        ..Setup::default()
    })
    .await;
    h.sched
        .embed(
            vec!["a note".into()],
            EmbedKind::Document,
            Priority::Interactive,
        )
        .await
        .unwrap();
    h.sched.submit(turn("dialogue")).finish().await.unwrap();
    assert!(!h.status().eviction_observed);
    // The 4B load pushes the least recently used model (our embedder) out.
    h.sched.submit(analyze("analyze")).finish().await.unwrap();
    assert!(
        h.wait_status(Duration::from_secs(2), |s| s.eviction_observed
            && s.single_gpu_lane)
            .await,
        "{:?}\n{}",
        h.status(),
        dump(&h)
    );
    assert!(!h.sink.ours().contains(&EMB.to_owned()));

    // Capacity is now 2 (the resident count seen): with a foreign model resident, background embedding defers.
    h.fake.add_loaded(foreign(LLAMA, false));
    let before = h.naming(EMB).len();
    let sched = h.sched.clone();
    let bg = tokio::spawn(async move {
        sched
            .embed(
                vec!["later".into()],
                EmbedKind::Document,
                Priority::Background,
            )
            .await
    });
    assert!(
        h.wait_status(Duration::from_secs(2), |s| s.waiting_on_foreign
            == vec![LLAMA.to_owned()])
            .await
    );
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(h.naming(EMB).len(), before);
    bg.abort();
    h.check();
}

/// k) A model that was ours on the old instance is foreign after a takeover.
#[tokio::test]
async fn k_ours_does_not_survive_a_takeover() {
    let h = start(Setup {
        asker: FakeAsker::new().with_answers(P9B, [FakeAnswer::Deny]),
        ..Setup::default()
    })
    .await;
    h.sched.submit(turn("dialogue")).finish().await.unwrap();
    assert_eq!(h.sink.ours(), vec![P9B.to_owned()]);
    h.sink.take_over();
    let resident = h.fake.requests().len();
    h.fake.set_loaded(vec![FakeLoaded {
        context_length: 16384,
        ..foreign(P9B, true)
    }]);
    let err = h.sched.submit(turn("dialogue")).finish().await.unwrap_err();
    assert_eq!(err, foreign_err(P9B));
    assert_eq!(h.asker.questions().len(), 1);
    assert!(
        h.fake.requests()[resident..]
            .iter()
            .all(|r| model_of(r).is_none()),
        "no request named the 9B after the takeover"
    );
    // Quit never touches it either.
    assert!(
        h.sched
            .release_models(Duration::from_secs(2))
            .await
            .is_empty()
    );
    h.check();
}

/// "Ours": a first request cancelled while the model loads is decided by an `/api/ps` re-read.
#[tokio::test]
async fn ours_after_a_cancelled_first_request() {
    let h = start(Setup {
        script: OllamaScript {
            models: installed(),
            replies: vec![(
                "slow".into(),
                vec![
                    cb_testkit::ScriptedReply::Delay(Duration::from_secs(5)),
                    cb_testkit::ScriptedReply::Content("late".into()),
                ],
            )],
            ..OllamaScript::default()
        },
        ..Setup::default()
    })
    .await;
    let job = h.sched.submit(turn("slow"));
    assert!(
        h.wait_request(Duration::from_secs(2), |r| model_of(r) == Some(P9B))
            .await
    );
    tokio::time::sleep(Duration::from_millis(100)).await;
    drop(job);
    // The ticket re-reads /api/ps: resident with our num_ctx and absent before -> ours.
    let mut ok = false;
    for _ in 0..100 {
        if h.sink.ours() == vec![P9B.to_owned()] && h.status().lanes[0].running.is_none() {
            ok = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(ok, "ours after the re-read: {:?}", h.sink.ours());
    assert_eq!(
        h.sched.release_models(Duration::from_secs(2)).await,
        vec![P9B.to_owned()]
    );
    h.check();
}

/// "Ours": a resident copy loaded with another context by another client is foreign even though the name matches.
#[tokio::test]
async fn ours_a_same_name_copy_from_another_client_is_foreign() {
    let h = start(Setup {
        loaded: vec![foreign(F4B, false)],
        ..Setup::default()
    })
    .await;
    // Interactive 4B work asks (dismissed -> refused); nothing is sent to the foreign copy.
    let err = h
        .sched
        .submit(job(
            TaskKind::Critic,
            Priority::Interactive,
            &[ModelRole::Fast],
            "critic",
        ))
        .finish()
        .await
        .unwrap_err();
    assert_eq!(err, foreign_err(F4B));
    assert!(h.naming(F4B).is_empty());
    h.check();
}
