//! THE LIFECYCLE GATE (DESIGN §7.4). The only code that sends `keep_alive:0` (`OllamaClient::unload`) or lets a request
//! through that may load or reload a model (chat, embed, `OllamaClient::load`). Every lane task, prewarm,
//! `calibrate_primary`, `probe_co_residency`, `enter_deep`/`leave_deep`, the Deep RAM watchdog, `update_profiles` and
//! `release_models` call it. `cargo xtask check-contracts` fails if `.unload(` or `.load(` on `OllamaClient` appears in
//! non-test code outside this file.
//!
//! Rules, identical for every role (Primary, Fast, Embed, Deep):
//! - **Ours** (loaded by our request on the current server instance, §6.2): used and unloaded freely.
//! - **Foreign** = resident and not ours, whatever its options. The app never sends a foreign copy a request.
//! - Displacing a foreign model needs approval (`allow_evict_foreign`, else ask Interactive/UserInitiated work through
//!   the [`Asker`]; Background defers; Quit never asks and never touches a foreign model). Questions are coalesced: at
//!   most one is outstanding per model, and every request waiting on it gets the same answer.
//!
//! Implementation notes:
//! - The `/api/ps` snapshot is cached for at most 2 s ([`PS_MAX_AGE`]) and tagged with the server instance; every
//!   refresh drops models that vanished from "ours" (`ModelUseSink::unloaded`). A `WillLoad` is always decided on a
//!   snapshot taken during that admission, so a model another client loaded moments ago is never displaced unseen.
//! - A `WillLoad` admission registers a pending load of the model: a second admission for the same model waits until
//!   the first load is observed ([`ModelGate::after_load`]), so two of our own requests never make each other look
//!   foreign.
//! - An approved displacement is carried out here, before the caller's request: the foreign copy is unloaded with an
//!   approved `keep_alive:0`, so the model we then use is always our own load with our options and keep_alive, and an
//!   approved displacement is never mistaken for an eviction.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use arc_swap::ArcSwap;
use cb_ollama::{
    Expiry, KeepAlive, LoadOptions, OllamaClient, OllamaError, RawMetrics, RunningModel,
};
use cb_types::{QuestionId, UserQuestion};
use futures::FutureExt as _;
use futures::future::{BoxFuture, Shared};
use tokio::sync::{Notify, watch};
use tokio::time::Instant;

use crate::seams::{Asker, ModelUseSink};

#[cfg(any(test, feature = "testing"))]
mod fake;
#[cfg(any(test, feature = "testing"))]
pub use fake::{FakeAnswer, FakeAsker};

/// Choice id of a gate question that approves displacing the foreign model (unload it, then load our own copy).
pub const CHOICE_ALLOW: &str = "allow";
/// Choice id of a gate question that refuses; the request fails with `LlmError::ForeignModel`.
pub const CHOICE_DENY: &str = "deny";

/// The longest a cached `/api/ps` snapshot is trusted before a dispatch (§6.2).
pub(crate) const PS_MAX_AGE: Duration = Duration::from_secs(2);
/// How long background work waits before asking the gate again (§7.4).
pub(crate) const FOREIGN_RECHECK: Duration = Duration::from_secs(30);
/// A reply whose `load_duration` is above this really loaded the model (a resident model reports a few ms).
const OURS_LOAD_MS: u64 = 300;
/// `OLLAMA_MAX_LOADED_MODELS` as the app runs an owned server (§6.2); lowered when an eviction is observed.
const DEFAULT_CAPACITY: usize = 3;
/// Upper bound of one `keep_alive:0` request when the caller gives none.
const UNLOAD_TIMEOUT: Duration = Duration::from_secs(10);
/// Our own unloads are remembered this long, so they are never counted as evictions.
const OWN_UNLOAD_MEMORY: Duration = Duration::from_secs(30);
/// A model whose keep_alive runs out within this margin may vanish by itself; that is not an eviction.
const NATURAL_EXPIRY_SLACK: Duration = Duration::from_secs(10);
/// Re-evaluations of one admission (each approved displacement or waited-for load is one) before giving up.
const MAX_ADMIT_ROUNDS: usize = 8;

