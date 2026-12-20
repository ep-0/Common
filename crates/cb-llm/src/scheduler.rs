//! The three-lane LLM scheduler (DESIGN §6.2): GPU (Primary), CPU (Fast) and Embed lanes, one slot each, running
//! concurrently; routing rules R1 to R8; Deep exclusivity; calibration and the co-residency probe (§7.3).
//!
//! Layout: `state` (the shared state behind one mutex), `router` (queue order, routing rules, preemption, status),
//! `runner` (one job on one lane, through the lifecycle gate), `events` (the coalescing event channel), `embed` (the
//! Embed lane and R5 batching), `ladder` (the §8.10 failure ladder), `maint` (drains, `update_profiles`, prewarm,
//! quit), `calibrate` (§7.3 calibration and the co-residency probe), `deep` (Deep mode and its RAM watchdog) and
//! `health` (`/api/ps` polling and spill detection).
//!
//! Background tasks (router, Embed lane, health poller, host and `/api/ps` watchers) hold only weak references, so
//! dropping the last `Scheduler` clone stops them.

mod calibrate;
mod deep;
mod embed;
mod events;
mod health;
mod ladder;
mod maint;
mod router;
mod runner;
mod state;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use cb_ollama::OllamaClient;
use cb_types::{
    Attention, CalibrationResult, CoResidencyReport, HostState, JobId, JobOwner, Lane, LaneStatus,
    LlmAuditRecord, ModelProfile, ModelRole, Priority, PromptRequest, StructuredOutput, Timestamp,
};
use tokio::sync::{oneshot, watch};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::error::LlmError;
use crate::estimator::TokenEstimator;
use crate::gate::ModelGate;
use crate::job::{EmbedKind, GenEvent, GenRequest, JobHandle, Validated};
use crate::profiles::{LanePolicy, ModelProfiles};
use crate::seams::{Asker, ModelUseSink};
use events::{EVENT_CAPACITY, EventTx};
use ladder::Listener;
use state::{Inner, Job, JobOpts, Signals, State};

/// Live health of one lane's model, from `/api/ps` (polled every 5 s only while a lane is busy) and lane throughput.
#[derive(Clone, Debug, PartialEq)]
pub struct LaneHealth {
    pub lane: Lane,
    pub resident: bool,
    /// Live `size_vram / size`.
    pub vram_ratio: Option<f32>,
    /// From calibration, else the first ratio seen after our load this session.
    pub vram_baseline: Option<f32>,
    /// `vram_ratio < baseline - 0.05` on two consecutive polls (§7.4).
    pub spilled: bool,
    pub tok_s_ema: Option<f32>,
    pub prefill_tok_s_ema: Option<f32>,
}

/// The scheduler's published state ([`Scheduler::status`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SchedulerStatus {
    pub lanes: Vec<LaneStatus>,
    pub health: Vec<LaneHealth>,
    /// R2 GPU reservation in force until then.
    pub dialogue_reserved_until: Option<Timestamp>,
    /// R6.
    pub single_gpu_lane: bool,
    /// R7.
    pub single_model_mode: bool,
    pub deep_active: bool,
    /// R6 forced for this session by `gate::ModelGate::after_load`.
    pub eviction_observed: bool,
    /// Models whose foreign copy background work is waiting on (`WaitReason::ForeignModel`).
    pub waiting_on_foreign: Vec<String>,
}

/// The LLM scheduler. Cheap to clone (an `Arc` inside, including the [`ModelGate`]).
#[derive(Clone)]
pub struct Scheduler {
    inner: Arc<Inner>,
}

