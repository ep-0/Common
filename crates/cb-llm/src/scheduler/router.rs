//! The router (DESIGN §6.2): one priority queue ordered by (priority, aged priority, family affinity, sequence), and
//! the routing rules R1 to R7 that decide which job a free lane starts. Jobs run in runner tasks
//! ([`super::runner`]); the router only moves them between the queue and the lane slots.

use std::sync::{Arc, Weak};
use std::time::Duration;

use cb_types::{GpuBackgroundPolicy, JobOwner, Lane, LaneStatus, ModelRole, Priority, TaskKind};
use tokio::time::Instant;

use super::runner::{self, RunEnd};
use super::state::{
    AFFINITY_OVERRIDE, Deferral, GPU_IDLE_FOR_BACKGROUND, HostGate, Inner, Job, LANES, Running,
    Signals, State, idx, is_dialogue,
};
use super::{LaneHealth, SchedulerStatus};
use crate::error::LlmError;
use crate::job::GenEvent;

/// Default speeds for finish-time estimates before the lanes have measured anything (§7.3 benchmark figures).
const GPU_DECODE: f32 = 33.5;
const GPU_PREFILL: f32 = 2300.0;
const CPU_DECODE: f32 = 11.0;
const CPU_PREFILL: f32 = 100.0;
const GPU_LOAD: Duration = Duration::from_secs(10);
const CPU_LOAD: Duration = Duration::from_secs(4);

/// Facts the routing rules read, computed once per tick.
struct Ctx {
    now: Instant,
    /// R6: one slot shared by the GPU and CPU lanes.
    single_lane: bool,
    r2: bool,
    r2a: bool,
    just_answered: bool,
    /// The Primary is resident and ours (R3).
    primary_ready: bool,
    fast_ready: bool,
    gpu_idle_long: bool,
    interactive_on_gpu: bool,
    interactive_waiting: bool,
}

impl Inner {
    /// R6 in force: the policy flag, an eviction observed by the gate, or a ratio drop on this server instance.
    pub(super) fn single_lane(&self, st: &State) -> bool {
        st.policy.single_gpu_lane
            || self.gate.eviction_observed()
            || st.ratio_r6 == Some(self.gate.instance())
    }

    fn ctx(&self, st: &State, now: Instant) -> Ctx {
        let cached = self.gate.cached();
        let ready = |name: &str| cached.iter().any(|m| m.name == name) && self.gate.is_ours(name);
        let gpu = &st.slots[idx(Lane::Gpu)];
        Ctx {
            now,
            single_lane: self.single_lane(st),
            r2: st.r2(now),
            r2a: st.r2a(now),
            just_answered: st.just_answered(now),
            primary_ready: ready(&st.profiles.primary.name),
            fast_ready: ready(&st.profiles.fast.name),
            gpu_idle_long: gpu.running.is_none()
                && now.saturating_duration_since(st.gpu_idle_since) >= GPU_IDLE_FOR_BACKGROUND,
            interactive_on_gpu: gpu
                .running
                .as_ref()
                .is_some_and(|r| r.priority == Priority::Interactive),
            interactive_waiting: st.queue.iter().any(Job::interactive),
        }
    }

