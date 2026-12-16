//! Calibration by throughput floor, the co-residency probe, relative spill detection and NUM_PARALLEL inflation
//! (R6), and Deep mode (RAM gate, exclusivity, watchdog) — DESIGN §7.3, §6.2, §12.

use std::sync::atomic::Ordering;
use std::time::Duration;

use cb_llm::{EmbedKind, LlmError};
use cb_testkit::{FakeFootprint, OllamaScript, ScriptedReply};
use cb_types::{ModelRole, Priority, TaskKind};

use crate::common::*;

const S16: u64 = 7_600_000_000;
const S12: u64 = 7_400_000_000;
const S8: u64 = 7_200_000_000;

/// The §12 calibration footprints: ratios 0.837 / 0.856 / 0.877 at 33.5 / 36.9 / 39.6 tok/s.
fn primary_footprints() -> Vec<FakeFootprint> {
    vec![
        footprint(P9B, 16384, S16, 0.837, 33.5),
        footprint(P9B, 12288, S12, 0.856, 36.9),
        footprint(P9B, 8192, S8, 0.877, 39.6),
    ]
}

fn calibration_script() -> OllamaScript {
    OllamaScript {
        models: installed(),
        replies: vec![(
            "cb-calibrate".into(),
            vec![ScriptedReply::Content(
                (0..120)
                    .map(|i| format!("t{i}"))
                    .collect::<Vec<_>>()
                    .join(" "),
            )],
        )],
        ..OllamaScript::default()
    }
}

fn close(a: f32, b: f32, tol: f32) -> bool {
    (a - b).abs() <= tol
}

/// Floor 25: 16384 is chosen after one measurement, with its partial offload (0.837) as the baseline.
#[tokio::test]
async fn calibration_floor_25_picks_16384_after_one_measurement() {
    let h = start(Setup {
        script: calibration_script(),
        footprints: primary_footprints(),
        ..Setup::default()
    })
    .await;
    let cal = h.sched.calibrate_primary(25.0).await.unwrap();
    assert_eq!(cal.measurements.len(), 1);
    assert_eq!(cal.chosen_num_ctx, 16384);
    assert!(close(cal.vram_ratio, 0.837, 0.001), "{}", cal.vram_ratio);
    assert!(close(cal.tokens_per_s, 33.5, 0.5), "{}", cal.tokens_per_s);
    assert!(
        cal.measurements[0].size_vram < cal.measurements[0].size,
        "partial offload accepted"
    );
    assert_eq!(cal.model, P9B);
    assert_eq!(cal.host_mode, "external");
    // Every measurement request was a plain, non-thinking chat with our profile's options.
    for r in h.naming(P9B).iter().filter(|r| is_generating_chat(r)) {
        assert_eq!(r.body["think"], serde_json::json!(false));
        assert_eq!(r.body["options"]["num_ctx"], serde_json::json!(16384));
    }
    h.check();
}

/// Floor 40: all three contexts are measured; none meets the floor, so 8192 is chosen (with a warning).
#[tokio::test]
async fn calibration_floor_40_measures_all_and_falls_back_to_8192() {
    let h = start(Setup {
        script: calibration_script(),
        footprints: primary_footprints(),
        ..Setup::default()
    })
    .await;
    let cal = h.sched.calibrate_primary(40.0).await.unwrap();
    let ctxs: Vec<u32> = cal.measurements.iter().map(|m| m.num_ctx).collect();
    assert_eq!(ctxs, vec![16384, 12288, 8192]);
    let ratios: Vec<f32> = cal.measurements.iter().map(|m| m.vram_ratio).collect();
    assert!(
        close(ratios[0], 0.837, 0.001)
            && close(ratios[1], 0.856, 0.001)
            && close(ratios[2], 0.877, 0.001)
    );
    let speeds: Vec<f32> = cal.measurements.iter().map(|m| m.decode_tok_s).collect();
    assert!(
        close(speeds[0], 33.5, 0.5) && close(speeds[1], 36.9, 0.5) && close(speeds[2], 39.6, 0.5)
    );
    assert_eq!(cal.chosen_num_ctx, 8192);
    // Each context after the first was preceded by an unload of our copy (one segment per context).
    assert_eq!(h.unloads(), vec![P9B.to_owned(), P9B.to_owned()]);
    h.check();
}