impl Scheduler {
    /// Starts the lane tasks and the router on `rt`. `client` is a clone of the host's `OllamaClient` (it follows
    /// `set_base_url`); `audit` receives one record per model call attempt (the `llm_audit` ring, §8.10).
    ///
    /// The `sink` must not call back into the scheduler: it is consulted while the scheduler's state is locked.
    #[must_use]
    pub fn new(
        client: OllamaClient,
        profiles: ModelProfiles,
        policy: LanePolicy,
        host: watch::Receiver<HostState>,
        sink: Arc<dyn ModelUseSink>,
        asker: Arc<dyn Asker>,
        audit: Arc<dyn Fn(LlmAuditRecord) + Send + Sync>,
        rt: &tokio::runtime::Handle,
    ) -> Self {
        let gate = ModelGate::new(client.clone(), sink, asker, policy.allow_evict_foreign);
        let (status, _) = watch::channel(SchedulerStatus::default());
        let signals = Arc::new(Signals::default());
        let inner = Arc::new(Inner {
            client,
            gate,
            estimator: TokenEstimator::default(),
            status,
            state: Mutex::new(State::new(profiles, policy, Instant::now())),
            signals: Arc::clone(&signals),
            rt: rt.clone(),
            audit,
            host: host.clone(),
            choosing: std::sync::atomic::AtomicBool::new(false),
            maint: tokio::sync::Mutex::new(()),
            free_ram: Mutex::new(None),
            prewarming: Mutex::new(std::collections::HashSet::new()),
        });
        let weak = Arc::downgrade(&inner);
        rt.spawn(router::router_loop(weak.clone(), Arc::clone(&signals)));
        rt.spawn(embed::embed_loop(weak.clone(), Arc::clone(&signals)));
        rt.spawn(health::health_loop(weak.clone(), Arc::clone(&signals)));
        rt.spawn(router::host_watch(host, Arc::clone(&signals)));
        rt.spawn(router::ps_watch(weak, signals));
        inner.publish_status();
        Self { inner }
    }

    /// Queues a job. Never blocks.
    pub fn submit(&self, req: GenRequest) -> JobHandle {
        self.inner.submit(req, JobOpts::default())
    }

    /// Runs the failure ladder (§8.10): length -> `num_predict` x2; local syntactic repair; one validator-feedback
    /// repair; fallback.
    pub async fn structured<T: StructuredOutput>(
        &self,
        p: PromptRequest,
        priority: Priority,
        models: Vec<ModelRole>,
        owner: JobOwner,
    ) -> Result<Validated<T>, LlmError> {
        self.inner
            .structured(p, priority, models, owner, None)
            .await
    }

    /// Like [`Scheduler::structured`], but streams one top-level JSON string field as it is generated
    /// ([`crate::PartialJsonString`]), e.g. `"rewrite"`. Only the first model call streams; if that call is preempted
    /// and restarted (`GenEvent::Restarted`) or repaired, streaming stops and the final value arrives with the result.
    pub async fn structured_streaming<T: StructuredOutput>(
        &self,
        p: PromptRequest,
        priority: Priority,
        models: Vec<ModelRole>,
        owner: JobOwner,
        field: &'static str,
        on_text: Box<dyn Fn(&str) + Send + Sync>,
    ) -> Result<Validated<T>, LlmError> {
        self.inner
            .structured(p, priority, models, owner, Some(Listener::Field(field, on_text)))
            .await
    }

    /// Like [`Scheduler::structured`], and tells `on` of everything that happens on the way, also when a call is made
    /// again: so that one can show that the model is at work.
    pub async fn structured_watched<T: StructuredOutput>(
        &self,
        p: PromptRequest,
        priority: Priority,
        models: Vec<ModelRole>,
        owner: JobOwner,
        on: Box<dyn Fn(&GenEvent) + Send + Sync>,
    ) -> Result<Validated<T>, LlmError> {
        self.inner
            .structured(p, priority, models, owner, Some(Listener::Events(on)))
            .await
    }

    /// What a chat role would really run now: the model that was chosen for this PC and the context it is loaded with,
    /// which need not be what the settings say. `None` for a deeper model nobody has set up, and for embeddings.
    #[must_use]
    pub fn profile(&self, role: ModelRole) -> Option<ModelProfile> {
        let st = self.inner.state();
        match role {
            ModelRole::Primary => Some(st.profiles.primary.clone()),
            ModelRole::Fast => Some(st.profiles.fast.clone()),
            ModelRole::Deep => st.profiles.deep.clone(),
            ModelRole::Embedding => None,
        }
    }

    /// Embed lane only (R5: up to 32 texts or a 50 ms window per call). Never serialized behind the 4B.
    pub async fn embed(
        &self,
        texts: Vec<String>,
        kind: EmbedKind,
        priority: Priority,
    ) -> Result<Vec<Vec<f32>>, LlmError> {
        self.inner.embed(texts, kind, priority).await
    }