    /// The lane (and role) a job would run on now, or `None` if it must wait. `busy` lanes are not excluded here:
    /// the caller decides whether to wait for, or preempt, a busy lane.
    fn route(&self, st: &State, ctx: &Ctx, job: &Job) -> Option<(Lane, ModelRole)> {
        let now = ctx.now;
        if st.deep.is_some() {
            return (job.req.models.contains(&ModelRole::Deep) && !job.deferred_on(Lane::Gpu, now))
                .then_some((Lane::Gpu, ModelRole::Deep));
        }
        let mut gpu: Option<(usize, ModelRole)> = None;
        let mut cpu: Option<(usize, ModelRole)> = None;
        for (i, &role) in job.req.models.iter().enumerate() {
            match role {
                ModelRole::Primary => {
                    gpu.get_or_insert((i, role));
                }
                ModelRole::Fast if !st.cpu_lane() => {
                    gpu.get_or_insert((i, role));
                }
                ModelRole::Fast => {
                    cpu.get_or_insert((i, role));
                }
                ModelRole::Deep | ModelRole::Embedding => {}
            }
        }
        // Two models take turns on the card: while a conversation has the Primary loaded, a note uses that one rather
        // than push it out, which would make the next reply wait for it to load again.
        if st.policy.fast_on_gpu
            && ctx.r2
            && ctx.primary_ready
            && job.req.models.contains(&ModelRole::Primary)
            && let Some(g) = gpu.as_mut()
        {
            g.1 = ModelRole::Primary;
        }
        let gpu = gpu.filter(|_| !job.deferred_on(Lane::Gpu, now));
        let cpu = cpu.filter(|_| !job.deferred_on(Lane::Cpu, now));

        if job.interactive() {
            // R1: Interactive work goes to its preferred lane (the GPU for dialogue, critique and harvest).
            return match (gpu, cpu) {
                (Some(g), Some(c)) if c.0 < g.0 => Some((Lane::Cpu, c.1)),
                (Some(g), _) => Some((Lane::Gpu, g.1)),
                (None, Some(c)) => Some((Lane::Cpu, c.1)),
                (None, None) => None,
            };
        }

        // Somebody is looking at the note they just wrote, or has asked what a critical reader says: it waits for a
        // reply, not for the whole conversation (R2).
        let watched = job.priority() == Priority::UserVisible
            && (matches!(job.req.owner, JobOwner::Entry(_)) || job.req.task == TaskKind::Critic)
            && !ctx.just_answered
            && !ctx.interactive_waiting;
        let gpu_ok = gpu.is_some()
            && (watched || (!ctx.r2 && !ctx.r2a))
            && !(ctx.single_lane && ctx.interactive_waiting)
            && (st.policy.single_model_mode
                // A Primary-only job (annotate) waits for an idle GPU lane; loading the Primary is no swap (R4).
                || cpu.is_none()
                // R3: only when the Primary is resident, the lane idle for 10 s and the policy allows it.
                || (st.gpu_for_background() != GpuBackgroundPolicy::Never
                    && ctx.primary_ready
                    && (st.gpu_for_background() == GpuBackgroundPolicy::Always || ctx.gpu_idle_long)));
        let cpu_ok = cpu.is_some()
            // R2b: while an Interactive job streams on the GPU lane, the CPU lane starts nothing.
            && !(st.policy.pause_cpu_lane_during_dialogue && ctx.interactive_on_gpu)
            // R6: background work defers to idle periods.
            && !(ctx.single_lane && (ctx.r2 || ctx.r2a || ctx.interactive_waiting));
        match (gpu, cpu) {
            (Some(g), Some(c)) if gpu_ok && cpu_ok => {
                // R3: the lane with the lower estimated finish time.
                let on_gpu = self.estimate_finish(st, ctx, Lane::Gpu, job);
                let on_cpu = self.estimate_finish(st, ctx, Lane::Cpu, job);
                Some(if on_gpu < on_cpu {
                    (Lane::Gpu, g.1)
                } else {
                    (Lane::Cpu, c.1)
                })
            }
            (Some(g), _) if gpu_ok => Some((Lane::Gpu, g.1)),
            (_, Some(c)) if cpu_ok => Some((Lane::Cpu, c.1)),
            _ => None,
        }
    }

    /// Queue wait + load + prompt tokens / prefill + expected output tokens / decode.
    fn estimate_finish(&self, st: &State, ctx: &Ctx, lane: Lane, job: &Job) -> Duration {
        let slot = &st.slots[idx(lane)];
        let wait = slot.running.as_ref().map_or(Duration::ZERO, |r| {
            (r.started + r.est).saturating_duration_since(ctx.now)
        });
        wait + self.estimate_run(st, ctx, lane, job)
    }

    fn estimate_run(&self, st: &State, ctx: &Ctx, lane: Lane, job: &Job) -> Duration {
        let stats = st.stats[idx(lane)];
        let (decode, prefill, load, ready, model) = match lane {
            Lane::Gpu => (
                stats.decode.unwrap_or(GPU_DECODE),
                stats.prefill.unwrap_or(GPU_PREFILL),
                GPU_LOAD,
                ctx.primary_ready,
                &st.profiles.primary.name,
            ),
            _ => (
                stats.decode.unwrap_or(CPU_DECODE),
                stats.prefill.unwrap_or(CPU_PREFILL),
                CPU_LOAD,
                ctx.fast_ready,
                &st.profiles.fast.name,
            ),
        };
        let prompt = self.estimator.estimate_chars(model, job.prompt_chars) as f32;
        let output = job.req.sampling.num_predict.max(0) as f32 / 2.0;
        let secs = prompt / prefill.max(1.0) + output / decode.max(0.1);
        Duration::from_secs_f32(secs.clamp(0.0, 3600.0)) + if ready { Duration::ZERO } else { load }
    }