/// Who wants the model; decides what happens when another client's model is in the way.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Purpose {
    /// Dialogue, critique, harvest: asks when `allow_evict_foreign` is unset.
    Interactive,
    /// Calibrate, benchmark, Deep, the R7 switch: asks when `allow_evict_foreign` is unset.
    UserInitiated,
    /// Enrichment, embeddings, prewarm: never asks; defers.
    Background,
    /// `release_models`: never asks and never touches a foreign model.
    Quit,
}

/// Where the request would place the model.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Placement {
    /// `num_gpu` unset.
    Gpu,
    /// `num_gpu: 0`.
    Cpu,
}

/// What the `/api/ps` snapshot (no older than 2 s) says about the model and the server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Residency {
    /// Not loaded.
    Absent,
    /// Loaded by our request on the current server instance.
    Ours,
    /// Loaded and not ours, whatever its options.
    Foreign {
        /// `size_vram > 0`.
        on_gpu: bool,
        /// Remaining lifetime from `expires_at` (`None` = unparseable).
        expiry: Option<Expiry>,
    },
}

/// The gate's answer to [`ModelGate::admit`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Admission {
    /// Resident and ours: identical load options by the invariant, no load.
    Ready,
    /// Absent and displaces nothing foreign: the request will load it (then "ours" is decided as in §6.2).
    WillLoad,
    /// Background work that would displace a foreign model: wait (`WaitReason::ForeignModel`), re-check every 30 s.
    Defer {
        /// The foreign model in the way.
        model: String,
        /// When to ask the gate again (30 s, or sooner when `/api/ps` shows the model gone).
        recheck: Duration,
    },
    /// The user declined (or Quit): the caller fails with `LlmError::ForeignModel`.
    Refused {
        /// The foreign model that would have been displaced.
        model: String,
    },
}

/// The result of [`ModelGate::unload`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UnloadOutcome {
    /// Ours (or an approved foreign copy): `keep_alive:0` sent and confirmed.
    Unloaded,
    /// Not resident: nothing sent.
    NotResident,
    /// Foreign, Background or Quit purpose: nothing sent.
    SkippedForeign,
    /// Foreign and the user declined: nothing sent. Also the answer when the server could not be reached or rejected
    /// the unload (nothing changed).
    Refused,
}

/// How a request that found its model absent ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LoadObservation {
    /// The reply carried `load_duration`: ours if above 300 ms.
    Done {
        /// The reply's `load_duration` in milliseconds.
        load_duration_ms: u64,
    },
    /// Cancelled or preempted before the reply carried `load_duration`: `/api/ps` is re-read; resident with
    /// `context_length` == our `num_ctx` and absent from the pre-dispatch snapshot -> ours; absent -> not ours; other
    /// `context_length` -> foreign.
    Interrupted,
}

/// The lifecycle gate. Cheap to clone (an `Arc` inside); the scheduler owns one and hands clones to its lane tasks.
#[derive(Clone)]
pub struct ModelGate {
    inner: Arc<GateInner>,
}

type Answer = Option<(String, bool)>;

struct GateInner {
    client: OllamaClient,
    sink: Arc<dyn ModelUseSink>,
    asker: Arc<dyn Asker>,
    allow_evict_foreign: ArcSwap<Option<bool>>,
    ps: Mutex<PsCache>,
    /// Serializes `/api/ps` refreshes, so an older answer never overwrites a newer one.
    refresh_lock: tokio::sync::Mutex<()>,
    /// The server's assumed model capacity (3, or the resident count seen at an observed eviction).
    capacity: AtomicUsize,
    eviction_observed: AtomicBool,
    /// The instance the capacity and the eviction flag were observed on.
    eviction_instance: AtomicU64,
    /// At most one outstanding question per foreign model.
    questions: Mutex<HashMap<String, Shared<BoxFuture<'static, Answer>>>>,
    /// Loads we sent and have not observed yet.
    pending: Mutex<HashMap<String, PendingLoad>>,
    /// Our own recent `keep_alive:0` requests (never counted as evictions).
    own_unloads: Mutex<Vec<(String, Instant)>>,
    /// Signalled when a refreshed snapshot lists a different set of models.
    ps_changed: Arc<Notify>,
}

#[derive(Default)]
struct PsCache {
    at: Option<Instant>,
    instance: u64,
    models: Vec<RunningModel>,
}

struct PendingLoad {
    num_ctx: u32,
    placement: Placement,
    instance: u64,
    done: watch::Sender<bool>,
}