    /// Cancels every queued and running job of `owner`.
    pub fn cancel_owner(&self, owner: JobOwner) {
        self.inner.cancel_owner(owner);
    }

    /// Attention feeds R2 (GPU reservation) and the anticipatory yield (2 s after an Interactive job; Composing).
    pub fn set_attention(&self, a: Attention) {
        {
            let mut st = self.inner.state();
            if matches!(
                a,
                Attention::Composing { .. } | Attention::AwaitingReply { .. }
            ) {
                st.last_dialogue = Some(Instant::now());
            }
            st.attention = a;
        }
        self.inner.signals.wake.notify_one();
        self.inner.publish_status();
    }

    /// Preload on intent (Discuss hover, mode picker, Study opened, capture). Idempotent; ignored if Deep is active.
    /// `Purpose::Background`: it never asks and never displaces a foreign model (a Defer simply drops the prewarm).
    pub fn prewarm(&self, role: ModelRole) {
        self.inner.prewarm(role);
    }

    /// §7.3: measures each `num_ctx` in 16384, 12288, 8192 (stopping at the first that meets the floor), records the
    /// `vram_ratio` baseline, and picks `num_ctx` by throughput, never by full residency. Every unload and load between
    /// measurements goes through the gate (`Purpose::UserInitiated`): if another client holds the Primary (or the GPU)
    /// the user is asked first, and a "no" ends calibration with `LlmError::ForeignModel`. Returns the result; cb-core
    /// stores it (and records the server's KV cache type: the result says `f16`, which the scheduler cannot see).
    pub async fn calibrate_primary(&self, floor_tok_s: f32) -> Result<CalibrationResult, LlmError> {
        self.inner.calibrate_primary(floor_tok_s).await
    }

    /// Loads Fast and Embed beside a resident Primary (through the gate); checks the Primary's `vram_ratio` did not
    /// drop by more than 5 points (failure -> R6) and measures the Primary's decode while both CPU lanes run (slowdown
    /// > 15% -> R2b). The flags apply at once; cb-core stores the report for `effective_profiles`.
    pub async fn probe_co_residency(&self) -> Result<CoResidencyReport, LlmError> {
        self.inner.probe_co_residency().await
    }

    /// Exclusive: `gate.unload(Primary, Fast, Embed, Purpose::UserInitiated)` (ours are unloaded; a foreign one asks,
    /// and a "no" refuses Deep), then the RAM gate (§7.3: 12 GB free before loading), then `gate.admit(Deep)`. The
    /// Deep RAM watchdog unloads Deep through `gate.unload(Background)`: a Deep model another client loaded is never
    /// unloaded, Deep mode just ends. Free RAM comes from [`Scheduler::set_free_ram_probe`]; without a probe Deep is
    /// refused.
    pub async fn enter_deep(&self) -> Result<(), LlmError> {
        self.inner.enter_deep().await
    }

    /// Ends Deep mode (unloading Deep through the gate if it is ours) and resumes the normal lanes.
    pub async fn leave_deep(&self) {
        self.inner.leave_deep().await;
    }

    /// The shared chars-per-token estimator.
    #[must_use]
    pub fn estimator(&self) -> &TokenEstimator {
        &self.inner.estimator
    }

    /// The published scheduler state.
    #[must_use]
    pub fn status(&self) -> watch::Receiver<SchedulerStatus> {
        self.inner.status.subscribe()
    }

    /// Drains the affected lanes, then calls `gate.unload(Purpose::UserInitiated)` for every model of ours whose load
    /// options change, before the new profile is used, so the identical-load-options invariant holds between unloads
    /// (§12). A model that is not ours is never unloaded here: it was not loaded with our old options, and the next
    /// request with the new profile goes through `gate.admit` like any other.
    pub async fn update_profiles(&self, p: ModelProfiles, policy: LanePolicy) {
        self.inner.update_profiles(p, policy).await;
    }

    /// Keeps work queued until [`Self::models_chosen`], also when Ollama is there: the profiles may name a model that
    /// is not on this PC.
    pub fn wait_for_models(&self) {
        self.inner.choosing.store(true, std::sync::atomic::Ordering::Release);
    }

