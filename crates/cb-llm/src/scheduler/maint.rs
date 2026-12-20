//! Lane drains and the operations that change what the lanes run (DESIGN §6.2, §6.4, §7.4): `update_profiles`,
//! `prewarm`, `release_models` and `shutdown`. Every unload and every possibly-loading request goes through the
//! lifecycle gate.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use cb_ollama::LoadOptions;
use cb_types::{Lane, ModelProfile, ModelRole, Priority};

use super::state::{HostGate, Inner, LANES, idx};
use crate::error::LlmError;
use crate::gate::{Admission, LoadObservation, Placement, Purpose, UnloadOutcome};
use crate::profiles::{LanePolicy, ModelProfiles};
use crate::request::{embed_load_options, finite_keep_alive, load_options, placement};

/// Polling fallback while a drain waits for its lanes (the idle signal is the fast path).
const DRAIN_POLL: Duration = Duration::from_millis(50);

/// Keeps lanes drained (no new job starts); resumes them on drop.
pub(super) struct DrainGuard {
    inner: Arc<Inner>,
    lanes: Vec<Lane>,
}

impl Drop for DrainGuard {
    fn drop(&mut self) {
        let mut st = self.inner.state();
        for &l in &self.lanes {
            let slot = &mut st.slots[idx(l)];
            slot.paused = slot.paused.saturating_sub(1);
        }
        drop(st);
        self.inner.wake();
    }
}

/// Marks maintenance work as "loading" for the `/api/ps` poller while it lives.
pub(super) struct BusyGuard {
    inner: Arc<Inner>,
}

impl Drop for BusyGuard {
    fn drop(&mut self) {
        let mut st = self.inner.state();
        st.maint_busy = st.maint_busy.saturating_sub(1);
    }
}

/// The load options each model is used with by a set of profiles (one entry per model name).
fn usage(p: &ModelProfiles, single_model_mode: bool) -> BTreeMap<String, (LoadOptions, Placement)> {
    let mut out = BTreeMap::new();
    let mut chat = |m: &ModelProfile| {
        out.entry(m.name.clone())
            .or_insert_with(|| (load_options(m), placement(m)));
    };
    chat(&p.primary);
    if !single_model_mode {
        chat(&p.fast);
    }
    if let Some(d) = &p.deep {
        chat(d);
    }
    if let Some(e) = &p.embed {
        out.entry(e.name.clone())
            .or_insert_with(|| (embed_load_options(e), Placement::Cpu));
    }
    out
}

impl Inner {
    pub(super) fn busy_guard(self: &Arc<Self>) -> BusyGuard {
        self.state().maint_busy += 1;
        self.signals.health.notify_one();
        BusyGuard {
            inner: Arc::clone(self),
        }
    }

    /// Stops new work on `lanes`, preempts the non-interactive jobs running there (they go back to the queue) and
    /// waits until the lanes are idle; Interactive jobs are allowed to finish.
    pub(super) async fn drain(self: &Arc<Self>, lanes: &[Lane]) -> DrainGuard {
        {
            let mut st = self.state();
            for &l in lanes {
                let slot = &mut st.slots[idx(l)];
                slot.paused += 1;
                if let Some(r) = slot.running.as_mut()
                    && r.priority != Priority::Interactive
                    && !r.preempting
                {
                    r.preempting = true;
                    r.run.cancel();
                }
            }
        }
        let guard = DrainGuard {
            inner: Arc::clone(self),
            lanes: lanes.to_vec(),
        };
        loop {
            let idle = self.signals.idle.notified();
            tokio::pin!(idle);
            idle.as_mut().enable();
            if lanes.iter().all(|&l| self.state().lane_idle(l)) {
                return guard;
            }
            tokio::select! {
                () = idle => {}
                () = tokio::time::sleep(DRAIN_POLL) => {}
            }
        }
    }