/// The decision about one foreign model in the way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Approval {
    Approved,
    Defer,
    Refused,
}

/// What stands between a request and its model.
enum Obstacle {
    /// Resident and ours.
    Ours { context_length: u32 },
    /// Absent, and nothing foreign is displaced.
    Clear,
    /// A foreign model would be displaced.
    Foreign {
        victim: String,
        expiry: Option<Expiry>,
    },
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl ModelGate {
    /// A gate over `client`. `allow_evict_foreign` is the setting (`None` = ask).
    #[must_use]
    pub fn new(
        client: OllamaClient,
        sink: Arc<dyn ModelUseSink>,
        asker: Arc<dyn Asker>,
        allow_evict_foreign: Option<bool>,
    ) -> Self {
        Self {
            inner: Arc::new(GateInner {
                client,
                sink,
                asker,
                allow_evict_foreign: ArcSwap::from_pointee(allow_evict_foreign),
                ps: Mutex::new(PsCache::default()),
                refresh_lock: tokio::sync::Mutex::new(()),
                capacity: AtomicUsize::new(DEFAULT_CAPACITY),
                eviction_observed: AtomicBool::new(false),
                eviction_instance: AtomicU64::new(0),
                questions: Mutex::new(HashMap::new()),
                pending: Mutex::new(HashMap::new()),
                own_unloads: Mutex::new(Vec::new()),
                ps_changed: Arc::new(Notify::new()),
            }),
        }
    }

    /// Follows the setting (from `Scheduler::update_profiles`' `LanePolicy::allow_evict_foreign`).
    pub fn set_allow_evict_foreign(&self, v: Option<bool>) {
        self.inner.allow_evict_foreign.store(Arc::new(v));
    }

    /// Before every request naming `model`. A request DISPLACES a foreign model when (a) `model` itself is resident
    /// and not ours (same name, any options: `/api/ps` cannot show `num_thread`, so a foreign copy is never assumed to
    /// match and any request may reload it), or (b) placement is Gpu and a foreign model has `size_vram > 0`, or (c)
    /// the resident count would exceed the server's capacity (3, lowered to the count seen at an observed eviction)
    /// while a foreign model is resident. Displacing needs approval: `allow_evict_foreign` `Some(true)` -> approved;
    /// `Some(false)` -> Refused (Interactive/UserInitiated) or Defer (Background); `None` -> Interactive/UserInitiated
    /// ask through the [`Asker`], Background defers, Quit is Refused. Approval for (a) = unload the foreign copy first
    /// (`keep_alive:0`, approved), then WillLoad, so the model we use is always our own load with our options and
    /// keep_alive.
    ///
    /// When `/api/ps` cannot be read, the answer is `WillLoad` (the request itself will then fail to connect). A
    /// `WillLoad` registers a pending load of `model`: the caller must report it with [`ModelGate::after_load`].
    pub async fn admit(
        &self,
        model: &str,
        load: &LoadOptions,
        placement: Placement,
        purpose: Purpose,
    ) -> Admission {
        match self.admit_ticket(model, load, placement, purpose).await {
            Ok((admission, ticket)) => {
                if let Some(t) = ticket {
                    // The caller reports the load through `after_load`; the pending entry stays until then.
                    t.detach();
                }
                admission
            }
            Err(e) => {
                tracing::debug!(model, error = %e, "gate: /api/ps unreadable; admitting");
                Admission::WillLoad
            }
        }
    }

    /// The only `keep_alive:0` sender. Ours -> unload (and `sink.unloaded`). Not resident -> NotResident. Foreign ->
    /// Interactive/UserInitiated ask (Refused if declined); Background and Quit -> SkippedForeign, nothing sent.
    pub async fn unload(&self, model: &str, purpose: Purpose) -> UnloadOutcome {
        self.release(model, purpose, UNLOAD_TIMEOUT).await
    }

    /// After every load: re-reads `/api/ps`; a model of ours that vanished without our unload, or a foreign model that
    /// vanished right after our load, is an observed eviction (the server keeps fewer models loaded, e.g.
    /// `OLLAMA_MAX_LOADED_MODELS` < 3): capacity is lowered and the scheduler switches to R6 for the session (§6.2).
    /// `pre` is the pre-dispatch snapshot. Returns the evicted model names.
    pub async fn after_load(
        &self,
        model: &str,
        pre: &[RunningModel],
        outcome: LoadObservation,
    ) -> Vec<String> {
        let pending = lock(&self.inner.pending).remove(model);
        let instance = pending
            .as_ref()
            .map_or_else(|| self.inner.sink.instance(), |p| p.instance);
        let post = match self.refresh().await {
            Ok(post) => post,
            Err(e) => {
                tracing::debug!(model, error = %e, "gate: /api/ps unreadable after a load");
                if let Some(p) = pending {
                    if matches!(outcome, LoadObservation::Done { load_duration_ms } if load_duration_ms <= OURS_LOAD_MS)
                    {
                        self.inner.sink.unloaded(model);
                    }
                    let _ = p.done.send(true);
                }
                return Vec::new();
            }
        };
        let ours = match outcome {
            LoadObservation::Done { load_duration_ms } => load_duration_ms > OURS_LOAD_MS,
            LoadObservation::Interrupted => {
                let num_ctx = pending.as_ref().map(|p| p.num_ctx);
                let was_resident = pre.iter().any(|m| m.name == model);
                post.iter()
                    .find(|m| m.name == model)
                    .is_some_and(|m| !was_resident && Some(m.context_length) == num_ctx)
            }
        };
        if ours {
            self.inner.sink.loaded_by_us(model, instance);
        } else if pending.is_some() {
            // No real load by us: another client loaded it in between, or our request never reached the server.
            self.inner.sink.unloaded(model);
        }
        let placement = pending.as_ref().map_or_else(
            || {
                if post.iter().any(|m| m.name == model && m.size_vram > 0) {
                    Placement::Gpu
                } else {
                    Placement::Cpu
                }
            },
            |p| p.placement,
        );
        if let Some(p) = pending {
            let _ = p.done.send(true);
        }
        self.detect_evictions(model, placement, pre, &post)
    }
}

// ---- crate-private API used by the scheduler -------------------------------------------------------------------------

/// A registered pending load (`Admission::WillLoad`). Report how it ended with [`LoadTicket::finish`]; dropped
/// without that, it is reported as interrupted (the gate re-reads `/api/ps`).
pub(crate) struct LoadTicket {
    gate: ModelGate,
    model: String,
    pre: Vec<RunningModel>,
    open: bool,
}

impl LoadTicket {
    /// Reports how the request ended (`ModelGate::after_load`); returns the evicted models.
    pub(crate) async fn finish(mut self, outcome: LoadObservation) -> Vec<String> {
        self.open = false;
        let pre = std::mem::take(&mut self.pre);
        self.gate.after_load(&self.model, &pre, outcome).await
    }

