//! Effective model profiles and the lane policy, derived from user settings plus machine facts (DESIGN §4.7, §6.2,
//! §7.3). cb-llm never writes settings.

use cb_types::{
    CalibrationResult, EmbedProfile, GpuBackgroundPolicy, Lane, MachineFacts, ModelProfile,
    Settings,
};

/// The profiles the scheduler runs with. Load options are fixed per profile (§7.4): every request to a model carries
/// its profile's `num_ctx`, `num_gpu`, `num_thread` and `draft_num_predict` until that model is unloaded.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelProfiles {
    /// GPU lane: dialogue, critique, harvest (R7: the Fast model with GPU load options).
    pub primary: ModelProfile,
    /// GPU lane, in turns with the Primary ([`LanePolicy::fast_on_gpu`]), else the CPU lane: the work on notes.
    pub fast: ModelProfile,
    /// Embed lane; `None` disables embeddings.
    pub embed: Option<EmbedProfile>,
    /// Opt-in, exclusive Deep mode (§7.3).
    pub deep: Option<ModelProfile>,
}

/// Lane policy flags, computed by [`effective_profiles`] from `Settings` + `MachineFacts` (cb-llm never writes
/// settings).
#[derive(Clone, Debug, PartialEq)]
pub struct LanePolicy {
    /// R6: one GPU lane with R1 preemption.
    pub single_gpu_lane: bool,
    /// R2b: the CPU lane starts nothing while an Interactive job streams on the GPU lane.
    pub pause_cpu_lane_during_dialogue: bool,
    /// R7: the 9B is missing, or `dialogue_on_fast`; both roles resolve to the Fast model with GPU load options.
    pub single_model_mode: bool,
    /// The Fast model works on notes on the graphics card, where it is about six times as fast as on the processor.
    /// The card holds one of the two models, so a note uses the one a conversation has loaded and swaps nothing then.
    pub fast_on_gpu: bool,
    /// R3: whether background work may use the GPU lane.
    pub gpu_for_background: GpuBackgroundPolicy,
    /// R2 dialogue reservation window (default 120 s).
    pub gpu_reservation_secs: u32,
    /// Lifecycle gate approval (§7.4): `None` = ask (Interactive/UserInitiated) or defer (Background).
    pub allow_evict_foreign: Option<bool>,
}

/// Pure: the effective profiles and lane policy from user settings plus machine facts. The Primary's `num_ctx` comes
/// from `facts.calibration` when it is valid (same model, `host_mode` and `kv_cache`), else from the settings profile;
/// `single_gpu_lane` = `settings.force_single_gpu_lane` || the co-residency report says `!ok`;
/// `pause_cpu_lane_during_dialogue` from the co-residency report; `single_model_mode` when the Primary is not
/// installed, `settings.dialogue_on_fast`, or both roles name the same model. cb-core calls it on start, after every `SettingsChanged` and after
/// calibration, then `Scheduler::update_profiles`.
///
/// `host_mode` is `owned` | `external`; `kv_cache` is `f16` | `q8_0` (as recorded in `CalibrationResult`).
///
/// In single-model mode (R7) both `primary` and `fast` are ONE profile: the Fast model with GPU load options
/// (`num_gpu` unset, its own `num_ctx`, `num_thread`, `keep_alive` and family) on the GPU lane, so the same model
/// never carries two sets of load options. A co-residency report that is absent counts as "probe not run": no R6,
/// no R2b.
#[must_use]
pub fn effective_profiles(
    s: &Settings,
    facts: &MachineFacts,
    host_mode: &str,
    kv_cache: &str,
    primary_installed: bool,
) -> (ModelProfiles, LanePolicy) {
    let m = &s.models;
    // One model configured for both roles is single-model mode too: the same model never carries two sets of load
    // options (§6.2 R7).
    let single_model_mode =
        !primary_installed || m.dialogue_on_fast || m.primary.name == m.fast.name;

    let mut primary = m.primary.clone();
    primary.lane = Lane::Gpu;
    if let Some(cal) = facts
        .calibration
        .as_ref()
        .filter(|c| calibration_applies(c, &primary, host_mode, kv_cache))
    {
        primary.num_ctx = cal.chosen_num_ctx;
    }
    // Background work may be kept off the graphics card altogether; then notes are done on the processor.
    let fast_on_gpu = !single_model_mode && m.gpu_for_background != GpuBackgroundPolicy::Never;
    let mut fast = m.fast.clone();
    if fast_on_gpu {
        fast.lane = Lane::Gpu;
        fast.num_gpu = fast.num_gpu.filter(|layers| *layers != 0);
    } else {
        fast.lane = Lane::Cpu;
    }

    let (primary, fast) = if single_model_mode {
        let gpu_fast = ModelProfile {
            lane: Lane::Gpu,
            num_gpu: None,
            ..m.fast.clone()
        };
        (gpu_fast.clone(), gpu_fast)
    } else {
        (primary, fast)
    };

    let co = facts.co_residency.as_ref();
    let policy = LanePolicy {
        single_gpu_lane: m.force_single_gpu_lane || co.is_some_and(|c| !c.ok),
        pause_cpu_lane_during_dialogue: co.is_some_and(|c| c.pause_cpu_lane_during_dialogue),
        single_model_mode,
        fast_on_gpu,
        gpu_for_background: m.gpu_for_background,
        gpu_reservation_secs: m.gpu_reservation_secs,
        allow_evict_foreign: m.allow_evict_foreign,
    };
    let profiles = ModelProfiles {
        primary,
        fast,
        embed: m.embedding.clone(),
        deep: m.deep.clone(),
    };
    (profiles, policy)
}