    /// A lane can start a job: nothing running, not drained, and under R6 the other chat lane is idle too.
    fn lane_free(st: &State, single_lane: bool, lane: Lane) -> bool {
        let slot = &st.slots[idx(lane)];
        if slot.running.is_some() || slot.paused > 0 {
            return false;
        }
        if single_lane {
            let other = if lane == Lane::Gpu {
                Lane::Cpu
            } else {
                Lane::Gpu
            };
            return st.slots[idx(other)].running.is_none();
        }
        true
    }

    /// One routing pass: prunes, preempts (R1), dispatches. Returns when the router should look again at the
    /// latest (deferrals, R2, R2a and R3 expiring), if anything is waiting on time.
    pub(super) fn tick(self: &Arc<Self>) -> Option<Instant> {
        let now = Instant::now();
        let mut st = self.state();
        if st.shutting_down {
            return None;
        }
        // Cancelled jobs leave the queue, and so do Deep-only jobs while Deep mode is off (they could wait forever).
        let deep_off = st.deep.is_none();
        let mut i = 0;
        while i < st.queue.len() {
            let job = &st.queue[i];
            let refusal = if job.cancel.is_cancelled() {
                Some(LlmError::Cancelled)
            } else if deep_off
                && job
                    .req
                    .models
                    .iter()
                    .all(|r| matches!(r, ModelRole::Deep | ModelRole::Embedding))
            {
                Some(LlmError::Unavailable("Deep thinking is not on".to_owned()))
            } else {
                None
            };
            if let Some(e) = refusal {
                let mut job = st.queue.remove(i);
                job.resolve(Err(e));
                job.events.close(&self.rt);
            } else {
                i += 1;
            }
        }
        match self.host_gate() {
            HostGate::Ready => {}
            HostGate::Wait => return None,
            HostGate::Down(e) => {
                for mut job in std::mem::take(&mut st.queue) {
                    job.resolve(Err(e.clone()));
                    job.events.close(&self.rt);
                }
                drop(st);
                self.publish_status();
                return None;
            }
        }
        let ctx = self.ctx(&st, now);

        // R1: an Interactive job preempts non-interactive work on the lane it needs (under R6, on either chat lane).
        let mut interactive: Vec<(u64, Lane)> = st
            .queue
            .iter()
            .filter(|j| j.interactive())
            .filter_map(|j| self.route(&st, &ctx, j).map(|(lane, _)| (j.seq, lane)))
            .collect();
        interactive.sort_unstable_by_key(|(seq, _)| *seq);
        if let Some(&(_, lane)) = interactive.first() {
            let victims: &[Lane] = if ctx.single_lane && lane != Lane::Embed {
                &[Lane::Gpu, Lane::Cpu]
            } else {
                std::slice::from_ref(&lane)
            };
            let victims = victims.to_vec();
            for v in victims {
                if let Some(r) = st.slots[idx(v)].running.as_mut()
                    && r.priority != Priority::Interactive
                    && !r.preempting
                {
                    tracing::debug!(lane = ?v, job = %r.id, "preempting for an Interactive job (R1)");
                    r.preempting = true;
                    r.run.cancel();
                }
            }
        }

        // Dispatch: each free chat lane starts its best job.
        let mut started = Vec::new();
        for lane in [Lane::Gpu, Lane::Cpu] {
            let ctx = self.ctx(&st, now);
            if !Self::lane_free(&st, ctx.single_lane, lane) {
                continue;
            }
            let last_family = st.slots[idx(lane)].last_family;
            let best = st
                .queue
                .iter()
                .enumerate()
                .filter_map(|(i, j)| match self.route(&st, &ctx, j) {
                    Some((l, role)) if l == lane => Some((i, role, j)),
                    _ => None,
                })
                .min_by_key(|(_, _, j)| {
                    let waited = now.saturating_duration_since(j.enqueued);
                    let affinity = u8::from(
                        !(last_family == Some(j.req.family) || waited >= AFFINITY_OVERRIDE),
                    );
                    (j.effective_priority(now), affinity, j.seq)
                })
                .map(|(i, role, _)| (i, role));
            let Some((i, role)) = best else { continue };
            let job = st.queue.remove(i);
            let Some(profile) = st.profile_for(lane, role) else {
                let mut job = job;
                job.resolve(Err(LlmError::Unavailable(format!(
                    "no {role:?} model is configured"
                ))));
                job.events.close(&self.rt);
                continue;
            };
            let est = self.estimate_run(&st, &ctx, lane, &job);
            let run = job.cancel.child_token();
            st.slots[idx(lane)].running = Some(Running {
                id: job.id,
                owner: job.req.owner,
                priority: job.priority(),
                task: job.req.task,
                model: profile.name.clone(),
                cancel: job.cancel.clone(),
                run: run.clone(),
                started: now,
                est,
                preempting: false,
            });
            if let Some(d) = st.deep.as_mut()
                && lane == Lane::Gpu
            {
                d.last_used = now;
            }
            started.push((job, lane, profile, run));
        }

        let next = self.next_deadline(&st, now);
        drop(st);
        for (job, lane, profile, run) in started {
            let inner = Arc::clone(self);
            self.rt
                .spawn(async move { runner::run(inner, job, lane, profile, run).await });
        }
        self.publish_status();
        self.signals.health.notify_one();
        next
    }