/// The co-residency probe: a Primary ratio drop above 5 points fails it (R6), a decode slowdown above 15% sets R2b.
#[tokio::test]
async fn co_residency_probe_sets_r6_and_r2b() {
    let mut fp = footprint(P9B, 16384, S16, 0.837, 33.5);
    fp.size_vram_shared = Some((S16 as f64 * 0.70) as u64);
    fp.decode_tok_s_busy = Some(25.0);
    let h = start(Setup {
        script: calibration_script(),
        footprints: vec![fp],
        ..Setup::default()
    })
    .await;
    let report = h.sched.probe_co_residency().await.unwrap();
    assert!(
        close(report.primary_ratio_before, 0.837, 0.001),
        "{report:?}"
    );
    assert!(close(report.primary_ratio_after, 0.70, 0.001), "{report:?}");
    assert!(report.fast_loaded && report.embed_loaded);
    assert!(!report.ok);
    assert!(close(report.primary_decode_alone, 33.5, 0.5));
    assert!(
        close(report.primary_decode_cpu_busy, 25.0, 0.5),
        "{report:?}"
    );
    assert!(report.pause_cpu_lane_during_dialogue);
    assert!(h.status().single_gpu_lane);
    h.check();
}

/// A probe that passes changes nothing.
#[tokio::test]
async fn co_residency_probe_ok() {
    let h = start(Setup {
        script: calibration_script(),
        footprints: vec![footprint(P9B, 16384, S16, 0.837, 33.5)],
        ..Setup::default()
    })
    .await;
    let report = h.sched.probe_co_residency().await.unwrap();
    assert!(report.ok, "{report:?}");
    assert!(!report.pause_cpu_lane_during_dialogue);
    assert!(!h.status().single_gpu_lane);
    h.check();
}

/// NUM_PARALLEL inflation: 0.70 against the calibrated 0.837 while the CPU models are resident switches to R6; the
/// calibrated partial offload itself is never a spill.
#[tokio::test(start_paused = true)]
async fn num_parallel_ratio_drop_switches_to_r6() {
    let mut fp = footprint(P9B, 16384, S16, 0.837, 33.5);
    fp.size_vram_shared = Some((S16 as f64 * 0.70) as u64);
    let mut script = calibration_script();
    script.replies.push((
        "long-analyze".into(),
        vec![
            ScriptedReply::Delay(Duration::from_secs(16)),
            ScriptedReply::Content("done".into()),
        ],
    ));
    script.replies.push((
        "long-turn".into(),
        vec![
            ScriptedReply::Delay(Duration::from_secs(12)),
            ScriptedReply::Content("done".into()),
        ],
    ));
    let h = start(Setup {
        script,
        footprints: vec![fp],
        ..Setup::default()
    })
    .await;
    h.sched.calibrate_primary(25.0).await.unwrap();
    // Alone, the Primary sits at its baseline while busy: no spill.
    h.sched.submit(turn("long-turn")).finish().await.unwrap();
    let st = h.status();
    assert!(!st.single_gpu_lane);
    assert!(!st.health[0].spilled);
    assert!(close(st.health[0].vram_baseline.unwrap(), 0.837, 0.001));
    // With the 4B resident, the Primary drops to 0.70 on two consecutive polls.
    h.sched
        .submit(analyze("long-analyze"))
        .finish()
        .await
        .unwrap();
    let st = h.status();
    assert!(st.single_gpu_lane, "{st:?}");
    assert!(st.health[0].spilled);
    assert!(close(st.health[0].vram_ratio.unwrap(), 0.70, 0.001));
    h.check();
}

