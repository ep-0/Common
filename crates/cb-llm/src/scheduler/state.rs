//! The scheduler's shared state (DESIGN §6.2): the queue, the lane slots, attention, Deep mode, lane statistics and
//! health tracking. Everything here is plain data behind one `std::sync::Mutex`, held only for short, non-awaiting
//! critical sections.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cb_ollama::OllamaClient;
use cb_types::{
    Attention, GenMetrics, GpuBackgroundPolicy, HostState, JobId, JobOwner, Lane, LlmAuditRecord,
    ModelProfile, ModelRole, Priority, TaskKind,
};
use tokio::sync::{Notify, oneshot, watch};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::SchedulerStatus;
use super::embed::EmbedQueue;
use super::events::EventTx;
use crate::error::LlmError;
use crate::estimator::TokenEstimator;
use crate::gate::{ModelGate, Purpose};
use crate::job::{GenOutcome, GenRequest};
use crate::profiles::{LanePolicy, ModelProfiles};

/// The three lanes, in status order.
pub(super) const LANES: [Lane; 3] = [Lane::Gpu, Lane::Cpu, Lane::Embed];

/// R2a: the GPU lane starts no non-interactive job this long after an Interactive job ends.
pub(super) const ANTICIPATORY_YIELD: Duration = Duration::from_secs(2);
/// R3: background work may use the GPU lane only after it has been idle this long.
pub(super) const GPU_IDLE_FOR_BACKGROUND: Duration = Duration::from_secs(10);
/// A job waiting this long overrides family affinity.
pub(super) const AFFINITY_OVERRIDE: Duration = Duration::from_secs(20);
/// Background (and Idle) jobs older than this gain one priority level.
pub(super) const AGING: Duration = Duration::from_secs(60);
/// `/api/ps` is polled this often while a lane is busy (§6.2, §7.4).
pub(super) const POLL_EVERY: Duration = Duration::from_secs(5);
/// A ratio this far below the baseline is a spill (or, with the CPU models resident, NUM_PARALLEL inflation).
pub(super) const SPILL_MARGIN: f32 = 0.05;
/// Consecutive low polls before a spill is reported.
pub(super) const SPILL_POLLS: u32 = 2;

pub(super) fn idx(lane: Lane) -> usize {
    match lane {
        Lane::Gpu => 0,
        Lane::Cpu => 1,
        Lane::Embed => 2,
    }
}

pub(super) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Work that may displace another client's model asks (Interactive) or defers (everything else, §7.4).
pub(super) fn purpose_for(priority: Priority) -> Purpose {
    if priority == Priority::Interactive {
        Purpose::Interactive
    } else {
        Purpose::Background
    }
}

/// R2: the tasks that count as a dialogue interaction (critique, also Interactive, runs in the editor and does not
/// reserve the GPU).
pub(super) fn is_dialogue(task: TaskKind) -> bool {
    matches!(
        task,
        TaskKind::DialogueTurn | TaskKind::DialoguePrefill | TaskKind::Harvest
    )
}

/// Options the public `GenRequest` cannot carry.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct JobOpts {
    /// The caller (the repair ladder) reports its attempts to `audit` itself.
    pub audited_by_caller: bool,
    pub prompt_id: Option<&'static str>,
    pub prompt_version: Option<u32>,
}

/// Background work the gate deferred: not routed to `lane` before `until`.
#[derive(Clone, Debug)]
pub(super) struct Deferral {
    pub lane: Lane,
    pub until: Instant,
    pub model: String,
}

/// A submitted generation job. It lives in the queue, moves into a runner task while it runs, and goes back to the
/// queue when it is preempted or deferred.
pub(super) struct Job {
    pub id: JobId,
    pub req: GenRequest,
    pub seq: u64,
    pub enqueued: Instant,
    /// The job's token (the handle's): cancelling it ends the job with `Cancelled`.
    pub cancel: CancellationToken,
    pub events: EventTx,
    pub result: Option<oneshot::Sender<Result<GenOutcome, LlmError>>>,
    pub deferred: Option<Deferral>,
    /// `Started` was emitted before, so the next start emits `Restarted` first.
    pub started_once: bool,
    pub opts: JobOpts,
    /// Characters of every message (the estimator's input).
    pub prompt_chars: usize,
}