    /// Leaves the pending entry for a public-API caller, who reports it through `after_load`.
    fn detach(mut self) {
        self.open = false;
    }
}

impl Drop for LoadTicket {
    fn drop(&mut self) {
        if !self.open {
            return;
        }
        let gate = self.gate.clone();
        let model = std::mem::take(&mut self.model);
        let pre = std::mem::take(&mut self.pre);
        match tokio::runtime::Handle::try_current() {
            Ok(rt) => {
                rt.spawn(async move {
                    gate.after_load(&model, &pre, LoadObservation::Interrupted)
                        .await;
                });
            }
            Err(_) => {
                // No runtime to re-read /api/ps: treat the load as not ours (never unloaded at quit; it expires).
                if let Some(p) = lock(&gate.inner.pending).remove(&model) {
                    gate.inner.sink.unloaded(&model);
                    let _ = p.done.send(true);
                }
            }
        }
    }
}

impl ModelGate {
    /// [`ModelGate::admit`] with errors and the pending-load ticket.
    pub(crate) async fn admit_ticket(
        &self,
        model: &str,
        load: &LoadOptions,
        placement: Placement,
        purpose: Purpose,
    ) -> Result<(Admission, Option<LoadTicket>), OllamaError> {
        let mut approved: HashSet<String> = HashSet::new();
        let mut fresh = false;
        for _ in 0..MAX_ADMIT_ROUNDS {
            // Our own load of this model is in flight: wait until it is observed, then look again.
            let waiting = lock(&self.inner.pending)
                .get(model)
                .map(|p| p.done.subscribe());
            if let Some(mut rx) = waiting {
                let _ = rx.wait_for(|done| *done).await;
                continue;
            }
            let snap = self.snapshot(PS_MAX_AGE).await?;
            match self.obstacle(&snap, model, placement, &approved) {
                Obstacle::Ours { context_length } => {
                    if context_length != 0 && context_length != load.num_ctx() {
                        // Our copy carries other options (a profile changed without its unload): replace it.
                        tracing::warn!(
                            model,
                            context_length,
                            "gate: our copy has another num_ctx; unloading it"
                        );
                        self.send_unload(model, UNLOAD_TIMEOUT).await?;
                        continue;
                    }
                    return Ok((Admission::Ready, None));
                }
                Obstacle::Clear => {
                    if !fresh {
                        // A load is about to be sent: decide on a fresh snapshot, so a model another client loaded
                        // within the cache's 2 s is never displaced unseen.
                        fresh = true;
                        self.refresh().await?;
                        continue;
                    }
                    let Some(ticket) = self.register_load(model, load, placement, snap) else {
                        continue;
                    };
                    return Ok((Admission::WillLoad, Some(ticket)));
                }
                Obstacle::Foreign { victim, expiry } => {
                    match self.approve(&victim, model, purpose).await {
                        Approval::Approved => {
                            self.send_unload(&victim, UNLOAD_TIMEOUT).await?;
                            approved.insert(victim);
                        }
                        Approval::Defer => {
                            return Ok((
                                Admission::Defer {
                                    recheck: recheck_after(expiry),
                                    model: victim,
                                },
                                None,
                            ));
                        }
                        Approval::Refused => {
                            return Ok((Admission::Refused { model: victim }, None));
                        }
                    }
                }
            }
        }
        tracing::warn!(model, "gate: admission did not settle");
        let model = model.to_owned();
        Ok(match purpose {
            Purpose::Background => (
                Admission::Defer {
                    model,
                    recheck: FOREIGN_RECHECK,
                },
                None,
            ),
            _ => (Admission::Refused { model }, None),
        })
    }