/// A calibration is used only for the model, host mode and KV cache type it was measured with.
fn calibration_applies(
    c: &CalibrationResult,
    primary: &ModelProfile,
    host_mode: &str,
    kv_cache: &str,
) -> bool {
    c.model == primary.name
        && c.host_mode == host_mode
        && c.kv_cache == kv_cache
        && c.chosen_num_ctx > 0
}

#[cfg(test)]
mod tests {
    use cb_types::{CoResidencyReport, CtxMeasurement, Timestamp};

    use super::*;

    fn calibration(model: &str, host_mode: &str, kv_cache: &str, ctx: u32) -> CalibrationResult {
        CalibrationResult {
            model: model.into(),
            host_mode: host_mode.into(),
            kv_cache: kv_cache.into(),
            measurements: vec![CtxMeasurement {
                num_ctx: ctx,
                size: 10,
                size_vram: 8,
                vram_ratio: 0.8,
                decode_tok_s: 30.0,
                prefill_tok_s: 2000.0,
                load_ms: 3000,
            }],
            chosen_num_ctx: ctx,
            vram_ratio: 0.8,
            tokens_per_s: 30.0,
            prefill_tok_s: 2000.0,
            load_ms: 3000,
            decode_with_cpu_lanes_busy: None,
            co_resident: None,
            measured_at: Timestamp::UNIX_EPOCH,
        }
    }

    fn co(ok: bool, pause: bool) -> CoResidencyReport {
        CoResidencyReport {
            primary_ratio_before: 0.84,
            primary_ratio_after: if ok { 0.83 } else { 0.7 },
            fast_loaded: true,
            embed_loaded: true,
            primary_decode_alone: 33.0,
            primary_decode_cpu_busy: if pause { 25.0 } else { 32.0 },
            ok,
            pause_cpu_lane_during_dialogue: pause,
            measured_at: Timestamp::UNIX_EPOCH,
        }
    }

    #[test]
    fn defaults_follow_the_settings() {
        let s = Settings::default();
        let (p, policy) = effective_profiles(&s, &MachineFacts::default(), "owned", "f16", true);
        assert_eq!(p.primary, ModelProfile::recommended_primary());
        // Notes are done on the graphics card.
        let gpu_fast = ModelProfile { lane: Lane::Gpu, num_gpu: None, ..ModelProfile::recommended_fast() };
        assert_eq!(p.fast, gpu_fast);
        assert_eq!(p.embed, Some(EmbedProfile::recommended()));
        assert_eq!(p.deep, None);
        assert_eq!(
            policy,
            LanePolicy {
                single_gpu_lane: false,
                pause_cpu_lane_during_dialogue: false,
                single_model_mode: false,
                fast_on_gpu: true,
                gpu_for_background: GpuBackgroundPolicy::Auto,
                gpu_reservation_secs: 120,
                allow_evict_foreign: None,
            }
        );
    }