    /// When the routing rules may give a different answer without any event.
    fn next_deadline(&self, st: &State, now: Instant) -> Option<Instant> {
        if st.queue.is_empty() {
            return None;
        }
        let mut times: Vec<Instant> = st
            .queue
            .iter()
            .filter_map(|j| j.deferred.as_ref().map(|d| d.until))
            .collect();
        times.extend(st.reserved_until());
        times.extend(
            st.last_interactive_end
                .map(|t| t + super::state::ANTICIPATORY_YIELD),
        );
        if st.slots[idx(Lane::Gpu)].running.is_none() {
            times.push(st.gpu_idle_since + GPU_IDLE_FOR_BACKGROUND);
        }
        // Aging and the affinity override change the order only when a lane frees, which wakes the router anyway.
        times.into_iter().filter(|t| *t > now).min()
    }

    /// A runner finished with its lane: frees the slot and settles the job.
    pub(super) fn finish_run(self: &Arc<Self>, lane: Lane, mut job: Job, end: RunEnd) {
        let now = Instant::now();
        let mut st = self.state();
        let slot = &mut st.slots[idx(lane)];
        if slot.running.as_ref().is_some_and(|r| r.id == job.id) {
            slot.running = None;
        }
        slot.last_family = Some(job.req.family);
        if lane == Lane::Gpu {
            st.gpu_idle_since = now;
            if let Some(d) = st.deep.as_mut() {
                d.last_used = now;
            }
        }
        if job.interactive() {
            st.last_interactive_end = Some(now);
        }
        if is_dialogue(job.req.task) {
            st.last_dialogue = Some(now);
        }
        let end = if st.shutting_down {
            match end {
                RunEnd::Finished(Ok(o)) => RunEnd::Finished(Ok(o)),
                _ => RunEnd::Finished(Err(LlmError::ShuttingDown)),
            }
        } else {
            end
        };
        match end {
            RunEnd::Finished(result) => {
                if let Ok(outcome) = &result {
                    job.events.push(GenEvent::Done(outcome.clone()));
                }
                job.resolve(result);
                job.events.close(&self.rt);
            }
            RunEnd::Requeue => {
                job.deferred = None;
                // It stands in the queue again: whoever watches it should not take the silence for work.
                job.events.push(GenEvent::Queued { position: 0 });
                st.queue.push(job);
            }
            RunEnd::Defer { model, recheck } => {
                tracing::debug!(job = %job.id, model, ?recheck, "background job waits for a foreign model");
                job.deferred = Some(Deferral {
                    lane,
                    until: now + recheck,
                    model,
                });
                st.queue.push(job);
            }
        }
        drop(st);
        self.signals.idle.notify_waiters();
        self.signals.wake.notify_one();
        self.publish_status();
    }

    /// Cancels every queued and running job of `owner`.
    pub(super) fn cancel_owner(self: &Arc<Self>, owner: JobOwner) {
        let mut st = self.state();
        let mut i = 0;
        while i < st.queue.len() {
            if st.queue[i].req.owner == owner {
                let mut job = st.queue.remove(i);
                job.cancel.cancel();
                job.resolve(Err(LlmError::Cancelled));
                job.events.close(&self.rt);
            } else {
                i += 1;
            }
        }
        for slot in &st.slots {
            if let Some(r) = &slot.running
                && r.owner == owner
            {
                r.cancel.cancel();
            }
        }
        drop(st);
        self.publish_status();
    }

    /// Recomputes and publishes `SchedulerStatus` (only when something changed).
    pub(super) fn publish_status(&self) {
        let status = {
            let st = self.state();
            self.status_of(&st)
        };
        self.status.send_if_modified(|s| {
            if *s == status {
                false
            } else {
                *s = status;
                true
            }
        });
    }