    /// Unload with an explicit timeout; see [`ModelGate::unload`]. Quit uses only what is already known ("ours" and
    /// the cached snapshot) and sends nothing but our own unloads.
    pub(crate) async fn release(
        &self,
        model: &str,
        purpose: Purpose,
        timeout: Duration,
    ) -> UnloadOutcome {
        let sink = &self.inner.sink;
        if purpose == Purpose::Quit {
            if sink.is_ours(model) {
                return self.unload_outcome(model, timeout).await;
            }
            let listed = lock(&self.inner.ps).models.iter().any(|m| m.name == model);
            return if listed {
                UnloadOutcome::SkippedForeign
            } else {
                UnloadOutcome::NotResident
            };
        }
        let snap = match self.refresh().await {
            Ok(s) => s,
            Err(e) => {
                tracing::warn!(model, error = %e, "gate: /api/ps unreadable; nothing unloaded");
                return UnloadOutcome::Refused;
            }
        };
        if !snap.iter().any(|m| m.name == model) {
            if sink.is_ours(model) {
                sink.unloaded(model);
            }
            return UnloadOutcome::NotResident;
        }
        if sink.is_ours(model) {
            return self.unload_outcome(model, timeout).await;
        }
        match purpose {
            Purpose::Background | Purpose::Quit => UnloadOutcome::SkippedForeign,
            Purpose::Interactive | Purpose::UserInitiated => {
                match self.approve(model, model, purpose).await {
                    Approval::Approved => self.unload_outcome(model, timeout).await,
                    Approval::Defer | Approval::Refused => UnloadOutcome::Refused,
                }
            }
        }
    }

    /// Unloads a model the caller already has approval for (ours, or a foreign one approved through
    /// [`ModelGate::approve`]).
    pub(crate) async fn release_approved(&self, model: &str) -> UnloadOutcome {
        self.unload_outcome(model, UNLOAD_TIMEOUT).await
    }