impl Job {
    pub fn priority(&self) -> Priority {
        self.req.priority
    }

    pub fn interactive(&self) -> bool {
        self.req.priority == Priority::Interactive
    }

    pub fn deferred_on(&self, lane: Lane, now: Instant) -> bool {
        self.deferred
            .as_ref()
            .is_some_and(|d| d.lane == lane && d.until > now)
    }

    /// Answers the caller once; later calls do nothing.
    pub fn resolve(&mut self, r: Result<GenOutcome, LlmError>) {
        if let Some(tx) = self.result.take() {
            let _ = tx.send(r);
        }
    }

    /// Priority after aging: Background and Idle jobs older than [`AGING`] gain one level.
    pub fn effective_priority(&self, now: Instant) -> u8 {
        let p = self.req.priority as u8;
        if p >= Priority::Background as u8 && now.saturating_duration_since(self.enqueued) >= AGING
        {
            p - 1
        } else {
            p
        }
    }
}

/// The job a lane is running.
pub(super) struct Running {
    pub id: JobId,
    pub owner: JobOwner,
    pub priority: Priority,
    pub task: TaskKind,
    pub model: String,
    /// The job's token (user cancellation).
    pub cancel: CancellationToken,
    /// Child of `cancel`; cancelled alone to preempt (R1) or drain.
    pub run: CancellationToken,
    pub started: Instant,
    pub est: Duration,
    pub preempting: bool,
}

#[derive(Default)]
pub(super) struct Slot {
    pub running: Option<Running>,
    pub last_family: Option<&'static str>,
    /// Drains in progress (`update_profiles`, calibration, Deep): no new job starts while > 0.
    pub paused: u32,
}

/// Throughput EMAs of one lane, from Ollama's counters.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct LaneStats {
    pub decode: Option<f32>,
    pub prefill: Option<f32>,
}

const EMA_ALPHA: f32 = 0.3;

impl LaneStats {
    pub fn observe(&mut self, m: &cb_ollama::RawMetrics) {
        let rate = |count: Option<u32>, ns: Option<u64>| match (count, ns) {
            (Some(c), Some(ns)) if c > 0 && ns > 0 => Some(c as f32 / (ns as f32 / 1e9)),
            _ => None,
        };
        let ema = |prev: Option<f32>, x: f32| Some(prev.map_or(x, |p| p + EMA_ALPHA * (x - p)));
        if let Some(d) = rate(m.eval_count, m.eval_duration) {
            self.decode = ema(self.decode, d);
        }
        let fresh = m
            .prompt_eval_count
            .map(|c| c.saturating_sub(m.prompt_eval_cached_count.unwrap_or(0)));
        if let Some(p) = rate(fresh, m.prompt_eval_duration) {
            self.prefill = ema(self.prefill, p);
        }
    }
}

/// `/api/ps` health of one lane's model (§7.4 spill detection).
#[derive(Clone, Debug, Default)]
pub(super) struct HealthTrack {
    /// The model and context the figures belong to.
    pub key: Option<(String, u32)>,
    pub resident: bool,
    pub ratio: Option<f32>,
    pub baseline: Option<f32>,
    pub below: u32,
    pub spilled: bool,
}

/// Deep mode (§6.2 exclusivity, §7.3 RAM gate).
#[derive(Clone, Debug)]
pub(super) struct DeepOn {
    pub model: String,
    pub last_used: Instant,
}

pub(super) struct State {
    pub profiles: ModelProfiles,
    pub policy: LanePolicy,
    pub queue: Vec<Job>,
    pub slots: [Slot; 3],
    pub attention: Attention,
    /// R2: the last dialogue interaction (a dialogue job submitted or finished, Composing or AwaitingReply).
    pub last_dialogue: Option<Instant>,
    /// R2a: when the last Interactive job ended.
    pub last_interactive_end: Option<Instant>,
    pub gpu_idle_since: Instant,
    pub deep: Option<DeepOn>,
    pub shutting_down: bool,
    /// R6 forced by a Primary ratio drop while the CPU models were resident, on this server instance.
    pub ratio_r6: Option<u64>,
    pub stats: [LaneStats; 3],
    pub health: [HealthTrack; 3],
    /// vram_ratio baselines per (model, num_ctx): from calibration, else the first ratio seen after our load.
    pub baselines: HashMap<(String, u32), f32>,
    pub embed: EmbedQueue,
    /// Maintenance operations (calibration, probe, Deep entry) in progress: they count as "loading" for polling.
    pub maint_busy: u32,
    pub seq: u64,
}