    /// The profiles are the ones to work with.
    pub fn models_chosen(&self) {
        if self.inner.choosing.swap(false, std::sync::atomic::Ordering::AcqRel) {
            self.inner.signals.wake.notify_one();
        }
    }

    /// Cancels everything and refuses new work (`LlmError::ShuttingDown`).
    pub async fn shutdown(&self) {
        self.inner.shutdown().await;
    }

    /// EXTERNAL quit (§6.4): `gate.unload(m, Purpose::Quit)` for every model in "ours", in parallel, at most
    /// `per_model` each; foreign models are never touched. Returns the names actually unloaded.
    pub async fn release_models(&self, per_model: Duration) -> Vec<String> {
        self.inner.release_models(per_model).await
    }

    /// Additive (beyond §4.7): gives the memory back while nothing needs it. With work on any lane, or a model on its
    /// way in, it does nothing. Only models in "ours" are unloaded, as at quit; the next request loads them again.
    /// Returns the names actually unloaded, or `None` when there was work.
    pub async fn free_memory(&self) -> Option<Vec<String>> {
        self.inner.free_memory().await
    }

    /// Additive (beyond §4.7): the free-RAM figure for the Deep RAM gate (§7.3: 12 GB free before loading, unloaded
    /// below 2 GB). cb-core installs `cb_ollama_host::free_ram_bytes` (cb-llm cannot depend on it). Until a probe is
    /// installed, `enter_deep` refuses (unknown free memory is treated as none) and the watchdog cannot fire.
    pub fn set_free_ram_probe(&self, probe: Arc<dyn Fn() -> u64 + Send + Sync>) {
        *state::lock(&self.inner.free_ram) = Some(probe);
    }
}

impl Inner {
    pub(crate) fn submit(self: &Arc<Self>, req: GenRequest, opts: JobOpts) -> JobHandle {
        let (ev_tx, ev_rx) = async_channel::bounded(EVENT_CAPACITY);
        let (res_tx, res_rx) = oneshot::channel();
        let cancel = CancellationToken::new();
        let id = JobId::new();
        let handle = JobHandle::new(id, ev_rx, cancel.clone(), res_rx);
        let prompt_chars = req.messages.iter().map(|m| m.content.chars().count()).sum();
        let mut job = Job {
            id,
            req,
            seq: 0,
            enqueued: Instant::now(),
            cancel: cancel.clone(),
            events: EventTx::new(ev_tx),
            result: Some(res_tx),
            deferred: None,
            started_once: false,
            opts,
            prompt_chars,
        };
        let usable = job
            .req
            .models
            .iter()
            .any(|r| matches!(r, ModelRole::Primary | ModelRole::Fast | ModelRole::Deep));
        {
            let mut st = self.state();
            let refusal = if st.shutting_down {
                Some(LlmError::ShuttingDown)
            } else if !usable {
                Some(LlmError::Unavailable(
                    "no chat model role was requested (embeddings go through embed())".to_owned(),
                ))
            } else if job.req.models.iter().all(|r| *r == ModelRole::Deep)
                && st.profiles.deep.is_none()
            {
                Some(LlmError::Unavailable(
                    "no Deep model is configured".to_owned(),
                ))
            } else {
                None
            };
            if let Some(e) = refusal {
                drop(st);
                job.resolve(Err(e));
                job.events.close(&self.rt);
                return handle;
            }
            job.seq = st.next_seq();
            if state::is_dialogue(job.req.task) {
                st.last_dialogue = Some(job.enqueued);
            }
            let position = st
                .queue
                .iter()
                .filter(|j| j.req.priority <= job.req.priority)
                .count();
            job.events.push(GenEvent::Queued {
                position: u32::try_from(position).unwrap_or(u32::MAX),
            });
            st.queue.push(job);
        }
        // A cancelled handle (or a dropped one) takes a queued job out at once.
        let weak = Arc::downgrade(self);
        self.rt.spawn(async move {
            cancel.cancelled().await;
            if let Some(inner) = weak.upgrade() {
                inner.signals.wake.notify_one();
            }
        });
        self.signals.wake.notify_one();
        self.publish_status();
        handle
    }
}