    /// The approval decision for displacing the foreign `victim` so that `for_model` can be used (asks when needed).
    pub(crate) async fn approve(
        &self,
        victim: &str,
        for_model: &str,
        purpose: Purpose,
    ) -> Approval {
        if purpose == Purpose::Quit {
            return Approval::Refused;
        }
        let background = purpose == Purpose::Background;
        match **self.inner.allow_evict_foreign.load() {
            Some(true) => return Approval::Approved,
            Some(false) => {
                return if background {
                    Approval::Defer
                } else {
                    Approval::Refused
                };
            }
            None if background => return Approval::Defer,
            None => {}
        }
        match self.ask(victim, for_model).await {
            Some((choice, remember)) if choice == CHOICE_ALLOW => {
                if remember {
                    self.set_allow_evict_foreign(Some(true));
                }
                Approval::Approved
            }
            Some((choice, remember)) => {
                if remember && choice == CHOICE_DENY {
                    self.set_allow_evict_foreign(Some(false));
                }
                Approval::Refused
            }
            None => Approval::Refused,
        }
    }

    /// The only `OllamaClient::load` call: a load-only request with the profile's options and keep_alive. Call it only
    /// after an admission of `WillLoad`, then report the ticket.
    pub(crate) async fn warm(
        &self,
        model: &str,
        load: &LoadOptions,
        keep_alive: KeepAlive,
    ) -> Result<RawMetrics, OllamaError> {
        self.inner.client.load(model, load, keep_alive).await
    }

    /// A Ready request's reply showed a real load (the model had expired between the snapshot and the request): the
    /// load was ours.
    pub(crate) fn note_reloaded_by_us(&self, model: &str, load_duration_ms: u64) {
        if load_duration_ms > OURS_LOAD_MS {
            self.inner
                .sink
                .loaded_by_us(model, self.inner.sink.instance());
        }
    }

    /// The `/api/ps` snapshot, refreshed when older than `max_age` or taken on another server instance.
    pub(crate) async fn snapshot(
        &self,
        max_age: Duration,
    ) -> Result<Vec<RunningModel>, OllamaError> {
        {
            let cache = lock(&self.inner.ps);
            if let Some(at) = cache.at
                && at.elapsed() <= max_age
                && cache.instance == self.inner.sink.instance()
            {
                return Ok(cache.models.clone());
            }
        }
        self.refresh().await
    }

    /// The last snapshot (any age), without a request.
    pub(crate) fn cached(&self) -> Vec<RunningModel> {
        lock(&self.inner.ps).models.clone()
    }

    /// A fresh `/api/ps` snapshot. Models that vanished leave "ours".
    pub(crate) async fn refresh(&self) -> Result<Vec<RunningModel>, OllamaError> {
        let _serial = self.inner.refresh_lock.lock().await;
        let fresh = self.inner.client.ps().await?;
        let instance = self.inner.sink.instance();
        let prev = {
            let mut cache = lock(&self.inner.ps);
            let prev = std::mem::replace(&mut cache.models, fresh.clone());
            cache.at = Some(Instant::now());
            cache.instance = instance;
            prev
        };
        let pending: HashSet<String> = lock(&self.inner.pending).keys().cloned().collect();
        for gone in prev
            .iter()
            .filter(|m| !fresh.iter().any(|f| f.name == m.name))
        {
            if !pending.contains(&gone.name) && self.inner.sink.is_ours(&gone.name) {
                self.inner.sink.unloaded(&gone.name);
            }
        }
        let names = |v: &[RunningModel]| v.iter().map(|m| m.name.clone()).collect::<HashSet<_>>();
        if names(&prev) != names(&fresh) {
            self.inner.ps_changed.notify_waiters();
        }
        Ok(fresh)
    }

    /// Forgets the cached snapshot (after one of our loads or unloads).
    pub(crate) fn invalidate(&self) {
        lock(&self.inner.ps).at = None;
    }

    /// Whether `model` is ours (`ModelUseSink::is_ours`).
    pub(crate) fn is_ours(&self, model: &str) -> bool {
        self.inner.sink.is_ours(model)
    }

    /// The current server instance (`ModelUseSink::instance`).
    pub(crate) fn instance(&self) -> u64 {
        self.inner.sink.instance()
    }

    /// Signalled when a refreshed snapshot lists a different set of models.
    pub(crate) fn ps_changed(&self) -> Arc<Notify> {
        Arc::clone(&self.inner.ps_changed)
    }

    /// Whether an eviction was observed on the current server instance (R6 for the session).
    pub(crate) fn eviction_observed(&self) -> bool {
        self.inner.eviction_observed.load(Ordering::SeqCst)
            && self.inner.eviction_instance.load(Ordering::SeqCst) == self.inner.sink.instance()
    }