    /// §7.4: drains the affected lanes, unloads (through the gate, `UserInitiated`) every model of OURS whose load
    /// options change, and our copies of models no profile uses any more, then switches. A model that is not ours is
    /// never unloaded here: the next request with the new profile goes through `gate.admit` like any other.
    pub(super) async fn update_profiles(self: &Arc<Self>, p: ModelProfiles, policy: LanePolicy) {
        let _m = self.maint.lock().await;
        self.gate
            .set_allow_evict_foreign(policy.allow_evict_foreign);
        let (old, old_r7, old_fast_on_gpu, deep_active) = {
            let st = self.state();
            (
                st.profiles.clone(),
                st.policy.single_model_mode,
                st.policy.fast_on_gpu,
                st.deep.is_some(),
            )
        };
        let before = usage(&old, old_r7);
        let after = usage(&p, policy.single_model_mode);
        let changed: Vec<String> = before
            .iter()
            .filter(|(name, used)| after.get(*name).is_some_and(|new| new != *used))
            .map(|(name, _)| name.clone())
            .collect();
        // Models no profile uses any more (the 9B when entering R7, the embedder when turned off): ours are released
        // so they stop holding VRAM or RAM (R4: the next GPU load is then never a swap).
        let removed: Vec<String> = before
            .keys()
            .filter(|name| !after.contains_key(*name))
            .cloned()
            .collect();
        let mut lanes = BTreeSet::new();
        if old.primary != p.primary || old_r7 != policy.single_model_mode {
            lanes.insert(idx(Lane::Gpu));
        }
        if old.fast != p.fast || old_r7 != policy.single_model_mode {
            lanes.insert(idx(Lane::Cpu));
        }
        if (old.fast != p.fast && (old_fast_on_gpu || policy.fast_on_gpu)) || old_fast_on_gpu != policy.fast_on_gpu {
            lanes.insert(idx(Lane::Gpu));
        }
        if old.embed != p.embed {
            lanes.insert(idx(Lane::Embed));
        }
        if deep_active && old.deep != p.deep {
            lanes.insert(idx(Lane::Gpu));
        }
        let lanes: Vec<Lane> = lanes
            .into_iter()
            .map(|i| [Lane::Gpu, Lane::Cpu, Lane::Embed][i])
            .collect();
        let drain = if lanes.is_empty() {
            None
        } else {
            Some(self.drain(&lanes).await)
        };
        for name in &changed {
            if self.gate.is_ours(name) {
                let outcome = self.gate.unload(name, Purpose::UserInitiated).await;
                tracing::info!(
                    model = name,
                    ?outcome,
                    "profile changed: unloaded our copy before switching"
                );
            }
        }
        for name in &removed {
            if self.gate.is_ours(name) {
                // Background: a copy that is not ours (any more) is skipped, never asked about.
                let outcome = self.gate.unload(name, Purpose::Background).await;
                tracing::info!(
                    model = name,
                    ?outcome,
                    "no profile uses it any more: unloaded our copy"
                );
            }
        }
        {
            let mut st = self.state();
            if deep_active && st.profiles.deep != p.deep {
                tracing::info!("the Deep profile changed: Deep mode ended");
                st.deep = None;
            }
            st.profiles = p;
            st.policy = policy;
        }
        drop(drain);
        self.wake();
        self.publish_status();
    }

    /// Preload on intent (§6.2). `Purpose::Background`: never asks, never displaces; a Defer drops the prewarm.
    pub(super) fn prewarm(self: &Arc<Self>, role: ModelRole) {
        let target = {
            let st = self.state();
            if st.shutting_down || st.deep.is_some() {
                return;
            }
            match role {
                ModelRole::Primary => Some((
                    st.profiles.primary.name.clone(),
                    load_options(&st.profiles.primary),
                    placement(&st.profiles.primary),
                    st.profiles.primary.keep_alive.clone(),
                )),
                // The note will use the model a conversation has loaded (see the router), so nothing is pushed out.
                ModelRole::Fast
                    if st.policy.fast_on_gpu
                        && st.r2(tokio::time::Instant::now())
                        && self.gate.is_ours(&st.profiles.primary.name)
                        && self.gate.cached().iter().any(|m| m.name == st.profiles.primary.name) =>
                {
                    None
                }
                ModelRole::Fast => {
                    let p = if st.policy.single_model_mode {
                        &st.profiles.primary
                    } else {
                        &st.profiles.fast
                    };
                    Some((
                        p.name.clone(),
                        load_options(p),
                        placement(p),
                        p.keep_alive.clone(),
                    ))
                }
                ModelRole::Embedding => st.profiles.embed.as_ref().map(|e| {
                    (
                        e.name.clone(),
                        embed_load_options(e),
                        Placement::Cpu,
                        e.keep_alive.clone(),
                    )
                }),
                ModelRole::Deep => None,
            }
        };
        let Some((model, load, placement, keep_alive)) = target else {
            return;
        };
        if !super::state::lock(&self.prewarming).insert(model.clone()) {
            return;
        }
        let inner = Arc::clone(self);
        self.rt.spawn(async move {
            if matches!(inner.host_gate(), HostGate::Ready) {
                match inner
                    .gate
                    .admit_ticket(&model, &load, placement, Purpose::Background)
                    .await
                {
                    Ok((Admission::WillLoad, Some(ticket))) => {
                        let r = inner
                            .gate
                            .warm(&model, &load, finite_keep_alive(&keep_alive))
                            .await;
                        let obs = match &r {
                            Ok(m) => m.load_duration.map_or(LoadObservation::Interrupted, |ns| {
                                LoadObservation::Done {
                                    load_duration_ms: ns / 1_000_000,
                                }
                            }),
                            Err(_) => LoadObservation::Interrupted,
                        };
                        ticket.finish(obs).await;
                        if let Err(e) = r {
                            tracing::debug!(model, error = %e, "prewarm failed");
                        }
                    }
                    Ok((admission, _)) => {
                        tracing::debug!(model, ?admission, "prewarm: nothing to load");
                    }
                    Err(e) => tracing::debug!(model, error = %e, "prewarm: /api/ps unreadable"),
                }
            }
            super::state::lock(&inner.prewarming).remove(&model);
        });
    }

