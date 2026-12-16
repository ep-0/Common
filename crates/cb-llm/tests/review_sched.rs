//! Adversarial review tests for the scheduler (DESIGN §6.2, §7.3, §7.4). Each test demonstrates a defect found in
//! review; they are expected to FAIL until the scheduler is fixed.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)]

#[path = "it/common.rs"]
mod common;

use std::sync::atomic::Ordering;
use std::time::Duration;

use cb_llm::EmbedKind;
use cb_testkit::{OllamaScript, ScriptedReply};
use cb_types::{ModelRole, Priority, TaskKind};

use common::*;

/// gate.rs `after_load` / `detect_evictions`: the "pre" snapshot is the one taken at admission, and the runner calls
/// `LoadTicket::finish` only after the WHOLE stream ended. Any foreign model its owner unloads while our (slow, CPU)
/// job generates is then counted as an eviction caused by our load: R6 for the whole session, and the assumed
/// capacity drops to the count seen (1 here), after which background work defers whenever any foreign model is
/// resident. §6.2 only counts a model that vanished "right after one of our loads".
#[tokio::test(start_paused = true)]
#[ignore = "review finding (unfixed, prototype): see the test body"]
async fn review_a_foreign_model_its_owner_unloads_during_our_job_is_not_an_eviction() {
    let mut script = OllamaScript {
        models: installed(),
        ..OllamaScript::default()
    };
    script.replies.push((
        "long-analyze".into(),
        vec![
            ScriptedReply::Delay(Duration::from_secs(40)),
            ScriptedReply::Content("done".into()),
        ],
    ));
    let h = start(Setup {
        script,
        loaded: vec![foreign(LLAMA, true)],
        ..Setup::default()
    })
    .await;
    let job = h.sched.submit(analyze("long-analyze"));
    assert!(
        h.wait_request(Duration::from_secs(5), |r| is_generating_chat(r)
            && model_of(r) == Some(F4B))
            .await
    );
    // Our CPU 4B job runs for 40 s; 10 s in, the other app unloads its own model (its user closed it).
    tokio::time::sleep(Duration::from_secs(10)).await;
    h.fake.remove_loaded(LLAMA);
    job.finish().await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let st = h.status();

    // The consequence of the lowered capacity: with the other app's model back (on the CPU this time), a background
    // embedding (which would make 3 resident models, within the real capacity of 3) waits for the session.
    h.fake.add_loaded(foreign(LLAMA, false));
    let emb = tokio::time::timeout(
        Duration::from_secs(10),
        h.sched
            .embed(vec!["x".into()], EmbedKind::Document, Priority::Background),
    )
    .await;
    assert!(
        !st.eviction_observed && !st.single_gpu_lane && emb.is_ok(),
        "eviction_observed={} single_gpu_lane={} background embed finished={} (a normal unload by another client \
         was taken for an eviction caused by our load)\n{}",
        st.eviction_observed,
        st.single_gpu_lane,
        emb.is_ok(),
        dump(&h)
    );
    h.check();
}

/// calibrate.rs `probe_co_residency`: "before" is read with whatever CPU models are already resident. When enrichment
/// has already loaded our 4B (the normal state when the user runs the probe from Settings, or right after first-run
/// calibration once enrichment started), the Primary's ratio is already the co-resident one, so before == after and
/// the probe passes vacuously; R6 is never set although the Primary loses 13 points next to the CPU models.
#[tokio::test]
#[ignore = "review finding (unfixed, prototype): see the test body"]
async fn review_probe_with_the_cpu_models_already_resident_detects_nothing() {
    let mut fp = footprint(P9B, 16384, 7_600_000_000, 0.837, 33.5);
    fp.size_vram_shared = Some((7_600_000_000_f64 * 0.70) as u64);
    let mut script = OllamaScript {
        models: installed(),
        ..OllamaScript::default()
    };
    script.replies.push((
        "cb-calibrate".into(),
        vec![ScriptedReply::Content(
            (0..60)
                .map(|i| format!("t{i}"))
                .collect::<Vec<_>>()
                .join(" "),
        )],
    ));
    let h = start(Setup {
        script,
        footprints: vec![fp],
        ..Setup::default()
    })
    .await;
    // Enrichment ran: our 4B and our embedder are resident.
    h.sched.submit(analyze("analyze")).finish().await.unwrap();
    h.sched
        .embed(vec!["a".into()], EmbedKind::Document, Priority::Background)
        .await
        .unwrap();
    assert_eq!(h.sink.ours(), vec![EMB.to_owned(), F4B.to_owned()]);

    let report = h.sched.probe_co_residency().await.unwrap();
    assert!(
        !report.ok && h.status().single_gpu_lane,
        "the Primary alone sits at 0.837 and at 0.70 next to the CPU models, but the probe measured \
         before={} after={} ok={}",
        report.primary_ratio_before,
        report.primary_ratio_after,
        report.ok
    );
    h.check();
}

/// deep.rs `deep_watchdog` -> `close_deep` -> `drain(&[Gpu])`: the drain lets Interactive jobs finish, so when free RAM
/// falls below 2 GB while a Deep reply is being generated (the usual moment: Deep is what eats the RAM), Deep stays
/// loaded until that reply ends — at 15 tok/s, minutes of a swapping PC. §7.3: "below 2 GB it is unloaded".
#[tokio::test(start_paused = true)]
#[ignore = "review finding (unfixed, prototype): see the test body"]
async fn review_the_deep_ram_watchdog_does_not_wait_for_a_long_deep_reply() {
    let mut script = OllamaScript {
        models: installed(),
        ..OllamaScript::default()
    };
    script.replies.push((
        "deep-long".into(),
        vec![
            ScriptedReply::Delay(Duration::from_secs(180)),
            ScriptedReply::Content("finally".into()),
        ],
    ));
    let h = start(Setup {
        script,
        ..Setup::default()
    })
    .await;
    h.sched.enter_deep().await.unwrap();
    let deep_job = h.sched.submit(job(
        TaskKind::DialogueTurn,
        Priority::Interactive,
        &[ModelRole::Deep],
        "deep-long",
    ));
    assert!(
        h.wait_request(Duration::from_secs(5), |r| is_generating_chat(r)
            && model_of(r) == Some(DEEP))
            .await
    );
    // Free RAM collapses while Deep generates.
    h.ram.store(GIB, Ordering::SeqCst);
    let closed = h
        .wait_status(Duration::from_secs(20), |s| !s.deep_active)
        .await;
    assert!(
        closed && h.unloads().contains(&DEEP.to_owned()),
        "free RAM has been below 2 GB for 20 s, yet Deep is still loaded (deep_active={}), waiting for the reply \
         to finish",
        h.status().deep_active
    );
    drop(deep_job);
    h.check();
}