    /// The assumed server capacity on the current instance.
    pub(crate) fn capacity(&self) -> usize {
        if self.eviction_observed() {
            self.inner.capacity.load(Ordering::SeqCst)
        } else {
            DEFAULT_CAPACITY
        }
    }

    // ---- internals ---------------------------------------------------------------------------------------------------

    fn obstacle(
        &self,
        snap: &[RunningModel],
        model: &str,
        placement: Placement,
        approved: &HashSet<String>,
    ) -> Obstacle {
        let sink = &self.inner.sink;
        let now = jiff::Timestamp::now();
        let foreign = |m: &RunningModel| !approved.contains(&m.name) && !sink.is_ours(&m.name);
        if let Some(m) = snap.iter().find(|m| m.name == model) {
            if sink.is_ours(model) {
                return Obstacle::Ours {
                    context_length: m.context_length,
                };
            }
            if !approved.contains(model) {
                // (a) A foreign copy of the model itself: any request naming it could reload it.
                return Obstacle::Foreign {
                    victim: model.to_owned(),
                    expiry: m.remaining(now),
                };
            }
        }
        // (b) A GPU load next to a foreign model that holds VRAM.
        if placement == Placement::Gpu
            && let Some(m) = snap
                .iter()
                .find(|m| m.name != model && m.size_vram > 0 && foreign(m))
        {
            return Obstacle::Foreign {
                victim: m.name.clone(),
                expiry: m.remaining(now),
            };
        }
        // (c) More models than the server keeps while a foreign one is resident.
        let after = snap
            .iter()
            .filter(|m| m.name != model && !approved.contains(&m.name))
            .count()
            + 1;
        if after > self.capacity()
            && let Some(m) = snap.iter().find(|m| m.name != model && foreign(m))
        {
            return Obstacle::Foreign {
                victim: m.name.clone(),
                expiry: m.remaining(now),
            };
        }
        Obstacle::Clear
    }

    fn register_load(
        &self,
        model: &str,
        load: &LoadOptions,
        placement: Placement,
        pre: Vec<RunningModel>,
    ) -> Option<LoadTicket> {
        let instance = self.inner.sink.instance();
        {
            let mut pending = lock(&self.inner.pending);
            if pending.contains_key(model) {
                return None;
            }
            let (done, _) = watch::channel(false);
            pending.insert(
                model.to_owned(),
                PendingLoad {
                    num_ctx: load.num_ctx(),
                    placement,
                    instance,
                    done,
                },
            );
        }
        // "Ours" while the request is in flight (§6.2); `after_load` confirms or removes it.
        self.inner.sink.loaded_by_us(model, instance);
        self.invalidate();
        Some(LoadTicket {
            gate: self.clone(),
            model: model.to_owned(),
            pre,
            open: true,
        })
    }

    async fn ask(&self, victim: &str, for_model: &str) -> Answer {
        let fut = {
            let mut questions = lock(&self.inner.questions);
            match questions.get(victim) {
                Some(f) => f.clone(),
                None => {
                    let f = self.inner.asker.ask(question(victim, for_model)).shared();
                    questions.insert(victim.to_owned(), f.clone());
                    f
                }
            }
        };
        let answer = fut.clone().await;
        let mut questions = lock(&self.inner.questions);
        if questions.get(victim).is_some_and(|f| f.ptr_eq(&fut)) {
            questions.remove(victim);
        }
        answer
    }

    async fn unload_outcome(&self, model: &str, timeout: Duration) -> UnloadOutcome {
        match self.send_unload(model, timeout).await {
            Ok(()) => UnloadOutcome::Unloaded,
            Err(OllamaError::ModelNotFound(_)) => UnloadOutcome::NotResident,
            Err(e) => {
                tracing::warn!(model, error = %e, "gate: unload failed");
                UnloadOutcome::Refused
            }
        }
    }

    /// Sends `keep_alive:0` (the only call site of `OllamaClient::unload`).
    async fn send_unload(&self, model: &str, timeout: Duration) -> Result<(), OllamaError> {
        {
            let mut own = lock(&self.inner.own_unloads);
            own.retain(|(_, at)| at.elapsed() < OWN_UNLOAD_MEMORY);
            own.push((model.to_owned(), Instant::now()));
        }
        let result = self.inner.client.unload(model, timeout).await;
        self.invalidate();
        match result {
            Ok(()) | Err(OllamaError::ModelNotFound(_)) => {
                if self.inner.sink.is_ours(model) {
                    self.inner.sink.unloaded(model);
                }
                result
            }
            Err(e) => Err(e),
        }
    }