    /// EXTERNAL quit (§6.4): our models only, in parallel, at most `per_model` each; no question, no foreign model.
    pub(super) async fn release_models(self: &Arc<Self>, per_model: Duration) -> Vec<String> {
        let unloads = self.ours().into_iter().map(|m| async move {
            let outcome =
                tokio::time::timeout(per_model, self.gate.release(&m, Purpose::Quit, per_model))
                    .await;
            (outcome == Ok(UnloadOutcome::Unloaded)).then_some(m)
        });
        futures::future::join_all(unloads)
            .await
            .into_iter()
            .flatten()
            .collect()
    }

    /// The models this app loaded.
    fn ours(&self) -> Vec<String> {
        let mut names: BTreeSet<String> = self.gate.cached().into_iter().map(|m| m.name).collect();
        {
            let st = self.state();
            names.insert(st.profiles.primary.name.clone());
            names.insert(st.profiles.fast.name.clone());
            names.extend(st.profiles.embed.as_ref().map(|e| e.name.clone()));
            names.extend(st.profiles.deep.as_ref().map(|d| d.name.clone()));
        }
        names.into_iter().filter(|m| self.gate.is_ours(m)).collect()
    }

    pub(super) async fn free_memory(self: &Arc<Self>) -> Option<Vec<String>> {
        let _m = self.maint.lock().await;
        let idle = {
            let st = self.state();
            !st.shutting_down
                && st.deep.is_none()
                && st.queue.is_empty()
                && st.embed.reqs.is_empty()
                && LANES.iter().all(|&l| st.lane_idle(l))
        };
        if !idle || !super::state::lock(&self.prewarming).is_empty() {
            return None;
        }
        // A request that arrives now waits a moment, and so never meets a model on its way out.
        let _held = self.drain(&LANES).await;
        let mut freed = Vec::new();
        for m in self.ours() {
            if self.gate.unload(&m, Purpose::Background).await == UnloadOutcome::Unloaded {
                freed.push(m);
            }
        }
        Some(freed)
    }

    /// Cancels everything and refuses new work.
    pub(super) async fn shutdown(self: &Arc<Self>) {
        let running = {
            let mut st = self.state();
            st.shutting_down = true;
            for mut job in std::mem::take(&mut st.queue) {
                job.resolve(Err(LlmError::ShuttingDown));
                job.events.close(&self.rt);
            }
            for r in &mut st.embed.reqs {
                if let Some(tx) = r.reply.take() {
                    let _ = tx.send(Err(LlmError::ShuttingDown));
                }
            }
            st.embed.reqs.clear();
            st.slots
                .iter()
                .filter_map(|s| s.running.as_ref().map(|r| r.cancel.clone()))
                .collect::<Vec<_>>()
        };
        for token in running {
            token.cancel();
        }
        self.wake();
        // Let the runners settle (they end within one network round trip once cancelled).
        let settle = async {
            loop {
                let idle = self.signals.idle.notified();
                tokio::pin!(idle);
                idle.as_mut().enable();
                {
                    let st = self.state();
                    if st.slots.iter().all(|s| s.running.is_none()) && !st.embed.busy {
                        return;
                    }
                }
                tokio::select! {
                    () = idle => {}
                    () = tokio::time::sleep(DRAIN_POLL) => {}
                }
            }
        };
        let _ = tokio::time::timeout(Duration::from_secs(1), settle).await;
        self.signals.stop.cancel();
        self.publish_status();
    }
}