    fn status_of(&self, st: &State) -> SchedulerStatus {
        let now = Instant::now();
        let mut waiting: Vec<String> = st
            .queue
            .iter()
            .filter_map(|j| j.deferred.as_ref())
            .filter(|d| d.until > now)
            .map(|d| d.model.clone())
            .chain(st.embed.deferred.as_ref().map(|(_, m)| m.clone()))
            .collect();
        waiting.sort();
        waiting.dedup();
        let lanes = LANES
            .iter()
            .map(|&lane| {
                let slot = &st.slots[idx(lane)];
                let (running, queued) = match lane {
                    Lane::Embed => (
                        st.embed.busy.then_some(cb_types::TaskKind::Embed),
                        u32::try_from(st.embed.reqs.len()).unwrap_or(u32::MAX),
                    ),
                    _ => (
                        slot.running.as_ref().map(|r| r.task),
                        u32::try_from(
                            st.queue
                                .iter()
                                .filter(|j| preferred_lane(st, j) == Some(lane))
                                .count(),
                        )
                        .unwrap_or(u32::MAX),
                    ),
                };
                LaneStatus {
                    lane,
                    model: slot
                        .running
                        .as_ref()
                        .map(|r| r.model.clone())
                        .or_else(|| st.lane_model(lane).map(|(m, _)| m)),
                    running,
                    queued,
                    tokens_per_s: st.stats[idx(lane)].decode,
                }
            })
            .collect();
        let health = LANES
            .iter()
            .map(|&lane| {
                let h = &st.health[idx(lane)];
                LaneHealth {
                    lane,
                    resident: h.resident,
                    vram_ratio: h.ratio,
                    vram_baseline: h.baseline,
                    spilled: h.spilled,
                    tok_s_ema: st.stats[idx(lane)].decode,
                    prefill_tok_s_ema: st.stats[idx(lane)].prefill,
                }
            })
            .collect();
        let dialogue_reserved_until = st.reserved_until().filter(|t| *t > now).and_then(|t| {
            let left = jiff::SignedDuration::try_from(t.saturating_duration_since(now)).ok()?;
            jiff::Timestamp::now().checked_add(left).ok()
        });
        SchedulerStatus {
            lanes,
            health,
            dialogue_reserved_until,
            single_gpu_lane: self.single_lane(st),
            single_model_mode: st.policy.single_model_mode,
            deep_active: st.deep.is_some(),
            eviction_observed: self.gate.eviction_observed(),
            waiting_on_foreign: waiting,
        }
    }
}

/// The lane a queued job would normally run on (for the per-lane queue counts).
fn preferred_lane(st: &State, job: &Job) -> Option<Lane> {
    if st.deep.is_some() {
        return job
            .req
            .models
            .contains(&ModelRole::Deep)
            .then_some(Lane::Gpu);
    }
    job.req.models.iter().find_map(|r| match r {
        ModelRole::Primary | ModelRole::Deep => Some(Lane::Gpu),
        ModelRole::Fast if !st.cpu_lane() => Some(Lane::Gpu),
        ModelRole::Fast => Some(Lane::Cpu),
        ModelRole::Embedding => None,
    })
}

/// The router task: a pass on every wake-up, and at the deadline the last pass asked for.
pub(super) async fn router_loop(inner: Weak<Inner>, signals: Arc<Signals>) {
    loop {
        let next = match inner.upgrade() {
            Some(inner) => inner.tick(),
            None => return,
        };
        let sleep = async {
            match next {
                Some(t) => tokio::time::sleep_until(t).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            () = signals.stop.cancelled() => return,
            () = signals.wake.notified() => {}
            () = sleep => {}
        }
    }
}

/// Wakes the router and the embed lane whenever the host state changes.
pub(super) async fn host_watch(
    mut host: tokio::sync::watch::Receiver<cb_types::HostState>,
    signals: Arc<Signals>,
) {
    loop {
        tokio::select! {
            () = signals.stop.cancelled() => return,
            changed = host.changed() => {
                if changed.is_err() {
                    return;
                }
                signals.wake.notify_one();
                signals.embed.notify_one();
            }
        }
    }
}

/// As soon as `/api/ps` shows a different set of models, deferred work is re-checked (§6.2 R8).
pub(super) async fn ps_watch(inner: Weak<Inner>, signals: Arc<Signals>) {
    let notify = match inner.upgrade() {
        Some(i) => i.gate.ps_changed(),
        None => return,
    };
    loop {
        let changed = notify.notified();
        tokio::pin!(changed);
        changed.as_mut().enable();
        tokio::select! {
            () = signals.stop.cancelled() => return,
            () = changed => {}
        }
        let Some(inner) = inner.upgrade() else { return };
        {
            let now = Instant::now();
            let mut st = inner.state();
            for job in &mut st.queue {
                if let Some(d) = job.deferred.as_mut() {
                    d.until = d.until.min(now);
                }
            }
            if let Some((until, _)) = st.embed.deferred.as_mut() {
                *until = (*until).min(now);
            }
        }
        inner.wake();
    }
}