    fn detect_evictions(
        &self,
        model: &str,
        placement: Placement,
        pre: &[RunningModel],
        post: &[RunningModel],
    ) -> Vec<String> {
        let own: Vec<String> = lock(&self.inner.own_unloads)
            .iter()
            .filter(|(_, at)| at.elapsed() < OWN_UNLOAD_MEMORY)
            .map(|(m, _)| m.clone())
            .collect();
        let now = jiff::Timestamp::now();
        let mut evicted = Vec::new();
        for m in pre {
            if m.name == model || post.iter().any(|p| p.name == m.name) || own.contains(&m.name) {
                continue;
            }
            // Its keep_alive ran out by itself.
            if matches!(m.remaining(now), Some(Expiry::In(left)) if left <= NATURAL_EXPIRY_SLACK) {
                continue;
            }
            // A GPU load pushing another GPU model out of VRAM is the expected single-GPU behaviour, not capacity.
            if placement == Placement::Gpu && m.size_vram > 0 {
                continue;
            }
            evicted.push(m.name.clone());
            if self.inner.sink.is_ours(&m.name) {
                self.inner.sink.unloaded(&m.name);
            }
        }
        if !evicted.is_empty() {
            let seen = post.len().max(1);
            let instance = self.inner.sink.instance();
            let current = self.capacity();
            self.inner
                .capacity
                .store(seen.min(current), Ordering::SeqCst);
            self.inner
                .eviction_instance
                .store(instance, Ordering::SeqCst);
            self.inner.eviction_observed.store(true, Ordering::SeqCst);
            tracing::info!(
                model,
                ?evicted,
                capacity = seen.min(current),
                "gate: the server evicted models after our load (OLLAMA_MAX_LOADED_MODELS is probably below 3)"
            );
        }
        evicted
    }
}

/// How long background work waits: 30 s, or until shortly after the foreign model's keep_alive runs out.
fn recheck_after(expiry: Option<Expiry>) -> Duration {
    match expiry {
        Some(Expiry::In(left)) => (left + Duration::from_secs(1)).min(FOREIGN_RECHECK),
        _ => FOREIGN_RECHECK,
    }
}

/// The gate's question. It names the FOREIGN model first (title, then body), which is what `FakeAsker` keys on.
fn question(victim: &str, for_model: &str) -> UserQuestion {
    use cb_types::APP_NAME;
    let body = if victim == for_model {
        format!("Another app has {victim} loaded. Unload it and load {APP_NAME}'s copy?")
    } else {
        format!("Another app has {victim} loaded. Unload it so {APP_NAME} can load {for_model}?")
    };
    UserQuestion {
        id: QuestionId::new(),
        title: format!("{victim} is in use by another app"),
        body,
        choices: vec![
            (CHOICE_ALLOW.to_owned(), "Unload it".to_owned()),
            (CHOICE_DENY.to_owned(), "Keep it".to_owned()),
        ],
        default_choice: CHOICE_DENY.to_owned(),
        offer_remember: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn questions_name_the_foreign_model_first() {
        let q = question("llama3:8b", "qwen3.5:9b");
        let text = format!("{}\n{}", q.title, q.body);
        assert!(text.find("llama3:8b") < text.find("qwen3.5:9b"));
        assert_eq!(q.default_choice, CHOICE_DENY);
        assert!(q.offer_remember);
        let same = question("qwen3.5:4b", "qwen3.5:4b");
        assert!(same.body.contains(&format!("{}'s copy", cb_types::APP_NAME)));
    }

    #[test]
    fn recheck_is_at_most_30_s() {
        assert_eq!(recheck_after(None), FOREIGN_RECHECK);
        assert_eq!(recheck_after(Some(Expiry::Never)), FOREIGN_RECHECK);
        assert_eq!(
            recheck_after(Some(Expiry::In(Duration::from_secs(4)))),
            Duration::from_secs(5)
        );
        assert_eq!(
            recheck_after(Some(Expiry::In(Duration::from_secs(600)))),
            FOREIGN_RECHECK
        );
    }
}