    #[test]
    fn a_matching_calibration_sets_the_primary_context() {
        let s = Settings::default();
        let facts = MachineFacts {
            calibration: Some(calibration("qwen3.5:9b", "external", "f16", 12288)),
            co_residency: None,
        };
        let (p, _) = effective_profiles(&s, &facts, "external", "f16", true);
        assert_eq!(p.primary.num_ctx, 12288);
        // Any mismatch ignores it.
        for (host, kv) in [("owned", "f16"), ("external", "q8_0")] {
            let (p, _) = effective_profiles(&s, &facts, host, kv, true);
            assert_eq!(p.primary.num_ctx, 16384, "{host} {kv}");
        }
        let other = MachineFacts {
            calibration: Some(calibration("qwen3.6:27b", "external", "f16", 8192)),
            co_residency: None,
        };
        assert_eq!(
            effective_profiles(&s, &other, "external", "f16", true)
                .0
                .primary
                .num_ctx,
            16384
        );
    }

    #[test]
    fn co_residency_and_force_flags_drive_r6_and_r2b() {
        let mut s = Settings::default();
        let facts = |ok, pause| MachineFacts {
            calibration: None,
            co_residency: Some(co(ok, pause)),
        };
        let (_, p) = effective_profiles(&s, &facts(true, false), "owned", "f16", true);
        assert!(!p.single_gpu_lane && !p.pause_cpu_lane_during_dialogue);
        let (_, p) = effective_profiles(&s, &facts(false, true), "owned", "f16", true);
        assert!(p.single_gpu_lane && p.pause_cpu_lane_during_dialogue);
        s.models.force_single_gpu_lane = true;
        s.models.allow_evict_foreign = Some(false);
        s.models.gpu_reservation_secs = 30;
        s.models.gpu_for_background = GpuBackgroundPolicy::Never;
        let (profiles, p) = effective_profiles(&s, &facts(true, false), "owned", "f16", true);
        assert!(p.single_gpu_lane);
        // Told to leave the graphics card alone, notes are done on the processor.
        assert!(!p.fast_on_gpu);
        assert_eq!(profiles.fast, ModelProfile::recommended_fast());
        assert_eq!(p.allow_evict_foreign, Some(false));
        assert_eq!(p.gpu_reservation_secs, 30);
        assert_eq!(p.gpu_for_background, GpuBackgroundPolicy::Never);
    }

    #[test]
    fn single_model_mode_resolves_both_roles_to_one_gpu_fast_profile() {
        let mut s = Settings::default();
        let gpu_fast = ModelProfile {
            name: "qwen3.5:4b".into(),
            lane: Lane::Gpu,
            num_ctx: 8192,
            num_gpu: None,
            num_thread: Some(8),
            draft_num_predict: None,
            keep_alive: "10m".into(),
            family: cb_types::ModelFamily::Qwen35,
        };
        // The 9B is not installed (first run).
        let (p, policy) = effective_profiles(&s, &MachineFacts::default(), "owned", "f16", false);
        assert!(policy.single_model_mode);
        assert_eq!(p.primary, gpu_fast);
        assert_eq!(p.fast, gpu_fast);
        // The user chose "Use the 4B for dialogue"; a calibration of the 9B does not leak into the 4B profile.
        s.models.dialogue_on_fast = true;
        let facts = MachineFacts {
            calibration: Some(calibration("qwen3.5:9b", "owned", "f16", 12288)),
            co_residency: None,
        };
        let (p, policy) = effective_profiles(&s, &facts, "owned", "f16", true);
        assert!(policy.single_model_mode);
        assert_eq!(p.primary, gpu_fast);
        assert_eq!(p.fast.num_gpu, None);
        // Both roles set to the same model: one profile, never two sets of load options.
        let mut s = Settings::default();
        s.models.primary.name = "qwen3.5:4b".into();
        let (p, policy) = effective_profiles(&s, &MachineFacts::default(), "owned", "f16", true);
        assert!(policy.single_model_mode);
        assert_eq!(p.primary, gpu_fast);
        assert_eq!(p.fast, gpu_fast);
    }
}
