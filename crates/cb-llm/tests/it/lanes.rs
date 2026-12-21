//! The lane rules of DESIGN §6.2: three concurrent lanes, R1 preemption (and its latency), R2, R2a, R2b, R6, R7,
//! `Restarted`, family affinity and aging, host gating, cancellation, retries and profile switches.

use std::time::Duration;

use cb_llm::{EmbedKind, GenEvent, LanePolicy, LlmError};
use cb_testkit::{OllamaScript, ScriptedReply};
use cb_types::{
    Attention, DialogueId, HostState, JobOwner, Lane, ModelProfile, ModelRole, Priority, TaskKind,
};
use tokio::time::Instant;

use crate::common::*;

fn words(n: usize) -> String {
    (0..n)
        .map(|i| format!("w{i}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn script(replies: Vec<(&str, Vec<ScriptedReply>)>, tokens_per_s: f32) -> OllamaScript {
    OllamaScript {
        models: installed(),
        replies: replies
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect(),
        tokens_per_s,
        ..OllamaScript::default()
    }
}

/// The time of the first generating chat request whose system prompt carries `key`.
fn first_chat(h: &H, key: &str) -> Option<Instant> {
    h.fake
        .requests()
        .iter()
        .find(|r| is_generating_chat(r) && system_of(r).contains(key))
        .map(|r| r.at)
}

/// Three lanes run at once, and an embedding is never queued behind the 4B.
#[tokio::test]
async fn three_lanes_run_concurrently() {
    let h = start(Setup {
        script: script(
            vec![
                (
                    "gpu-job",
                    vec![
                        ScriptedReply::Delay(Duration::from_millis(800)),
                        ScriptedReply::Content("gpu done".into()),
                    ],
                ),
                (
                    "cpu-job",
                    vec![
                        ScriptedReply::Delay(Duration::from_millis(800)),
                        ScriptedReply::Content("cpu done".into()),
                    ],
                ),
            ],
            1000.0,
        ),
        ..Setup::default()
    })
    .await;
    let t0 = Instant::now();
    let gpu = h.sched.submit(turn("gpu-job"));
    let cpu = h.sched.submit(analyze("cpu-job"));
    tokio::time::sleep(Duration::from_millis(100)).await;
    let v = h
        .sched
        .embed(
            vec!["a".into(), "b".into()],
            EmbedKind::Document,
            Priority::Background,
        )
        .await
        .unwrap();
    assert_eq!(v.len(), 2);
    assert!(
        t0.elapsed() < Duration::from_millis(700),
        "the embedding did not wait for the 4B"
    );
    let (g, c) = tokio::join!(gpu.finish(), cpu.finish());
    assert_eq!(g.unwrap().lane, Lane::Gpu);
    assert_eq!(c.unwrap().lane, Lane::Cpu);
    assert!(
        t0.elapsed() < Duration::from_millis(1500),
        "the GPU and CPU jobs overlapped"
    );
    h.check();
}

/// R1: an Interactive job preempts background work on its lane in under 100 ms; the preempted job restarts later
/// with `Restarted` and completes.
#[tokio::test]
async fn r1_preemption_is_fast_and_the_job_restarts() {
    let h = start(Setup {
        script: script(
            vec![("annotate", vec![ScriptedReply::Content(words(60))])],
            40.0,
        ),
        policy: LanePolicy {
            gpu_reservation_secs: 0,
            ..policy()
        },
        ..Setup::default()
    })
    .await;
    let bg = h.sched.submit(job(
        TaskKind::Annotate,
        Priority::Background,
        &[ModelRole::Primary],
        "annotate",
    ));
    // Wait until it streams.
    loop {
        match bg.events.recv().await.unwrap() {
            GenEvent::Content(_) => break,
            _ => continue,
        }
    }
    let t0 = std::time::Instant::now();
    let fg = h.sched.submit(turn("dialogue"));
    loop {
        if let GenEvent::Started { lane, .. } = fg.events.recv().await.unwrap() {
            assert_eq!(lane, Lane::Gpu);
            break;
        }
    }
    let latency = t0.elapsed();
    assert!(
        latency < Duration::from_millis(100),
        "preemption took {latency:?}"
    );
    fg.finish().await.unwrap();
    let mut restarted = false;
    while let Ok(ev) = bg.events.recv().await {
        match ev {
            GenEvent::Restarted { lane } => {
                assert_eq!(lane, Lane::Gpu);
                restarted = true;
            }
            GenEvent::Done(_) => break,
            _ => {}
        }
    }
    assert!(restarted);
    let out = bg.finish().await.unwrap();
    assert_eq!(out.text, words(60));
    assert!(
        h.fake.disconnects() >= 1,
        "the preempted stream was dropped"
    );
    h.check();
}

/// R2: after a dialogue turn the GPU stays reserved for 120 s: background GPU work waits, CPU work does not.
#[tokio::test(start_paused = true)]
async fn r2_reserves_the_gpu_for_120_s() {
    let h = start(Setup::default()).await;
    h.sched.submit(turn("dialogue")).finish().await.unwrap();
    let t_end = Instant::now();
    let annotate = h.sched.submit(job(
        TaskKind::Annotate,
        Priority::Background,
        &[ModelRole::Primary],
        "annotate",
    ));
    let cpu = h.sched.submit(analyze("analyze"));
    cpu.finish().await.unwrap();
    assert!(
        Instant::now() < t_end + Duration::from_secs(5),
        "CPU work is not reserved"
    );
    annotate.finish().await.unwrap();
    let started = first_chat(&h, "annotate").unwrap();
    assert!(
        started >= t_end + Duration::from_secs(120),
        "{:?}",
        started - t_end
    );
    assert!(started < t_end + Duration::from_secs(122));
    h.check();
}

/// R2: Composing holds the reservation (and R2a) for as long as it lasts.
#[tokio::test(start_paused = true)]
async fn r2_composing_holds_the_gpu() {
    let h = start(Setup {
        policy: LanePolicy {
            gpu_reservation_secs: 0,
            ..policy()
        },
        ..Setup::default()
    })
    .await;
    h.sched.set_attention(Attention::Composing {
        dialogue: DialogueId::new(),
    });
    let t0 = Instant::now();
    let annotate = h.sched.submit(job(
        TaskKind::Annotate,
        Priority::Background,
        &[ModelRole::Primary],
        "annotate",
    ));
    tokio::time::sleep(Duration::from_secs(300)).await;
    assert!(first_chat(&h, "annotate").is_none());
    h.sched.set_attention(Attention::Idle);
    annotate.finish().await.unwrap();
    assert!(first_chat(&h, "annotate").unwrap() >= t0 + Duration::from_secs(300));
    h.check();
}

/// R2a: the GPU lane yields for 2 s after an Interactive job (with no R2 window configured).
#[tokio::test(start_paused = true)]
async fn r2a_anticipatory_yield() {
    let h = start(Setup {
        policy: LanePolicy {
            gpu_reservation_secs: 0,
            ..policy()
        },
        ..Setup::default()
    })
    .await;
    h.sched.submit(turn("dialogue")).finish().await.unwrap();
    let t_end = Instant::now();
    h.sched
        .submit(job(
            TaskKind::Annotate,
            Priority::Background,
            &[ModelRole::Primary],
            "annotate",
        ))
        .finish()
        .await
        .unwrap();
    let started = first_chat(&h, "annotate").unwrap();
    assert!(started >= t_end + Duration::from_secs(2));
    assert!(started < t_end + Duration::from_secs(3));
    h.check();
}

/// R2b: with `pause_cpu_lane_during_dialogue`, the CPU lane starts nothing while an Interactive job runs on the GPU.
#[tokio::test]
async fn r2b_cpu_yield_during_dialogue() {
    let h = start(Setup {
        script: script(
            vec![(
                "slow-turn",
                vec![
                    ScriptedReply::Delay(Duration::from_millis(500)),
                    ScriptedReply::Content("ok".into()),
                ],
            )],
            1000.0,
        ),
        policy: LanePolicy {
            pause_cpu_lane_during_dialogue: true,
            ..policy()
        },
        ..Setup::default()
    })
    .await;
    let fg = h.sched.submit(turn("slow-turn"));
    assert!(
        h.wait_request(Duration::from_secs(2), |r| is_generating_chat(r)
            && system_of(r).contains("slow-turn"))
            .await
    );
    let bg = h.sched.submit(analyze("analyze"));
    fg.finish().await.unwrap();
    let fg_done = Instant::now();
    bg.finish().await.unwrap();
    let started = first_chat(&h, "analyze").unwrap();
    assert!(
        started + Duration::from_millis(50) >= fg_done,
        "the 4B waited for the turn"
    );
    h.check();
}

/// R6: one slot for both chat lanes; an Interactive job preempts background work on either.
#[tokio::test]
async fn r6_single_gpu_lane() {
    let h = start(Setup {
        script: script(
            vec![
                ("bg-cpu", vec![ScriptedReply::Content(words(40))]),
                ("bg-gpu", vec![ScriptedReply::Content("annotated".into())]),
            ],
            40.0,
        ),
        policy: LanePolicy {
            single_gpu_lane: true,
            gpu_reservation_secs: 0,
            ..policy()
        },
        ..Setup::default()
    })
    .await;
    assert!(h.status().single_gpu_lane);
    let cpu = h.sched.submit(analyze("bg-cpu"));
    loop {
        if let GenEvent::Content(_) = cpu.events.recv().await.unwrap() {
            break;
        }
    }
    // A background GPU job does not run beside it.
    let gpu = h.sched.submit(job(
        TaskKind::Annotate,
        Priority::Background,
        &[ModelRole::Primary],
        "bg-gpu",
    ));
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(first_chat(&h, "bg-gpu").is_none());
    // An Interactive turn preempts the CPU job.
    let fg = h.sched.submit(turn("dialogue"));
    let t0 = std::time::Instant::now();
    fg.finish().await.unwrap();
    assert!(
        t0.elapsed() < Duration::from_millis(900),
        "the turn did not wait for the 4B"
    );
    let out = cpu.finish().await.unwrap();
    assert_eq!(out.text, words(40));
    gpu.finish().await.unwrap();
    h.check();
}

/// R7: both roles run the 4B with GPU load options (never `num_gpu: 0`); leaving R7 unloads our 4B first.
#[tokio::test]
async fn r7_single_model_mode() {
    let (p, pol) = r7_profiles();
    let h = start(Setup {
        profiles: p,
        policy: pol,
        ..Setup::default()
    })
    .await;
    assert!(h.status().single_model_mode);
    let a = h.sched.submit(analyze("analyze")).finish().await.unwrap();
    assert_eq!((a.model.as_str(), a.lane), (F4B, Lane::Gpu));
    let t = h.sched.submit(turn("dialogue")).finish().await.unwrap();
    assert_eq!((t.model.as_str(), t.lane), (F4B, Lane::Gpu));
    for r in h.naming(F4B) {
        assert_ne!(
            r.body["options"]["num_gpu"],
            serde_json::json!(0),
            "{:?}",
            r.body
        );
    }
    assert!(h.naming(P9B).is_empty());
    let before = h.fake.requests().len();
    h.sched.update_profiles(profiles(), policy()).await;
    let after = &h.fake.requests()[before..];
    assert!(
        after
            .iter()
            .any(|r| is_unload(r) && model_of(r) == Some(F4B))
    );
    let out = h.sched.submit(analyze("analyze")).finish().await.unwrap();
    assert_eq!(out.lane, Lane::Cpu);
    let last = h.naming(F4B).pop().unwrap();
    assert_eq!(last.body["options"]["num_gpu"], serde_json::json!(0));
    h.check();
}

/// Family affinity: with equal priority, the lane prefers the family it ran last.
#[tokio::test]
async fn family_affinity_orders_equal_priorities() {
    let h = start(Setup {
        script: script(
            vec![(
                "first",
                vec![
                    ScriptedReply::Delay(Duration::from_millis(300)),
                    ScriptedReply::Content("x".into()),
                ],
            )],
            1000.0,
        ),
        ..Setup::default()
    })
    .await;
    let mut a = analyze("first");
    a.family = "analyze";
    let first = h.sched.submit(a);
    assert!(
        h.wait_request(Duration::from_secs(2), |r| is_generating_chat(r)
            && system_of(r).contains("first"))
            .await
    );
    let mut other = analyze("other-family");
    other.family = "gloss";
    let mut same = analyze("same-family");
    same.family = "analyze";
    let other = h.sched.submit(other);
    let same = h.sched.submit(same);
    first.finish().await.unwrap();
    same.finish().await.unwrap();
    other.finish().await.unwrap();
    assert!(
        first_chat_index(&h, "same-family").unwrap()
            < first_chat_index(&h, "other-family").unwrap(),
        "{}",
        dump(&h)
    );
    h.check();
}

/// Aging: a background job waiting 60 s gains a level and is no longer starved by newer UserVisible work.
#[tokio::test(start_paused = true)]
async fn aging_prevents_starvation() {
    let h = start(Setup {
        script: script(
            vec![(
                "long",
                vec![
                    ScriptedReply::Delay(Duration::from_secs(70)),
                    ScriptedReply::Content("x".into()),
                ],
            )],
            1000.0,
        ),
        ..Setup::default()
    })
    .await;
    let mut long = analyze("long");
    long.family = "x";
    let long = h.sched.submit(long);
    tokio::time::sleep(Duration::from_millis(100)).await;
    let mut old = analyze("old-bg");
    old.family = "b";
    let old = h.sched.submit(old);
    tokio::time::sleep(Duration::from_secs(65)).await;
    let mut newer = job(
        TaskKind::Gloss,
        Priority::UserVisible,
        &[ModelRole::Fast],
        "new-uv",
    );
    newer.family = "u";
    let newer = h.sched.submit(newer);
    long.finish().await.unwrap();
    old.finish().await.unwrap();
    newer.finish().await.unwrap();
    assert!(
        first_chat_index(&h, "old-bg").unwrap() < first_chat_index(&h, "new-uv").unwrap(),
        "{}",
        dump(&h)
    );
    h.check();
}

/// Without aging, UserVisible work goes first.
#[tokio::test(start_paused = true)]
async fn priority_orders_the_queue() {
    let h = start(Setup {
        script: script(
            vec![(
                "long",
                vec![
                    ScriptedReply::Delay(Duration::from_secs(5)),
                    ScriptedReply::Content("x".into()),
                ],
            )],
            1000.0,
        ),
        ..Setup::default()
    })
    .await;
    let long = h.sched.submit(analyze("long"));
    tokio::time::sleep(Duration::from_millis(100)).await;
    let old = h.sched.submit(analyze("old-bg"));
    let newer = h.sched.submit(job(
        TaskKind::Gloss,
        Priority::UserVisible,
        &[ModelRole::Fast],
        "new-uv",
    ));
    long.finish().await.unwrap();
    old.finish().await.unwrap();
    newer.finish().await.unwrap();
    assert!(
        first_chat_index(&h, "new-uv").unwrap() < first_chat_index(&h, "old-bg").unwrap(),
        "{}",
        dump(&h)
    );
    h.check();
}

/// Host gating: jobs wait while the host is probing and fail when it is not installed.
#[tokio::test]
async fn host_state_gates_dispatch() {
    let h = start(Setup {
        host: HostState::Probing,
        ..Setup::default()
    })
    .await;
    let job = h.sched.submit(turn("dialogue"));
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(h.model_requests().is_empty());
    h.host
        .send(HostState::External {
            version: "0.40.22".into(),
        })
        .unwrap();
    job.finish().await.unwrap();
    h.host.send(HostState::NotInstalled).unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    let err = h.sched.submit(turn("dialogue")).finish().await.unwrap_err();
    assert!(matches!(err, LlmError::Unavailable(_)), "{err:?}");
    h.check();
}

/// Cancellation: `cancel_owner` ends queued and running jobs; a dropped handle cancels.
#[tokio::test]
async fn cancel_owner_ends_queued_and_running_jobs() {
    let h = start(Setup {
        script: script(
            vec![(
                "slow",
                vec![
                    ScriptedReply::Delay(Duration::from_secs(5)),
                    ScriptedReply::Content("x".into()),
                ],
            )],
            1000.0,
        ),
        ..Setup::default()
    })
    .await;
    let owner = JobOwner::Dialogue(DialogueId::new());
    let mut a = analyze("slow");
    a.owner = owner;
    let mut b = analyze("slow");
    b.owner = owner;
    let a = h.sched.submit(a);
    let b = h.sched.submit(b);
    assert!(
        h.wait_request(Duration::from_secs(2), is_generating_chat)
            .await
    );
    let t0 = std::time::Instant::now();
    h.sched.cancel_owner(owner);
    assert_eq!(a.finish().await.unwrap_err(), LlmError::Cancelled);
    assert_eq!(b.finish().await.unwrap_err(), LlmError::Cancelled);
    assert!(t0.elapsed() < Duration::from_millis(500));
    // The lane is free again.
    h.sched.submit(analyze("quick")).finish().await.unwrap();
    h.check();
}

/// Transient errors are retried (1 s backoff); a context overflow is refused before anything is sent.
#[tokio::test]
async fn transient_errors_retry_and_overflow_is_refused() {
    let h = start(Setup {
        script: script(
            vec![(
                "flaky",
                vec![
                    ScriptedReply::MidStreamError("runner crashed".into()),
                    ScriptedReply::Content("recovered".into()),
                ],
            )],
            1000.0,
        ),
        ..Setup::default()
    })
    .await;
    let out = h.sched.submit(analyze("flaky")).finish().await.unwrap();
    assert_eq!(out.text, "recovered");
    let mut big = analyze("big");
    big.messages
        .push(cb_types::ChatMessage::user("x".repeat(200_000)));
    let err = h.sched.submit(big).finish().await.unwrap_err();
    assert!(
        matches!(err, LlmError::ContextOverflow { limit: 8192, .. }),
        "{err:?}"
    );
    assert!(first_chat(&h, "big").is_none());
    h.check();
}

/// What is sent while the installed models are still being listed goes to the model that is chosen then, not to the one
/// in the settings, which may not be on this PC.
#[tokio::test]
async fn work_waits_until_the_models_are_chosen() {
    let h = start(Setup::default()).await;
    h.sched.wait_for_models();
    let waiting = h.sched.submit(turn("dialogue"));
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(h.fake.requests().iter().all(|r| !is_generating_chat(r)), "{}", dump(&h));
    let (p, pol) = r7_profiles();
    h.sched.update_profiles(p, pol).await;
    h.sched.models_chosen();
    assert_eq!(waiting.finish().await.unwrap().model, F4B);
    assert!(h.naming(P9B).is_empty());
}

/// Embeddings have a queue of their own: it goes on by itself then, and not only when the next text comes.
#[tokio::test]
async fn embeddings_wait_for_the_models_too_and_then_go_on() {
    let h = start(Setup::default()).await;
    h.sched.wait_for_models();
    let sched = h.sched.clone();
    let waiting = tokio::spawn(async move { sched.embed(vec!["x".into()], EmbedKind::Document, Priority::Background).await });
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(!waiting.is_finished());
    h.sched.models_chosen();
    let vectors = tokio::time::timeout(Duration::from_secs(10), waiting).await.expect("it goes on by itself");
    assert_eq!(vectors.unwrap().unwrap().len(), 1);
}

/// A profile change unloads our copy before the new options are used, so the invariants hold per segment.
#[tokio::test]
async fn update_profiles_unloads_ours_before_switching() {
    let h = start(Setup::default()).await;
    h.sched.submit(turn("dialogue")).finish().await.unwrap();
    let mut p = profiles();
    p.primary = ModelProfile {
        num_ctx: 12288,
        ..ModelProfile::recommended_primary()
    };
    h.sched.update_profiles(p, policy()).await;
    assert_eq!(h.unloads(), vec![P9B.to_owned()]);
    h.sched.submit(turn("dialogue")).finish().await.unwrap();
    let last = h.naming(P9B).pop().unwrap();
    assert_eq!(last.body["options"]["num_ctx"], serde_json::json!(12288));
    h.check();
}

/// Shutdown refuses new work and ends queued work.
#[tokio::test]
async fn shutdown_refuses_work() {
    let h = start(Setup {
        host: HostState::Probing,
        ..Setup::default()
    })
    .await;
    let queued = h.sched.submit(turn("dialogue"));
    h.sched.shutdown().await;
    assert_eq!(queued.finish().await.unwrap_err(), LlmError::ShuttingDown);
    assert_eq!(
        h.sched.submit(turn("dialogue")).finish().await.unwrap_err(),
        LlmError::ShuttingDown
    );
    assert_eq!(
        h.sched
            .embed(vec!["x".into()], EmbedKind::Document, Priority::Interactive)
            .await
            .unwrap_err(),
        LlmError::ShuttingDown
    );
    h.check();
}

/// Embeddings batch: concurrent callers share one `/api/embed` request (up to 32 texts, 50 ms window).
#[tokio::test]
async fn embeddings_are_batched() {
    let h = start(Setup::default()).await;
    let (a, b) = tokio::join!(
        h.sched.embed(
            vec!["one".into(), "two".into()],
            EmbedKind::Document,
            Priority::Background
        ),
        h.sched.embed(
            vec!["three".into()],
            EmbedKind::Document,
            Priority::Background
        ),
    );
    assert_eq!(a.unwrap().len(), 2);
    assert_eq!(b.unwrap().len(), 1);
    let embeds: Vec<_> = h
        .naming(EMB)
        .into_iter()
        .filter(|r| {
            r.path == "/api/embed" && r.body["input"].as_array().is_some_and(|i| !i.is_empty())
        })
        .collect();
    assert_eq!(embeds.len(), 1);
    assert_eq!(embeds[0].body["input"].as_array().unwrap().len(), 3);
    assert_eq!(embeds[0].body["truncate"], serde_json::json!(true));
    let many: Vec<String> = (0..40).map(|i| format!("text {i}")).collect();
    assert_eq!(
        h.sched
            .embed(many, EmbedKind::Document, Priority::Background)
            .await
            .unwrap()
            .len(),
        40
    );
    h.check();
}

/// Entering R7 releases our 9B (no profile uses it), so the GPU 4B load that follows is never a swap (R4).
#[tokio::test]
async fn entering_r7_releases_our_primary() {
    // No R2 window: the background job below may use the GPU right after the turn (R2a's 2 s still apply).
    let h = start(Setup {
        policy: LanePolicy {
            gpu_reservation_secs: 0,
            ..policy()
        },
        ..Setup::default()
    })
    .await;
    h.sched.submit(turn("dialogue")).finish().await.unwrap();
    assert_eq!(h.sink.ours(), vec![P9B.to_owned()]);
    let (p, pol) = r7_profiles();
    h.sched
        .update_profiles(
            p,
            LanePolicy {
                gpu_reservation_secs: 0,
                ..pol
            },
        )
        .await;
    assert_eq!(h.unloads(), vec![P9B.to_owned()]);
    let out = h.sched.submit(analyze("analyze")).finish().await.unwrap();
    assert_eq!((out.model.as_str(), out.lane), (F4B, Lane::Gpu));
    assert!(!h.status().eviction_observed);
    h.check();
}

/// R2 reserves the GPU for dialogue only: an Interactive critique in the editor does not hold it for 120 s.
#[tokio::test(start_paused = true)]
async fn critique_does_not_reserve_the_gpu() {
    let h = start(Setup::default()).await;
    h.sched
        .submit(job(
            TaskKind::Critic,
            Priority::Interactive,
            &[ModelRole::Primary],
            "critic",
        ))
        .finish()
        .await
        .unwrap();
    let t_end = Instant::now();
    h.sched
        .submit(job(
            TaskKind::Annotate,
            Priority::Background,
            &[ModelRole::Primary],
            "annotate",
        ))
        .finish()
        .await
        .unwrap();
    // Only R2a's 2 s yield applies.
    assert!(first_chat(&h, "annotate").unwrap() < t_end + Duration::from_secs(5));
    h.check();
}

/// Somebody who asks for a critical reading just after a reply does not wait for the two minutes after a conversation.
#[tokio::test(start_paused = true)]
async fn a_critical_reading_waits_for_a_moment_after_a_reply() {
    let h = start(Setup::default()).await;
    h.sched.submit(turn("dialogue")).finish().await.unwrap();
    let t = Instant::now();
    let critic = job(TaskKind::Critic, Priority::UserVisible, &[ModelRole::Primary], "critic");
    h.sched.submit(critic).finish().await.unwrap();
    assert!(t.elapsed() < Duration::from_secs(10), "it waited for a moment only");
    h.check();
}

/// Notes are done by the Fast model on the graphics card, and one that somebody just wrote does not wait for the two
/// minutes after a conversation. While the Primary is loaded for that conversation, the note uses it.
#[tokio::test(start_paused = true)]
async fn a_new_note_uses_one_model_and_swaps_none_during_a_conversation() {
    let mut p = profiles();
    p.fast = ModelProfile { lane: Lane::Gpu, num_gpu: None, ..p.fast };
    let h = start(Setup {
        profiles: p,
        policy: LanePolicy { fast_on_gpu: true, ..policy() },
        ..Setup::default()
    })
    .await;
    let note = |key: &str| {
        let mut j = job(TaskKind::Analyze, Priority::UserVisible, &[ModelRole::Fast, ModelRole::Primary], key);
        j.owner = JobOwner::Entry(cb_types::EntryId::new());
        j
    };
    let out = h.sched.submit(note("first")).finish().await.unwrap();
    assert_eq!((out.model.as_str(), out.lane), (F4B, Lane::Gpu));

    h.sched.submit(turn("dialogue")).finish().await.unwrap();
    let t = Instant::now();
    let out = h.sched.submit(note("second")).finish().await.unwrap();
    assert_eq!((out.model.as_str(), out.lane), (P9B, Lane::Gpu));
    assert!(t.elapsed() < Duration::from_secs(10), "it waited for a moment only");
    h.check();
}