/// Deep: refused without a RAM probe reading or below 12 GB free; otherwise exclusive (our models unloaded first,
/// other lanes paused, only Deep jobs on the GPU); the watchdog unloads our Deep below 2 GB.
#[tokio::test(start_paused = true)]
async fn deep_ram_gate_exclusivity_and_watchdog() {
    let h = start(Setup::default()).await;
    h.sched.submit(turn("dialogue")).finish().await.unwrap();
    h.sched
        .embed(vec!["a".into()], EmbedKind::Document, Priority::Interactive)
        .await
        .unwrap();
    h.ram.store(8 * GIB, Ordering::SeqCst);
    let err = h.sched.enter_deep().await.unwrap_err();
    assert!(
        matches!(&err, LlmError::Unavailable(m) if m.contains("12 GB")),
        "{err:?}"
    );
    assert!(!h.status().deep_active);
    assert!(
        h.naming(DEEP).is_empty(),
        "Deep never loads below the RAM gate"
    );

    h.ram.store(32 * GIB, Ordering::SeqCst);
    // Our models were already unloaded by the refused attempt; reload them to see Deep's exclusivity.
    h.sched.submit(turn("dialogue")).finish().await.unwrap();
    let before = h.fake.requests().len();
    h.sched.enter_deep().await.unwrap();
    assert!(h.status().deep_active);
    let since: Vec<_> = h.fake.requests()[before..].to_vec();
    let first_deep = since
        .iter()
        .position(|r| model_of(r) == Some(DEEP))
        .unwrap();
    assert!(
        since[..first_deep]
            .iter()
            .any(|r| is_unload(r) && model_of(r) == Some(P9B)),
        "our Primary was unloaded before Deep loaded"
    );
    assert_eq!(h.sink.ours(), vec![DEEP.to_owned()]);

    // Only Deep jobs run; the Primary job and embeddings wait.
    let primary_job = h.sched.submit(turn("primary-during-deep"));
    let deep_job = h.sched.submit(cb_llm::GenRequest {
        models: vec![ModelRole::Deep],
        ..job(
            TaskKind::Critic,
            Priority::Interactive,
            &[ModelRole::Deep],
            "deep-job",
        )
    });
    let out = deep_job.finish().await.unwrap();
    assert_eq!(out.model, DEEP);
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(
        h.fake
            .requests()
            .iter()
            .all(|r| !system_of(r).contains("primary-during-deep"))
    );

    // The watchdog: below 2 GB free, our Deep is unloaded and the lanes resume.
    h.ram.store(GIB, Ordering::SeqCst);
    assert!(
        h.wait_status(Duration::from_secs(12), |s| !s.deep_active)
            .await
    );
    assert!(h.unloads().contains(&DEEP.to_owned()));
    let out = primary_job.finish().await.unwrap();
    assert_eq!(out.model, P9B);
    h.check();
}

/// Deep closes after two idle minutes.
#[tokio::test(start_paused = true)]
async fn deep_closes_when_idle() {
    let h = start(Setup::default()).await;
    h.sched.enter_deep().await.unwrap();
    let t0 = tokio::time::Instant::now();
    assert!(
        h.wait_status(Duration::from_secs(200), |s| !s.deep_active)
            .await
    );
    assert!(t0.elapsed() >= Duration::from_secs(120));
    assert_eq!(h.unloads(), vec![DEEP.to_owned()]);
    h.check();
}

/// Without a free-RAM probe reading, Deep is refused (fail closed).
#[tokio::test]
async fn deep_without_free_ram_is_refused() {
    let h = start(Setup::default()).await;
    h.ram.store(0, Ordering::SeqCst);
    assert!(matches!(
        h.sched.enter_deep().await,
        Err(LlmError::Unavailable(_))
    ));
    // A Deep-only job while Deep mode is off is refused instead of waiting forever.
    let err = h
        .sched
        .submit(job(
            TaskKind::Critic,
            Priority::Interactive,
            &[ModelRole::Deep],
            "deep-off",
        ))
        .finish()
        .await
        .unwrap_err();
    assert!(matches!(err, LlmError::Unavailable(_)), "{err:?}");
    let h = start(Setup {
        profiles: cb_llm::ModelProfiles {
            deep: None,
            ..profiles()
        },
        ..Setup::default()
    })
    .await;
    assert!(matches!(
        h.sched.enter_deep().await,
        Err(LlmError::Unavailable(_))
    ));
    h.check();
}