impl State {
    pub fn new(profiles: ModelProfiles, policy: LanePolicy, now: Instant) -> Self {
        Self {
            profiles,
            policy,
            queue: Vec::new(),
            slots: Default::default(),
            attention: Attention::Idle,
            last_dialogue: None,
            last_interactive_end: None,
            gpu_idle_since: now.checked_sub(GPU_IDLE_FOR_BACKGROUND).unwrap_or(now),
            deep: None,
            shutting_down: false,
            ratio_r6: None,
            stats: [LaneStats::default(); 3],
            health: Default::default(),
            baselines: HashMap::new(),
            embed: EmbedQueue::default(),
            maint_busy: 0,
            seq: 0,
        }
    }

    pub fn next_seq(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }

    /// The chat profile a role runs with on a lane (R7: Fast on the GPU lane is the one GPU profile).
    pub fn profile_for(&self, lane: Lane, role: ModelRole) -> Option<ModelProfile> {
        match (lane, role) {
            (Lane::Gpu, ModelRole::Primary) => Some(self.profiles.primary.clone()),
            (Lane::Gpu, ModelRole::Fast) if self.policy.single_model_mode => {
                Some(self.profiles.primary.clone())
            }
            (Lane::Gpu, ModelRole::Fast) if self.policy.fast_on_gpu => {
                Some(self.profiles.fast.clone())
            }
            (Lane::Gpu, ModelRole::Deep) => self.profiles.deep.clone(),
            (Lane::Cpu, ModelRole::Fast) if self.cpu_lane() => Some(self.profiles.fast.clone()),
            _ => None,
        }
    }

    /// Whether the Fast model has a lane of its own on the processor.
    pub fn cpu_lane(&self) -> bool {
        !self.policy.single_model_mode && !self.policy.fast_on_gpu
    }

    /// The chat or embed model a lane hosts now (status, health), with its `num_ctx`.
    pub fn lane_model(&self, lane: Lane) -> Option<(String, u32)> {
        match lane {
            Lane::Gpu => match &self.deep {
                Some(d) => self
                    .profiles
                    .deep
                    .as_ref()
                    .map(|p| (d.model.clone(), p.num_ctx)),
                None => Some((
                    self.profiles.primary.name.clone(),
                    self.profiles.primary.num_ctx,
                )),
            },
            Lane::Cpu => self
                .cpu_lane()
                .then(|| (self.profiles.fast.name.clone(), self.profiles.fast.num_ctx)),
            Lane::Embed => self
                .profiles
                .embed
                .as_ref()
                .map(|e| (e.name.clone(), e.num_ctx)),
        }
    }

    /// R2: a dialogue is active (Composing/AwaitingReply, or an interaction within `gpu_reservation_secs`).
    pub fn reserved_until(&self) -> Option<Instant> {
        let window = Duration::from_secs(u64::from(self.policy.gpu_reservation_secs));
        self.last_dialogue.map(|t| t + window)
    }

    pub fn r2(&self, now: Instant) -> bool {
        matches!(
            self.attention,
            Attention::Composing { .. } | Attention::AwaitingReply { .. }
        ) || self.reserved_until().is_some_and(|t| now < t)
    }

    /// R2a: 2 s after an Interactive job, and while Composing.
    pub fn r2a(&self, now: Instant) -> bool {
        matches!(self.attention, Attention::Composing { .. }) || self.just_answered(now)
    }

    /// The first half of R2a: an Interactive job ended a moment ago, and another may follow it.
    pub fn just_answered(&self, now: Instant) -> bool {
        self.last_interactive_end
            .is_some_and(|t| now < t + ANTICIPATORY_YIELD)
    }

    pub fn gpu_for_background(&self) -> GpuBackgroundPolicy {
        self.policy.gpu_for_background
    }

    pub fn any_busy(&self) -> bool {
        self.slots.iter().any(|s| s.running.is_some()) || self.embed.busy || self.maint_busy > 0
    }

    pub fn lane_idle(&self, lane: Lane) -> bool {
        match lane {
            Lane::Embed => !self.embed.busy,
            l => self.slots[idx(l)].running.is_none(),
        }
    }
}

