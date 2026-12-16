//! Lane health from `/api/ps` (DESIGN §6.2, §7.4): polled every 5 s, only while a lane is busy or loading (no
//! polling while idle). The Primary is "spilled" when its `vram_ratio` is more than 5 points below its baseline (the
//! calibration's ratio, else the first ratio seen after our own load this session) on two consecutive polls. The same
//! drop while the CPU models are resident (OLLAMA_NUM_PARALLEL > 1 inflating the KV cache) switches to R6 for the
//! session.

use std::sync::{Arc, Weak};

use cb_ollama::RunningModel;
use cb_types::Lane;

use super::state::{
    HealthTrack, Inner, LANES, POLL_EVERY, SPILL_MARGIN, SPILL_POLLS, Signals, State, idx,
};

/// Folds one poll into a lane's track. Pure, for the spill rules' unit tests.
pub(super) fn observe(
    track: &mut HealthTrack,
    key: Option<(String, u32)>,
    resident_ours: bool,
    ratio: Option<f32>,
    calibrated: Option<f32>,
) {
    if track.key != key {
        *track = HealthTrack {
            key,
            ..HealthTrack::default()
        };
    }
    track.resident = resident_ours;
    track.ratio = ratio;
    if !resident_ours {
        track.below = 0;
        track.spilled = false;
        return;
    }
    if track.baseline.is_none() {
        track.baseline = calibrated.or(ratio);
    }
    match (ratio, track.baseline) {
        (Some(r), Some(b)) if r < b - SPILL_MARGIN => track.below += 1,
        _ => track.below = 0,
    }
    track.spilled = track.below >= SPILL_POLLS;
}

impl Inner {
    /// One poll of `/api/ps` folded into the lanes' health.
    pub(super) async fn poll_health(&self) {
        let Ok(snap) = self.gate.refresh().await else {
            return;
        };
        let instance = self.gate.instance();
        let mut r6 = false;
        {
            let mut st = self.state();
            for lane in LANES {
                self.observe_lane(&mut st, lane, &snap);
            }
            let gpu = &st.health[idx(Lane::Gpu)];
            if gpu.spilled && st.deep.is_none() {
                let cpu_models_resident = [Lane::Cpu, Lane::Embed]
                    .iter()
                    .any(|&l| st.health[idx(l)].resident);
                if cpu_models_resident && st.ratio_r6 != Some(instance) {
                    tracing::warn!(
                        ratio = gpu.ratio,
                        baseline = gpu.baseline,
                        "the Primary lost VRAM while the CPU models were resident (OLLAMA_NUM_PARALLEL > 1?): one GPU lane for this session"
                    );
                    st.ratio_r6 = Some(instance);
                    r6 = true;
                }
            }
        }
        if r6 {
            self.signals.wake.notify_one();
        }
        self.publish_status();
    }

    fn observe_lane(&self, st: &mut State, lane: Lane, snap: &[RunningModel]) {
        let key = st.lane_model(lane);
        let entry = key
            .as_ref()
            .and_then(|(name, _)| snap.iter().find(|m| &m.name == name));
        let resident_ours = entry.is_some_and(|m| self.gate.is_ours(&m.name));
        let ratio = entry.map(RunningModel::vram_ratio);
        let calibrated = key.as_ref().and_then(|k| st.baselines.get(k).copied());
        let track = &mut st.health[idx(lane)];
        observe(track, key.clone(), resident_ours, ratio, calibrated);
        // The first ratio seen after our load becomes the session baseline for that model and context.
        if let (Some(k), Some(b)) = (key, track.baseline) {
            st.baselines.entry(k).or_insert(b);
        }
    }
}

/// The poller task: every 5 s while busy; asleep while idle.
pub(super) async fn health_loop(inner: Weak<Inner>, signals: Arc<Signals>) {
    loop {
        let busy = match inner.upgrade() {
            Some(i) => i.state().any_busy(),
            None => return,
        };
        if !busy {
            tokio::select! {
                () = signals.stop.cancelled() => return,
                () = signals.health.notified() => continue,
            }
        }
        tokio::select! {
            () = signals.stop.cancelled() => return,
            () = tokio::time::sleep(POLL_EVERY) => {}
        }
        let Some(i) = inner.upgrade() else { return };
        i.poll_health().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> Option<(String, u32)> {
        Some(("qwen3.5:9b".into(), 16384))
    }

    #[test]
    fn spill_is_relative_to_the_baseline_and_needs_two_polls() {
        let mut t = HealthTrack::default();
        observe(&mut t, key(), true, Some(0.837), Some(0.837));
        assert_eq!(t.baseline, Some(0.837));
        // 0.83 against 0.837: within 5 points, never a spill.
        for _ in 0..5 {
            observe(&mut t, key(), true, Some(0.83), None);
            assert!(!t.spilled);
        }
        // 0.78: one poll is not enough, two are.
        observe(&mut t, key(), true, Some(0.78), None);
        assert!(!t.spilled);
        observe(&mut t, key(), true, Some(0.78), None);
        assert!(t.spilled);
        // Recovery clears it.
        observe(&mut t, key(), true, Some(0.836), None);
        assert!(!t.spilled);
    }

    #[test]
    fn the_first_ratio_after_our_load_is_the_baseline_without_calibration() {
        let mut t = HealthTrack::default();
        // Not ours: no baseline.
        observe(&mut t, key(), false, Some(0.6), None);
        assert_eq!(t.baseline, None);
        observe(&mut t, key(), true, Some(0.84), None);
        assert_eq!(t.baseline, Some(0.84));
        // The partial offload calibration accepted is never a spill.
        observe(&mut t, key(), true, Some(0.84), None);
        observe(&mut t, key(), true, Some(0.84), None);
        assert!(!t.spilled);
        // Another model or context resets the track.
        observe(
            &mut t,
            Some(("qwen3.5:9b".into(), 8192)),
            true,
            Some(0.877),
            None,
        );
        assert_eq!(t.baseline, Some(0.877));
        assert_eq!(t.below, 0);
    }
}