/// Signals shared by the background tasks without keeping the scheduler alive.
#[derive(Default)]
pub(super) struct Signals {
    /// Wakes the router.
    pub wake: Notify,
    /// Wakes the embed lane.
    pub embed: Notify,
    /// Wakes the `/api/ps` poller.
    pub health: Notify,
    /// A lane went idle (drains wait on it).
    pub idle: Notify,
    /// Stops every background task.
    pub stop: CancellationToken,
}

pub(super) type FreeRamProbe = Arc<dyn Fn() -> u64 + Send + Sync>;

/// Everything the scheduler's tasks share.
pub(super) struct Inner {
    pub client: OllamaClient,
    pub gate: ModelGate,
    pub estimator: TokenEstimator,
    pub status: watch::Sender<SchedulerStatus>,
    pub state: Mutex<State>,
    pub signals: Arc<Signals>,
    pub rt: tokio::runtime::Handle,
    pub audit: Arc<dyn Fn(LlmAuditRecord) + Send + Sync>,
    pub host: watch::Receiver<HostState>,
    /// Which models there are on this PC is still being found out.
    pub choosing: std::sync::atomic::AtomicBool,
    /// Serializes calibration, the probe, Deep entry and exit, `update_profiles` and `release_models`.
    pub maint: tokio::sync::Mutex<()>,
    pub free_ram: Mutex<Option<FreeRamProbe>>,
    /// Models a prewarm is loading right now (prewarm is idempotent).
    pub prewarming: Mutex<HashSet<String>>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.signals.stop.cancel();
    }
}

/// What the host watch says about dispatching (§8.10: a down host makes stages wait, not fail, in cb-enrich).
pub(super) enum HostGate {
    Ready,
    /// Probing or Starting, or the models are not chosen yet: keep jobs queued.
    Wait,
    /// Not installed, unreachable or stopping: fail queued work.
    Down(LlmError),
}

impl Inner {
    pub fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    pub fn host_gate(&self) -> HostGate {
        match &*self.host.borrow() {
            HostState::External { .. } | HostState::Owned { .. }
                if self.choosing.load(std::sync::atomic::Ordering::Acquire) =>
            {
                HostGate::Wait
            }
            HostState::External { .. } | HostState::Owned { .. } => HostGate::Ready,
            HostState::Probing | HostState::Starting { .. } => HostGate::Wait,
            HostState::NotInstalled => {
                HostGate::Down(LlmError::Unavailable("Ollama is not installed".to_owned()))
            }
            HostState::Unreachable { error } => {
                HostGate::Down(LlmError::Unavailable(error.clone()))
            }
            HostState::Stopping => HostGate::Down(LlmError::ShuttingDown),
        }
    }

    /// `owned` | `external` (as recorded in `CalibrationResult::host_mode`).
    pub fn host_mode(&self) -> &'static str {
        match &*self.host.borrow() {
            HostState::Owned { .. } => "owned",
            _ => "external",
        }
    }

    /// Free RAM from the probe cb-core installs; `None` when no probe is installed.
    pub fn free_ram(&self) -> Option<u64> {
        let probe = lock(&self.free_ram).clone();
        probe.map(|p| p())
    }

    pub fn wake(&self) {
        self.signals.wake.notify_one();
        self.signals.embed.notify_one();
        self.signals.health.notify_one();
    }

    pub fn audit(&self, rec: LlmAuditRecord) {
        (self.audit)(rec);
    }

    /// An audit record for one model call attempt.
    #[expect(clippy::too_many_arguments, reason = "one flat record")]
    pub fn audit_attempt(
        &self,
        task: TaskKind,
        opts: JobOpts,
        model: &str,
        lane: Lane,
        attempt: u8,
        outcome: impl Into<String>,
        issues: Vec<String>,
        raw: String,
        metrics: Option<GenMetrics>,
        owner: JobOwner,
    ) {
        self.audit(LlmAuditRecord {
            at: jiff::Timestamp::now(),
            task,
            prompt_id: opts.prompt_id.map(str::to_owned),
            prompt_version: opts.prompt_version,
            model: model.to_owned(),
            lane,
            attempt,
            outcome: outcome.into(),
            issues,
            raw,
            metrics,
            owner: Some(owner),
        });
    }
}
