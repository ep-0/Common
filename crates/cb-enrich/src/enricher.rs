//! `Enricher`: the per-entry stage DAG, its in-flight window and its limits.
//!
//! Prototype implementation (reduced rigor): each entry runs on one of `window` worker tasks: Embed -> Link beside
//! Analyze -> Refine (the original is never touched), then Retrieve -> Rank. A new note is read and reworded in one
//! answer of one model ([`read_note`]); a quotation is not reworded. Verify, Provenance and Annotate are recorded as `Skipped` (TODO(prototype)). The per-entry call cap is not enforced yet
//! (TODO(prototype)).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use cb_llm::{LlmError, Scheduler, Validated};
use cb_scholar::{ScholarHub, SourceError, SourceEvent};
use cb_semantic::{SemanticError, SemanticIndex};
use cb_store::Store;
use cb_types::{
    Analysis, CoreEvent, Domain, EntityKind, EntryDetail, EntryId, EntryKind, EventSink, HeadlinePref, JobId,
    JobOwner, LinkKind,
    ModelProvenance, ModelRole, Priority, PromptRequest, Provenance, RankedResource, RefineStyle, Refinement, RefinementId,
    RefinementKind, RefinementStatus, Resource, RunId, Settings, Stage, StageSet, StageState, StageView,
    StructuredOutput, TextAuthor, Timestamp, WaitReason,
};
use tokio_util::sync::CancellationToken;

use crate::error::EnrichError;
use crate::words;

/// Resources kept per entry after ranking. The screens show the first three and the rest behind "More".
const KEEP_RESOURCES: usize = 8;
/// Of those, how many may have nothing to do with the note but a name.
const KEEP_BY_NAME: usize = 2;
/// Related entries kept by the Link stage.
const RELATED_K: usize = 8;
/// Least cosine for a semantic link.
const RELATED_MIN: f32 = 0.55;

/// The stages that need the models. The others may go on while the PC is busy with something else.
const WITH_AI: StageSet = StageSet::of(Stage::Embed)
    .union(StageSet::of(Stage::Link))
    .union(StageSet::of(Stage::Analyze))
    .union(StageSet::of(Stage::Refine));

/// Everything the enricher needs, built by cb-core.
pub struct EnrichDeps {
    pub store: Store,
    pub sched: Scheduler,
    pub hub: ScholarHub,
    /// `None` when no embed profile is configured: Embed and Link are `Skipped`, the gate runs without a cosine.
    pub semantic: Option<SemanticIndex>,
    /// Live settings (offline mode, policies, call cap, analyze strategy); changes apply without a restart.
    pub settings: tokio::sync::watch::Receiver<Settings>,
    pub events: Arc<dyn EventSink>,
}

/// The enrichment orchestrator. Cheap to clone (all clones drive the same pipeline). Holds a window of
/// [`EnrichLimits::window`] in-flight entries, each with its own `CancellationToken`; the durable backlog is
/// `stage_status`, so new captures overtake bulk re-runs. The non-async methods never block: they enqueue and return.
#[derive(Clone)]
pub struct Enricher {
    pub(crate) inner: Arc<Inner>,
}

/// One unit of queued work.
enum Job {
    Entry {
        entry: EntryId,
        stages: StageSet,
        force: bool,
        style: Option<RefineStyle>,
    },
    Sources {
        job: JobId,
        text: String,
    },
}

/// Shared state: the dependencies and the current limits.
pub(crate) struct Inner {
    deps: EnrichDeps,
    #[expect(
        dead_code,
        reason = "TODO(prototype): the per-entry call cap is not enforced yet"
    )]
    limits: EnrichLimits,
    high: async_channel::Sender<(Job, Priority)>,
    low: async_channel::Sender<(Job, Priority)>,
    active: Mutex<HashMap<EntryId, CancellationToken>>,
    held: Mutex<Held>,
}

/// What keeps notes nobody is waiting for from being worked on, and the ones that wait for it to be over. They wait
/// here and not in a worker, so that a worker is always free for what the person asks for.
#[derive(Default)]
struct Held {
    /// The person's own setting, and the end of the program.
    paused: bool,
    /// What the PC is busy with.
    by_pc: Option<WaitReason>,
    waiting: Vec<(EntryId, StageSet, bool)>,
}

impl Held {
    /// Why work on these stages has to wait, if it does.
    fn back(&self, stages: StageSet) -> Option<WaitReason> {
        if self.paused {
            return Some(WaitReason::Paused);
        }
        self.by_pc.clone().filter(|_| stages.0 & WITH_AI.0 != 0)
    }
}

impl Inner {
    fn held(&self) -> std::sync::MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether work with a model is held back.
    pub(crate) fn is_held(&self) -> bool {
        self.held().back(WITH_AI).is_some()
    }

    /// Changes what holds work back. Notes that wait are taken up again: they go on, or wait for the new reason.
    fn hold(&self, change: impl FnOnce(&mut Held)) {
        let waiting = {
            let mut held = self.held();
            let before = (held.paused, held.by_pc.clone());
            change(&mut held);
            if before == (held.paused, held.by_pc.clone()) {
                return;
            }
            std::mem::take(&mut held.waiting)
        };
        for (entry, stages, force) in waiting {
            self.enqueue(Job::Entry { entry, stages, force, style: None }, Priority::Background);
        }
    }

    /// Lays a note aside while work is held back, and says so on it. `false`: nothing holds it back (any more).
    async fn lay_aside(&self, entry: EntryId, stages: StageSet, force: bool) -> bool {
        while let Some(why) = { self.held().back(stages) } {
            if let Ok(Some(d)) = self.deps.store.entries().detail(entry).await {
                let version = latest_version(&d);
                for s in stages.iter().filter(|s| *s != Stage::Capture) {
                    if force || !self.is_done(entry, version, s).await {
                        self.set_stage(entry, version, s, StageState::Waiting(why.clone())).await;
                    }
                }
            }
            let mut held = self.held();
            if held.back(stages).as_ref() == Some(&why) {
                held.waiting.push((entry, stages, force));
                return true;
            }
        }
        false
    }

    fn active(&self) -> std::sync::MutexGuard<'_, HashMap<EntryId, CancellationToken>> {
        self.active.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn emit(&self, e: CoreEvent) {
        self.deps.events.emit(e);
    }

    fn settings(&self) -> Settings {
        self.deps.settings.borrow().clone()
    }

    fn enqueue(&self, job: Job, priority: Priority) {
        let tx = if priority <= Priority::UserVisible {
            &self.high
        } else {
            &self.low
        };
        if tx.try_send((job, priority)).is_err() {
            tracing::warn!("enrichment queue closed; job dropped");
        }
    }

    /// Whether Offline mode is on, as the settings and the hub see it.
    fn offline(&self) -> bool {
        self.settings().network.offline || self.deps.hub.config().offline
    }

    async fn set_stage(&self, entry: EntryId, version: u32, stage: Stage, state: StageState) {
        let key = idem_key(stage, version);
        if let Err(e) = self
            .deps
            .store
            .stages()
            .set(entry, version, stage, state.clone(), key)
            .await
        {
            tracing::warn!(%e, ?stage, "could not record stage state");
        }
        self.emit(CoreEvent::Stage {
            entry,
            stage,
            state,
        });
    }

    async fn is_done(&self, entry: EntryId, version: u32, stage: Stage) -> bool {
        self.deps
            .store
            .stages()
            .is_done(entry, stage, &idem_key(stage, version))
            .await
            .unwrap_or(false)
    }
}

fn idem_key(stage: Stage, version: u32) -> String {
    format!("{stage:?}:v{version}")
}

impl Enricher {
    /// Builds the enricher. Called by cb-core on its tokio runtime (the pipeline's tasks are spawned there).
    #[must_use]
    pub fn new(deps: EnrichDeps) -> Self {
        Self::with_limits(deps, EnrichLimits::default())
    }

    /// Additive: builds the enricher with explicit limits.
    #[must_use]
    pub fn with_limits(deps: EnrichDeps, limits: EnrichLimits) -> Self {
        let (high, high_rx) = async_channel::unbounded();
        let (low, low_rx) = async_channel::unbounded();
        let held = Held { paused: deps.settings.borrow().enrichment.paused, ..Held::default() };
        let inner = Arc::new(Inner {
            deps,
            limits,
            high,
            low,
            active: Mutex::new(HashMap::new()),
            held: Mutex::new(held),
        });
        match tokio::runtime::Handle::try_current() {
            Ok(rt) => {
                for _ in 0..limits.window.max(1) {
                    rt.spawn(worker(
                        Arc::downgrade(&inner),
                        high_rx.clone(),
                        low_rx.clone(),
                    ));
                }
            }
            Err(_) => tracing::warn!("Enricher::new called outside a tokio runtime; no workers"),
        }
        Self { inner }
    }

    /// Queues the full stage DAG for a new capture (`Priority::UserVisible` for new captures).
    pub fn on_captured(&self, entry: EntryId, priority: Priority) {
        self.inner.enqueue(
            Job::Entry {
                entry,
                stages: StageSet(StageSet::ALL.0 & !StageSet::of(Stage::Capture).0),
                force: false,
                style: None,
            },
            priority,
        );
    }

    /// Re-runs `stages` for the entry's latest original version. `force` re-runs stages whose idempotency key is already
    /// `done` (and resets the call-cap count for those stages). Re-runs append new refinements and supersede only
    /// suggested resources, never saved or dismissed ones.
    pub fn rerun(&self, entry: EntryId, stages: StageSet, force: bool) {
        self.inner.enqueue(
            Job::Entry {
                entry,
                stages,
                force,
                style: None,
            },
            Priority::UserVisible,
        );
    }

    /// Cancels every queued and running stage of the entry (its scheduler jobs and scholarly fan-out included).
    pub fn cancel(&self, entry: EntryId) {
        if let Some(tok) = self.inner.active().remove(&entry) {
            tok.cancel();
        }
        self.inner.deps.sched.cancel_owner(JobOwner::Entry(entry));
    }

    /// At startup: re-queues every stage left `queued`, `running` or `waiting` (`Stages::resumable`). Returns how many
    /// entries were re-queued.
    pub async fn resume_pending(&self) -> Result<u32, EnrichError> {
        let rows = self.inner.deps.store.stages().resumable().await?;
        let mut by_entry: BTreeMap<EntryId, StageSet> = BTreeMap::new();
        for (entry, stage) in rows {
            let set = by_entry.entry(entry).or_insert(StageSet(0));
            *set = set.union(StageSet::of(stage));
        }
        let n = u32::try_from(by_entry.len()).unwrap_or(u32::MAX);
        for (entry, stages) in by_entry {
            self.inner.enqueue(
                Job::Entry {
                    entry,
                    stages,
                    force: true,
                    style: None,
                },
                Priority::Background,
            );
        }
        Ok(n)
    }

    /// Looks for reading for every note that could not get any because it was offline. Returns how many.
    pub async fn resume_offline(&self) -> Result<u32, EnrichError> {
        let stages = self.inner.deps.store.stages();
        let mut n = 0;
        for (entry, stage) in stages.resumable().await? {
            let waits = |v: &StageView| v.stage == Stage::Rank && v.state == StageState::Waiting(WaitReason::Offline);
            if stage == Stage::Rank && stages.get(entry).await?.iter().any(waits) {
                self.rerun(entry, StageSet::of(Stage::Retrieve).union(StageSet::of(Stage::Rank)), true);
                n += 1;
            }
        }
        Ok(n)
    }

    /// Finds the related notes of notes that have none yet, or of `all`: by meaning where the note has been read for
    /// that, by shared words otherwise. Returns how many notes were gone through.
    pub async fn relate(&self, all: bool) -> Result<u32, EnrichError> {
        let inner = &self.inner;
        let store = &inner.deps.store;
        let mut n = 0;
        for entry in store.stages().to_link(all).await? {
            let Some(d) = store.entries().detail(entry).await? else { continue };
            let Some(o) = d.originals.iter().max_by_key(|o| o.version) else { continue };
            let semantic = inner.deps.semantic.as_ref().filter(|s| s.enabled() && s.knows(entry));
            let st = match semantic {
                Some(sem) => link(inner, sem, entry).await,
                None => link_by_words(inner, entry, &o.text, d.analysis.as_ref()).await,
            };
            inner.set_stage(entry, o.version, Stage::Link, st).await;
            n += 1;
        }
        Ok(n)
    }

    /// Transient, user-initiated source search for arbitrary text (may use the OpenAlex reserve). Results arrive as
    /// `CoreEvent::TransientSources { job, .. }` for the returned job id; nothing is stored as an entry.
    #[must_use]
    pub fn find_sources_for_text(&self, text: String) -> JobId {
        let job = JobId::new();
        self.inner
            .enqueue(Job::Sources { job, text }, Priority::Interactive);
        job
    }

    /// On-demand refinement in `style`, or Try again (always forced, new seed). Skipped for model-authored originals;
    /// quotations and excerpts are glossed, never rephrased.
    pub fn refine(&self, entry: EntryId, style: RefineStyle) {
        self.inner.enqueue(
            Job::Entry {
                entry,
                stages: StageSet::of(Stage::Refine),
                force: true,
                style: Some(style),
            },
            Priority::Interactive,
        );
    }

    /// Pauses (`true`) or resumes (`false`) background enrichment. Paused stages wait in `stage_status`.
    pub fn pause(&self, paused: bool) {
        self.inner.hold(|h| h.paused = paused);
    }

    /// Lets notes wait while the PC is busy with something else, whatever [`Enricher::pause`] says; `None` goes on. A
    /// note that is being worked on finishes its stage first. What the person asks for (a rewording, sources for a
    /// text, reading for a note) is never held back by this.
    pub fn hold(&self, why: Option<WaitReason>) {
        self.inner.hold(|h| h.by_pc = why);
    }
}

async fn worker(
    weak: Weak<Inner>,
    high: async_channel::Receiver<(Job, Priority)>,
    low: async_channel::Receiver<(Job, Priority)>,
) {
    loop {
        let job = tokio::select! {
            biased;
            j = high.recv() => j,
            j = low.recv() => j,
        };
        let Ok((job, priority)) = job else { break };
        let Some(inner) = weak.upgrade() else { break };
        let res = cb_guard(run_job(&inner, job, priority)).await;
        if let Err(msg) = res {
            tracing::error!(msg, "enrichment task panicked");
        }
    }
}

/// Catches a panic in one job so the worker keeps running.
async fn cb_guard<F: Future<Output = ()>>(f: F) -> Result<(), String> {
    use futures::FutureExt;
    std::panic::AssertUnwindSafe(f)
        .catch_unwind()
        .await
        .map_err(|p| {
            p.downcast_ref::<&str>()
                .map(|s| (*s).to_owned())
                .or_else(|| p.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "panic".to_owned())
        })
}

async fn run_job(inner: &Arc<Inner>, job: Job, priority: Priority) {
    match job {
        Job::Sources { job, text } => {
            let cancel = CancellationToken::new();
            let found = transient_sources(inner, job, &text, cancel).await;
            inner.emit(CoreEvent::TransientSources {
                job,
                reached: found.is_some(),
                resources: found.unwrap_or_default(),
                is_final: true,
            });
        }
        Job::Entry {
            entry,
            stages,
            force,
            style,
        } => {
            // User-requested refinements are not held back.
            if style.is_none() && inner.lay_aside(entry, stages, force).await {
                return;
            }
            let cancel = CancellationToken::new();
            inner.active().insert(entry, cancel.clone());
            let r = tokio::select! {
                r = run_entry(inner, entry, stages, force, style, priority, &cancel) => r,
                () = cancel.cancelled() => Err(EnrichError::Cancelled),
            };
            inner.active().remove(&entry);
            match r {
                Ok(rest) if rest.is_empty() => {}
                // Held back on the way: the rest is laid aside, or done now if that is over already.
                Ok(stages) => {
                    inner.enqueue(Job::Entry { entry, stages, force, style: None }, Priority::Background);
                }
                Err(EnrichError::Cancelled) => mark_cancelled(inner, entry, stages).await,
                Err(e) => tracing::warn!(%e, entry = %entry.0, "enrichment failed"),
            }
        }
    }
}

/// After a cancel, every requested stage that is not finished becomes `Skipped("cancelled")`.
async fn mark_cancelled(inner: &Arc<Inner>, entry: EntryId, stages: StageSet) {
    inner.deps.sched.cancel_owner(JobOwner::Entry(entry));
    let Ok(Some(d)) = inner.deps.store.entries().detail(entry).await else {
        return;
    };
    let version = latest_version(&d);
    for sv in d.stages {
        if stages.contains(sv.stage)
            && matches!(
                sv.state,
                StageState::Pending | StageState::Waiting(_) | StageState::Running { .. }
            )
        {
            inner
                .set_stage(entry, version, sv.stage, StageState::Skipped("cancelled".into()))
                .await;
        }
    }
}

fn latest_version(d: &EntryDetail) -> u32 {
    d.originals.iter().map(|o| o.version).max().unwrap_or(1)
}

fn running() -> StageState {
    StageState::Running {
        progress: None,
        eta_s: None,
    }
}

fn failed(e: impl std::fmt::Display) -> StageState {
    StageState::Failed {
        error: e.to_string(),
        retryable: true,
    }
}

/// Runs the stages, up to one that has to wait (see [`Enricher::hold`]). Returns the ones left to do.
async fn run_entry(
    inner: &Arc<Inner>,
    entry: EntryId,
    stages: StageSet,
    force: bool,
    style: Option<RefineStyle>,
    priority: Priority,
    cancel: &CancellationToken,
) -> Result<StageSet, EnrichError> {
    let started = std::time::Instant::now();
    // A question to the person about another program's model is for what they asked for in words, not for a note.
    let priority = priority.max(Priority::UserVisible);
    let store = &inner.deps.store;
    let detail = store
        .entries()
        .detail(entry)
        .await?
        .ok_or(EnrichError::NotFound(entry))?;
    let Some(original) = detail.originals.iter().max_by_key(|o| o.version).cloned() else {
        return Err(EnrichError::NotFound(entry));
    };
    let version = original.version;
    let text = original.text.clone();
    let settings = inner.settings();
    let wants = |s: Stage| stages.contains(s);
    let known = detail
        .analysis
        .clone()
        .filter(|a| a.original_version == version);

    // Queue every requested stage first, so the UI shows the plan at once.
    for s in Stage::ALL {
        if s != Stage::Capture && wants(s) && (force || !inner.is_done(entry, version, s).await) {
            inner.set_stage(entry, version, s, StageState::Pending).await;
        }
    }
    let should_run = |s: Stage| async move {
        wants(s) && (force || !inner.is_done(entry, version, s).await)
    };
    // What is left from `s` on, if it has to wait.
    let held_from = |s: Stage| {
        let rest: StageSet = stages.iter().filter(|x| *x >= s).collect();
        (style.is_none() && inner.held().back(rest).is_some()).then_some(rest)
    };

    // --- Embed + Link, beside Analyze + Refine ------------------------------------------------------------------
    if let Some(rest) = held_from(Stage::Embed) {
        return Ok(rest);
    }
    let link_it = should_run(Stage::Link).await;
    let linking = async {
        let semantic = inner.deps.semantic.as_ref().filter(|s| s.enabled());
        if should_run(Stage::Embed).await {
            let st = match semantic {
                None => StageState::Skipped("no embedding model".into()),
                Some(sem) => {
                    inner.set_stage(entry, version, Stage::Embed, running()).await;
                    match sem.embed_original(entry, version, &text).await {
                        Ok(_) => StageState::Done,
                        Err(SemanticError::Llm(LlmError::Unavailable(_)) | SemanticError::Disabled) => {
                            StageState::Skipped("no embedding model".into())
                        }
                        Err(e) => failed(e),
                    }
                }
            };
            inner.set_stage(entry, version, Stage::Embed, st).await;
        }
        if link_it {
            inner.set_stage(entry, version, Stage::Link, running()).await;
        }
        match semantic.filter(|sem| link_it && sem.knows(entry)) {
            Some(sem) => {
                let st = link(inner, sem, entry).await;
                inner.set_stage(entry, version, Stage::Link, st).await;
                true
            }
            None => false,
        }
    };
    let reading = async {
        let mut analysis = known;
        let mut kind = detail.summary.kind;
        // Someone else's words stay as they are, whatever the model takes them for.
        // A passage with the address of its page is one even with a thought of their own below it.
        let quoted = cb_text::quotation::read(&text).is_some_and(|q| q.whole || q.address.is_some());
        let refines = should_run(Stage::Refine).await;
        let by_person = !matches!(original.author, TextAuthor::Model { .. });
        let style_now = style.unwrap_or(settings.enrichment.default_style);
        // They edited the note or chose their own words, so it is not reworded again unless they ask for it.
        let as_written = detail.headline == HeadlinePref::Original && style.is_none();
        let mut first = None;
        if should_run(Stage::Analyze).await {
            inner.set_stage(entry, version, Stage::Analyze, running()).await;
            // One request for everything, unless the words are to stay as they are.
            let read = if refines && by_person && !quoted && !as_written && !kind.is_verbatim() {
                inner.set_stage(entry, version, Stage::Refine, running()).await;
                read_note(inner, entry, version, &text, style_now, &detail, priority).await
            } else {
                analyze(inner, entry, version, &text, &detail, priority).await.map(|(a, k)| (a, k, None))
            };
            match read {
                Ok((a, k, rewording)) => {
                    let st = if a.degraded {
                        StageState::Degraded("fallback analysis".into())
                    } else {
                        StageState::Done
                    };
                    analysis = Some(a);
                    kind = k;
                    first = rewording;
                    inner.set_stage(entry, version, Stage::Analyze, st).await;
                }
                Err(e) => inner.set_stage(entry, version, Stage::Analyze, failed(e)).await,
            }
        }
        if refines {
            if first.is_none()
                && let Some(rest) = held_from(Stage::Refine)
            {
                return (analysis, Some(rest));
            }
            let st = if !by_person {
                StageState::Skipped("model-authored original".into())
            } else if (quoted || kind.is_verbatim()) && style.is_none() {
                StageState::Skipped("a quotation stays as written".into())
            } else if as_written {
                StageState::Skipped("shown as the person wrote it".into())
            } else {
                inner.set_stage(entry, version, Stage::Refine, running()).await;
                let ask = Rewording { entry, version, kind, style: style_now, priority };
                match refine(inner, ask, &text, first, analysis.as_ref(), &detail, &settings).await {
                    Ok(st) => st,
                    Err(e) => failed(e),
                }
            };
            inner.set_stage(entry, version, Stage::Refine, st).await;
        }
        (analysis, None)
    };
    let (by_meaning, (analysis, rest)) = tokio::join!(linking, reading);
    if link_it && !by_meaning {
        // After the analysis, which adds the tags and the names.
        let st = link_by_words(inner, entry, &text, analysis.as_ref()).await;
        inner.set_stage(entry, version, Stage::Link, st).await;
    }
    if let Some(rest) = rest {
        return Ok(rest);
    }
    // For telling where the time goes (docs/TODO.md: notes ready in under 10 seconds).
    tracing::info!(entry = %entry.0, ms = started.elapsed().as_millis(), "note read and reworded");
    if should_run(Stage::Verify).await {
        // TODO(prototype): the LLM verifier for borderline rewrites.
        inner
            .set_stage(entry, version, Stage::Verify, StageState::Skipped("not in prototype".into()))
            .await;
    }
    if should_run(Stage::Provenance).await {
        // TODO(prototype): quote provenance (cb_scholar::ScholarHub::quote_provenance).
        inner
            .set_stage(entry, version, Stage::Provenance, StageState::Skipped("not in prototype".into()))
            .await;
    }

    // --- Retrieve -> Rank ---------------------------------------------------------------------------------------
    let run_retrieve = should_run(Stage::Retrieve).await;
    let run_rank = should_run(Stage::Rank).await;
    if run_retrieve || run_rank {
        let private = detail.summary.private;
        // Offline mode may have been turned off before the note was marked as waiting for that, which is when
        // `resume_offline` looks for such notes.
        let again = !wants(Stage::Analyze);
        while find_reading(inner, entry, version, &text, analysis.as_ref(), private, again, cancel).await?
            && !inner.offline()
        {}
        tracing::info!(entry = %entry.0, ms = started.elapsed().as_millis(), "reading found for the note");
    }
    if should_run(Stage::Annotate).await {
        // TODO(prototype): LLM relevance judgments and "why" notes.
        inner
            .set_stage(entry, version, Stage::Annotate, StageState::Skipped("not in prototype".into()))
            .await;
    }
    Ok(StageSet(0))
}

/// Looks for further reading about a note (the Retrieve and Rank stages). `true` when the note waits because Offline
/// mode was on. `again`: the note is the one its earlier readings were found for.
#[expect(clippy::too_many_arguments, reason = "prototype: one flat function per stage")]
async fn find_reading(
    inner: &Arc<Inner>,
    entry: EntryId,
    version: u32,
    text: &str,
    analysis: Option<&Analysis>,
    private: bool,
    again: bool,
    cancel: &CancellationToken,
) -> Result<bool, EnrichError> {
    let store = &inner.deps.store;
    let skip = |why: &str| StageState::Skipped(why.into());
    if private || (analysis.is_none() && !inner.offline()) {
        let why = if private { "private entry" } else { "needs analysis" };
        inner.set_stage(entry, version, Stage::Retrieve, skip(why)).await;
        inner.set_stage(entry, version, Stage::Rank, skip(why)).await;
        return Ok(false);
    }
    // Asked now and not when the note was taken up: refining it takes a while.
    let (Some(a), false) = (analysis, inner.offline()) else {
        // Taken up again when Offline mode is turned off (`resume_offline`).
        inner.set_stage(entry, version, Stage::Retrieve, skip("offline")).await;
        inner.set_stage(entry, version, Stage::Rank, StageState::Waiting(WaitReason::Offline)).await;
        return Ok(true);
    };
    inner.set_stage(entry, version, Stage::Retrieve, running()).await;
    let cfg = inner.deps.hub.config();
    let plan = cb_scholar::plan_retrieval(a, text, false, false, &cfg);
    let topics = topics_of(a);
    let found = collect_hits(&inner.deps.hub, plan, cancel.child_token(), &topics, |partial| {
        inner.emit(CoreEvent::Resources {
            entry,
            resources: partial,
            is_final: false,
        });
    })
    .await;
    if found.unreachable {
        // No internet, usually. That says nothing about the note, so its earlier readings stay, and the
        // waiting stage is taken up again at the next start (`resume_pending`).
        inner
            .set_stage(entry, version, Stage::Retrieve, failed("no source could be reached"))
            .await;
        inner
            .set_stage(entry, version, Stage::Rank, StageState::Waiting(WaitReason::Offline))
            .await;
        return Ok(found.offline_mode);
    }
    inner
        .set_stage(entry, version, Stage::Retrieve, StageState::Done)
        .await;
    inner.set_stage(entry, version, Stage::Rank, running()).await;
    let ranked = rank(text, &topics, found.hits);
    if again && ranked.is_empty() {
        // Finding nothing this time is no reason to take away what was found before.
        inner.set_stage(entry, version, Stage::Rank, StageState::Done).await;
        return Ok(false);
    }
    let st = match store
        .resources()
        .upsert_ranked(entry, RunId::new(), ranked)
        .await
    {
        Ok(_) => {
            let all = store.resources().for_entry(entry).await.unwrap_or_default();
            inner.emit(CoreEvent::Resources {
                entry,
                resources: all,
                is_final: true,
            });
            if let Ok(Some(s)) = store.entries().summary(entry).await {
                inner.emit(CoreEvent::EntryUpdated(s));
            }
            StageState::Done
        }
        Err(e) => failed(e),
    };
    inner.set_stage(entry, version, Stage::Rank, st).await;
    Ok(false)
}

async fn link(inner: &Arc<Inner>, sem: &SemanticIndex, entry: EntryId) -> StageState {
    let related = match sem.related(entry, RELATED_K, RELATED_MIN).await {
        Ok(r) => r,
        Err(e) => return failed(e),
    };
    let links = related
        .into_iter()
        .map(|(id, score)| (id, LinkKind::Semantic, score))
        .collect();
    let store = &inner.deps.store;
    if let Err(e) = store.entries().put_links(entry, links).await {
        return failed(e);
    }
    if let Ok(related) = store.entries().links(entry).await {
        inner.emit(CoreEvent::Related { entry, related });
    }
    if let Ok(dups) = sem.near_duplicates(entry).await {
        for (other, score) in dups {
            inner.emit(CoreEvent::NearDuplicate {
                entry,
                dup: cb_types::NearDuplicate {
                    other,
                    score,
                    exact_text: false,
                },
            });
        }
    }
    StageState::Done
}

/// Links a note to the ones it shares telling words with.
async fn link_by_words(inner: &Arc<Inner>, entry: EntryId, text: &str, analysis: Option<&Analysis>) -> StageState {
    let store = &inner.deps.store;
    let terms = words::terms(text, analysis);
    let (notes, having) = match store.search().having(terms.iter().map(|t| t.what.clone()).collect()).await {
        Ok(h) => h,
        Err(e) => return failed(e),
    };
    let mut links = Vec::new();
    for (id, sum) in words::sharing(entry, &terms, &having, notes) {
        if links.len() == words::KEEP {
            break;
        }
        // A long note has some of everything in it.
        if let Ok(Some(other)) = store.entries().summary(id).await
            && words::holds_for(&other.display_text, sum)
        {
            links.push((id, LinkKind::Lexical, words::strength(sum)));
        }
    }
    if let Err(e) = store.entries().put_links(entry, links).await {
        return failed(e);
    }
    if let Ok(related) = store.entries().links(entry).await {
        inner.emit(CoreEvent::Related { entry, related });
    }
    StageState::Done
}

/// The models that work on notes. The small one does all of it: it answers about twice as fast as the next larger one
/// (docs/research/model_benchmark.md), fits on the graphics card whole, and is the one the capture box warms up. The
/// scheduler takes the other only while a conversation has it loaded.
const NOTE_MODELS: [ModelRole; 2] = [ModelRole::Fast, ModelRole::Primary];

/// Asks one of the [`NOTE_MODELS`]; the large one if the small one is not installed.
pub(crate) async fn ask<T: StructuredOutput>(
    inner: &Inner,
    req: PromptRequest,
    priority: Priority,
    owner: JobOwner,
) -> Result<Validated<T>, LlmError> {
    let sched = &inner.deps.sched;
    match sched.structured::<T>(req.clone(), priority, NOTE_MODELS.to_vec(), owner).await {
        Err(LlmError::Unavailable(_)) => {
            sched.structured::<T>(req, priority, vec![ModelRole::Primary], owner).await
        }
        answer => answer,
    }
}

/// A rewording as the model gave it, not checked yet.
struct Reworded {
    text: String,
    by: ModelProvenance,
}

fn provenance(model: String, prompt_id: &str, prompt_version: u32) -> ModelProvenance {
    ModelProvenance { model, digest: None, prompt_id: prompt_id.into(), prompt_version }
}

/// Reads a new note: what it is about, what to read further, and its rewording, all in one answer. Also the kind the
/// note now has, which what the person said about it decides first.
async fn read_note(
    inner: &Arc<Inner>,
    entry: EntryId,
    version: u32,
    text: &str,
    style: RefineStyle,
    detail: &EntryDetail,
    priority: Priority,
) -> Result<(Analysis, EntryKind, Option<Reworded>), EnrichError> {
    let store = &inner.deps.store;
    let vocab = store.entries().tag_vocabulary(40).await.unwrap_or_default();
    let blocked = store.entries().blocked_tags(entry).await.unwrap_or_default();
    let must_keep = cb_faithful::protected_terms(text, &[], cb_prompts::note::language(text));
    let input = cb_prompts::note::Input { note: text, tag_vocab: &vocab, must_keep: &must_keep, style };
    let req = cb_prompts::note::build(&input, blocked);
    let (prompt_id, prompt_version) = (req.prompt_id, req.version);
    let v = ask::<cb_prompts::note::Out>(inner, req, priority, JobOwner::Entry(entry)).await?;
    let by = provenance(v.model, prompt_id, prompt_version);
    let (mut a, rewrite) = v.value.into_parts(version, by.clone(), detail.user_source.as_deref());
    a.degraded |= v.degraded;
    let kind = keep_analysis(inner, entry, &a).await?;
    Ok((a, kind, rewrite.map(|text| Reworded { text, by })))
}

async fn analyze(
    inner: &Arc<Inner>,
    entry: EntryId,
    version: u32,
    text: &str,
    detail: &EntryDetail,
    priority: Priority,
) -> Result<(Analysis, EntryKind), EnrichError> {
    let store = &inner.deps.store;
    let vocab = store.entries().tag_vocabulary(40).await.unwrap_or_default();
    let blocked = store.entries().blocked_tags(entry).await.unwrap_or_default();
    let kind = detail.summary.kind;
    let input = cb_prompts::analyze::Input {
        note: text,
        // The words of a quotation are known to be one: the model is told rather than asked.
        kind_hint: kind.is_verbatim().then_some((kind, Provenance::User)),
        tag_vocab: &vocab,
        user_source: detail.user_source.as_deref(),
    };
    let req = cb_prompts::analyze::build(&input, blocked);
    let (prompt_id, prompt_version) = (req.prompt_id, req.version);
    let v = ask::<cb_prompts::analyze::Out>(inner, req, priority, JobOwner::Entry(entry)).await?;
    let by = provenance(v.model, prompt_id, prompt_version);
    let mut a = v.value.into_analysis(version, by, detail.user_source.as_deref());
    a.degraded |= v.degraded;
    let kind = keep_analysis(inner, entry, &a).await?;
    Ok((a, kind))
}

/// Stores what the model made of a note. The kind the note has then.
async fn keep_analysis(inner: &Arc<Inner>, entry: EntryId, a: &Analysis) -> Result<EntryKind, EnrichError> {
    let entries = inner.deps.store.entries();
    entries.put_analysis(entry, a.clone()).await?;
    let summary = entries.apply_model_metadata(entry, a).await?;
    let kind = summary.kind;
    inner.emit(CoreEvent::EntryUpdated(summary));
    Ok(kind)
}

/// What is to be reworded, and how.
struct Rewording {
    entry: EntryId,
    version: u32,
    kind: EntryKind,
    style: RefineStyle,
    priority: Priority,
}

/// Checks and stores the rewording that came with the reading of the note (`first`), or asks for one. One that does
/// not keep the note's meaning is asked for once more. A quotation is explained instead, beside its own words.
async fn refine(
    inner: &Arc<Inner>,
    ask_for: Rewording,
    text: &str,
    mut first: Option<Reworded>,
    analysis: Option<&Analysis>,
    detail: &EntryDetail,
    settings: &Settings,
) -> Result<StageState, EnrichError> {
    let Rewording { entry, version, kind, style, priority } = ask_for;
    let owner = JobOwner::Entry(entry);
    let lang = analysis.map_or("en", |a| a.language.as_str()).to_owned();
    let (refinement_kind, answer, faith, status) = if kind.is_verbatim() {
        let author = detail.summary.author.clone().or_else(|| {
            analysis
                .and_then(|a| a.quote.as_ref())
                .and_then(|q| q.author.clone())
        });
        let req = cb_prompts::gloss::build(text, author.as_deref());
        let (pid, pv) = (req.prompt_id, req.version);
        let v = ask::<cb_prompts::gloss::Out>(inner, req, priority, owner).await?;
        let answer = Reworded { text: v.value.gloss, by: provenance(v.model, pid, pv) };
        (RefinementKind::Gloss, answer, None, RefinementStatus::Ok)
    } else {
        let entities = analysis.map(|a| a.entities.clone()).unwrap_or_default();
        let must_keep = cb_faithful::protected_terms(text, &entities, &lang);
        let mut style_now = style;
        let mut retry_issues: Option<Vec<String>> = None;
        let mut attempt = 0;
        loop {
            attempt += 1;
            let answer = match first.take() {
                Some(a) => a,
                None => {
                    let req = cb_prompts::rephrase::build(&cb_prompts::rephrase::Input {
                        note: text,
                        kind,
                        must_keep: must_keep.clone(),
                        style: style_now,
                        retry_issues: retry_issues.clone(),
                    });
                    let (pid, pv) = (req.prompt_id, req.version);
                    let v = ask::<cb_prompts::rephrase::Out>(inner, req, priority, owner).await?;
                    Reworded { text: v.value.rewrite, by: provenance(v.model, pid, pv) }
                }
            };
            let opts = cb_faithful::FaithOptions::for_style(style_now);
            let report = cb_faithful::check(text, &answer.text, &must_keep, style_now, &lang, &opts, None);
            let status = cb_faithful::status_of(&report);
            if status == RefinementStatus::Rejected && attempt < 2 {
                retry_issues = Some(report.violations.iter().map(|v| format!("{v:?}")).collect());
                style_now = RefineStyle::Minimal;
                continue;
            }
            break (RefinementKind::Rephrase(style_now), answer, Some(report), status);
        }
    };
    let r = Refinement {
        id: RefinementId::new(),
        entry,
        original_version: version,
        kind: refinement_kind,
        text: answer.text,
        provenance: Some(answer.by),
        faith,
        status,
        created_at: Timestamp::now(),
    };
    let store = &inner.deps.store;
    store.entries().insert_refinement(r.clone()).await?;
    // Someone else's words are never replaced by an explanation of them.
    if status == RefinementStatus::Ok && settings.enrichment.headline_refined_when_ok && !kind.is_verbatim() {
        store
            .entries()
            .set_display_refinement(entry, Some(r.id))
            .await?;
    }
    inner.emit(CoreEvent::RefinementReady {
        entry,
        refinement: r,
    });
    if let Ok(Some(s)) = store.entries().summary(entry).await {
        inner.emit(CoreEvent::EntryUpdated(s));
    }
    Ok(match status {
        RefinementStatus::Ok => StageState::Done,
        RefinementStatus::Flagged => StageState::Degraded("rewrite flagged".into()),
        RefinementStatus::Rejected => StageState::Degraded("rewrite rejected".into()),
    })
}

/// What one fan-out brought.
struct Found {
    /// Answers kept from earlier searches included.
    hits: Vec<Resource>,
    /// No source answered although there was something to ask: no internet, usually.
    unreachable: bool,
    /// At least one source was not asked because Offline mode is on.
    offline_mode: bool,
}

/// Drives one fan-out to completion; `partial` receives the hits ranked so far after each answer.
async fn collect_hits(
    hub: &ScholarHub,
    plan: cb_scholar::RetrievalPlan,
    cancel: CancellationToken,
    topics: &cb_rank::Topics,
    partial: impl Fn(Vec<RankedResource>),
) -> Found {
    let rx = hub.fan_out(plan, cancel);
    let mut hits: Vec<Resource> = Vec::new();
    let (mut answered, mut kept, mut passed_over, mut failed) = (false, false, false, false);
    let mut offline_mode = false;
    while let Ok(ev) = rx.recv().await {
        match ev {
            SourceEvent::Results { hits: h, from_cache, .. } => {
                // An answer kept from last week does not tell that there is internet now.
                answered |= !from_cache;
                kept |= from_cache;
                let h: Vec<Resource> = h
                    .into_iter()
                    .filter(|r| cb_scholar::guard::is_result_safe(&r.title, r.snippet.as_deref()))
                    .collect();
                if !h.is_empty() {
                    hits.extend(h);
                    partial(rank("", topics, hits.clone()));
                }
            }
            SourceEvent::Failed { source, error } => {
                tracing::debug!(?source, %error, "source failed");
                failed = true;
            }
            SourceEvent::Skipped { reason, .. } => {
                offline_mode |= reason == SourceError::Offline.to_string();
                // Also how a source that failed a moment ago is passed over. One that is turned off was not missed.
                passed_over |= reason != SourceError::Disabled.to_string();
            }
            SourceEvent::Finished => break,
        }
    }
    let unreachable = !answered && (failed || offline_mode || (passed_over && !kept));
    if unreachable {
        hub.forget_failures();
    }
    Found { hits, unreachable, offline_mode }
}

/// What a note is about, for telling its reading from stray search hits: the queries, the works and concepts named in
/// it, and the people.
fn topics_of(a: &Analysis) -> cb_rank::Topics {
    let of = |kind: EntityKind| a.entities.iter().filter(move |e| e.kind == kind).map(|e| e.name.as_str());
    // An everyday thing in a note ("tomatoes") is not what it is about; a concept in a philosophical one is.
    let thoughtful = a.domains.iter().any(|d| matches!(d, Domain::Philosophy | Domain::Religion | Domain::Psychology));
    let concepts = of(EntityKind::Concept).filter(|name| {
        let name = name.to_lowercase();
        thoughtful
            || a.keyword_queries.is_empty()
            || name.contains(char::is_whitespace)
            || a.keyword_queries.iter().any(|q| q.to_lowercase().contains(&name))
    });
    // In a note on everyday life a single first name is a friend or a neighbour and nobody's book is meant.
    let homely = a.domains.iter().all(|d| matches!(d, Domain::Personal | Domain::Other));
    let people = of(EntityKind::Person).filter(|name| !homely || name.contains(char::is_whitespace));
    cb_rank::Topics::of_note(
        &a.language,
        a.keyword_queries.iter().map(String::as_str),
        of(EntityKind::Work).chain(concepts),
        people,
    )
    .with_works(of(EntityKind::Work))
}

/// The hits that are about `topics`, best first. It may well be none of them. What is only by or about someone the
/// note names comes after what shares its subject, and there are at most [`KEEP_BY_NAME`] of those.
fn rank(note: &str, topics: &cb_rank::Topics, hits: Vec<Resource>) -> Vec<RankedResource> {
    let mut candidates = cb_rank::published(hits);
    let mut by_name = HashSet::new();
    candidates.retain(|c| match topics.fit(c) {
        Some(cb_rank::Fit::Person) => by_name.insert(c.resource.id),
        Some(cb_rank::Fit::Subject) => true,
        None => false,
    });
    let only_by_name = by_name.len() == candidates.len();
    let mut ranked = cb_rank::score(
        cb_rank::RankInput {
            candidates,
            note_text: note,
            note_vec: None,
            rewrite_vec: None,
            cand_vecs: None,
            judgments: None,
        },
        &cb_rank::RankWeights::default(),
    );
    if !only_by_name {
        let (named, mut subject): (Vec<_>, Vec<_>) =
            ranked.into_iter().partition(|r| by_name.contains(&r.resource.id));
        subject.extend(named.into_iter().take(KEEP_BY_NAME));
        ranked = subject;
    }
    ranked.truncate(KEEP_RESOURCES);
    ranked
}

/// Further reading for a passage: the analyze prompt names the topics to read about (an empty list means nothing to
/// read about, so nothing is searched); without a model the passage's content words stand in. `None` when no source
/// could be reached.
async fn transient_sources(
    inner: &Arc<Inner>,
    job: JobId,
    text: &str,
    cancel: CancellationToken,
) -> Option<Vec<RankedResource>> {
    let cfg = inner.deps.hub.config();
    if cfg.offline {
        return None;
    }
    if text.trim().is_empty() {
        return Some(Vec::new());
    }
    let a = match reading_analysis(inner, job, text).await {
        Some(a) => a,
        None => pseudo_analysis(text),
    };
    let plan = cb_scholar::plan_retrieval(&a, text, false, true, &cfg);
    let topics = topics_of(&a);
    let found = collect_hits(&inner.deps.hub, plan, cancel, &topics, |_| {}).await;
    // Nothing is kept here, so what is known from earlier searches is better than nothing.
    (!found.unreachable || !found.hits.is_empty()).then(|| rank(text, &topics, found.hits))
}

/// The analyze prompt run on a passage (nothing stored); `None` when no model answered or only the fallback did.
async fn reading_analysis(inner: &Arc<Inner>, job: JobId, text: &str) -> Option<Analysis> {
    let input = cb_prompts::analyze::Input {
        note: text,
        kind_hint: None,
        tag_vocab: &[],
        user_source: None,
    };
    let req = cb_prompts::analyze::build(&input, Vec::new());
    let (prompt_id, prompt_version) = (req.prompt_id, req.version);
    let v = ask::<cb_prompts::analyze::Out>(inner, req, Priority::Interactive, JobOwner::Transient(job))
        .await
        .ok()?;
    if v.degraded {
        return None;
    }
    Some(v.value.into_analysis(
        1,
        provenance(v.model, prompt_id, prompt_version),
        None,
    ))
}

/// A minimal analysis for a transient search (no model call): the content words as one keyword query. No sentence: only
/// one the AI wrote may leave the PC.
fn pseudo_analysis(text: &str) -> Analysis {
    let words = cb_text::tokens::content_words(text, "en");
    let query: Vec<String> = words.into_iter().take(8).collect();
    Analysis {
        original_version: 1,
        language: "en".into(),
        kind: EntryKind::Thought,
        title: String::new(),
        quote: None,
        entities: Vec::new(),
        tags: Vec::new(),
        domains: Vec::new(),
        keyword_queries: vec![query.join(" ")],
        semantic_query: String::new(),
        degraded: true,
        provenance: ModelProvenance {
            model: String::new(),
            digest: None,
            prompt_id: "transient".into(),
            prompt_version: 1,
        },
    }
}

/// Per-entry LLM budget: every model call for (entry, original_version) is counted; the cap (default 6) covers
/// analyze (1 or 3 when Split), refine (1 + 1 retry), verify (0 or 1) and annotate (0 or 1). Re-runs requested by the
/// user reset the count for that stage. Exceeding it marks the stage Degraded("call cap").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EnrichLimits {
    /// Default 6 (`Settings::enrich.max_llm_calls_per_entry`).
    pub max_llm_calls_per_entry: u32,
    /// Entries in flight at once; default 4.
    pub window: usize,
}

impl Default for EnrichLimits {
    /// 6 model calls per entry version, 4 entries in flight.
    fn default() -> Self {
        Self {
            max_llm_calls_per_entry: 6,
            window: 4,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use cb_scholar::{Endpoints, QueryLogSink, RetrievalPlan, ScholarConfig, SourceCache, SourceQuery};
    use cb_testkit::{FakeScholar, Fault};
    use cb_types::{NetworkSettings, QueryLogEntry, QueryTrigger, ResourceKind, Secrets, SourceId};
    use futures::FutureExt as _;
    use futures::future::BoxFuture;

    use super::*;

    /// Has an answer of this source and nothing else.
    struct Kept(Option<SourceId>);

    impl SourceCache for Kept {
        fn get(&self, s: SourceId, _: String) -> BoxFuture<'static, Option<Vec<Resource>>> {
            let kept = (self.0 == Some(s)).then(|| vec![found("Boredom", ResourceKind::Encyclopedia, "", "A feeling.")]);
            async { kept }.boxed()
        }
        fn put(&self, _: SourceId, _: String, _: Vec<Resource>, _: Duration) -> BoxFuture<'static, ()> {
            async {}.boxed()
        }
        fn record_spend(&self, _: SourceId, _: f64, _: Option<f64>) -> BoxFuture<'static, ()> {
            async {}.boxed()
        }
        fn budget_today(&self, _: SourceId) -> BoxFuture<'static, Option<(f64, Option<f64>)>> {
            async { None }.boxed()
        }
    }

    struct NoLog;

    impl QueryLogSink for NoLog {
        fn log(&self, _: Option<EntryId>, _: QueryLogEntry) {}
    }

    fn hub(fake: &FakeScholar, enabled: &[SourceId]) -> ScholarHub {
        hub_that_kept(None, fake, enabled)
    }

    fn hub_that_kept(kept: Option<SourceId>, fake: &FakeScholar, enabled: &[SourceId]) -> ScholarHub {
        let urls = fake.base_urls();
        let url = |s: SourceId| urls.get(&s).cloned().unwrap_or_default();
        let endpoints = Endpoints {
            wikipedia: url(SourceId::Wikipedia),
            sep: url(SourceId::Sep),
            ..Endpoints::default()
        };
        let mut cfg =
            ScholarConfig::from_settings(&NetworkSettings::default(), Secrets::default(), "tests".into(), endpoints);
        cfg.enabled = enabled.iter().copied().collect();
        ScholarHub::new(cfg, Arc::new(Kept(kept)), Arc::new(NoLog), None)
    }

    /// Asks Wikipedia and the Stanford Encyclopedia, the only two sources the fake serves here.
    fn plan() -> RetrievalPlan {
        let q = |kind| SourceQuery { text: "boredom".into(), kind, limit: 5, lang: "en".into() };
        RetrievalPlan {
            entry: None,
            queries: vec![
                (SourceId::Wikipedia, q(cb_scholar::QueryKind::Keyword)),
                (SourceId::Sep, q(cb_scholar::QueryKind::Keyword)),
            ],
            deadline: Duration::from_secs(12),
            trigger: QueryTrigger::Enrichment,
        }
    }

    async fn search(hub: &ScholarHub, plan: RetrievalPlan) -> Option<Vec<Resource>> {
        let found = collect_hits(hub, plan, CancellationToken::new(), &cb_rank::Topics::default(), |_| {}).await;
        (!found.unreachable).then_some(found.hits)
    }

    const BOTH: [SourceId; 2] = [SourceId::Wikipedia, SourceId::Sep];

    #[tokio::test]
    async fn no_answer_is_told_apart_from_no_hits() {
        let fake = FakeScholar::start().await;
        let answered = hub(&fake, &BOTH);
        assert!(search(&answered, plan()).await.is_some());
        fake.inject(SourceId::Sep, Fault::ServerError);
        assert!(search(&answered, plan()).await.is_some(), "one source answered");

        fake.inject(SourceId::Wikipedia, Fault::ServerError);
        let failing = hub(&fake, &BOTH);
        assert!(search(&failing, plan()).await.is_none());
        for _ in 0..4 {
            assert!(search(&failing, plan()).await.is_none());
        }
        // Back online: the first attempt goes out, however often it failed before.
        fake.clear_faults(SourceId::Wikipedia);
        fake.clear_faults(SourceId::Sep);
        assert!(search(&failing, plan()).await.is_some());
    }

    #[tokio::test]
    async fn a_kept_answer_is_no_sign_of_internet() {
        let fake = FakeScholar::start().await;
        let hub = hub_that_kept(Some(SourceId::Wikipedia), &fake, &BOTH);
        assert!(search(&hub, plan()).await.is_some(), "the other source answered");
        fake.inject(SourceId::Sep, Fault::ServerError);
        assert!(search(&hub, plan()).await.is_none());
        let topics = cb_rank::Topics::default();
        let found = collect_hits(&hub, plan(), CancellationToken::new(), &topics, |_| {}).await;
        assert_eq!((found.hits.len(), found.unreachable, found.offline_mode), (1, true, false), "still there to show");
        fake.clear_faults(SourceId::Sep);
        assert!(search(&hub, plan()).await.is_some());

        // A source that is only told to wait is no reason to search all over again.
        fake.inject(SourceId::Sep, Fault::RateLimited { retry_after_s: 3600 });
        let _ = search(&hub, plan()).await;
        assert!(search(&hub, plan()).await.is_some());

        let mut cfg = hub.config();
        cfg.offline = true;
        hub.set_config(cfg);
        let found = collect_hits(&hub, plan(), CancellationToken::new(), &topics, |_| {}).await;
        assert!(found.unreachable && found.offline_mode);
    }

    #[test]
    fn a_friend_is_nobody_to_read() {
        let mut a = pseudo_analysis("My neighbour Frank says patience is most of gardening");
        a.keyword_queries = vec!["patience gardening".into()];
        a.entities = vec![cb_types::Entity { name: "Frank".into(), kind: EntityKind::Person }];
        a.domains = vec![Domain::Personal];
        let book = |author| found("Dune", ResourceKind::Book, author, "Subjects: Deserts");
        assert!(rank("", &topics_of(&a), vec![book("Frank Herbert"), book("Anne Frank"), book("Frank")]).is_empty());
        a.domains = vec![Domain::Philosophy];
        assert_eq!(rank("", &topics_of(&a), vec![book("Semyon Frank")]).len(), 1);
    }

    fn found(title: &str, kind: ResourceKind, author: &str, snippet: &str) -> Resource {
        Resource {
            id: cb_types::ResourceId::new(),
            kind,
            title: title.into(),
            authors: vec![author.into()],
            year: None,
            venue: None,
            doi: None,
            url: format!("https://example.org/{}", title.replace(' ', "-")),
            oa_url: None,
            snippet: Some(snippet.into()),
            citations: None,
            hits: vec![cb_types::SourceHit {
                source: SourceId::OpenLibrary,
                native_id: title.into(),
                rank: 1,
                query: String::new(),
            }],
        }
    }

    #[test]
    fn reading_on_the_subject_comes_before_reading_by_name() {
        let books = || -> Vec<Resource> {
            ["Poetics", "Politics", "Physics", "Categories"]
                .map(|t| found(t, ResourceKind::Book, "Aristotle", "Subjects: Early works to 1800"))
                .into()
        };
        let mut hits = books();
        hits.push(found("Aristotle on Friendship", ResourceKind::Paper, "John Cooper", "Friendship in the Ethics, again."));
        let note = cb_rank::Topics::new(["friendship"], ["Aristotle"]);
        let ranked = rank("On friendship.", &note, hits);
        assert_eq!(ranked[0].resource.title, "Aristotle on Friendship");
        assert_eq!(ranked.len(), 1 + KEEP_BY_NAME);
        // With nothing on the subject the thinker's own books are all there is.
        assert_eq!(rank("On friendship.", &note, books()).len(), 4);
    }

    #[tokio::test]
    async fn nothing_to_ask_is_not_a_failure() {
        let fake = FakeScholar::start().await;
        let empty = RetrievalPlan { queries: Vec::new(), ..plan() };
        assert_eq!(search(&hub(&fake, &BOTH), empty).await.map(|h| h.len()), Some(0));
        assert_eq!(search(&hub(&fake, &[]), plan()).await.map(|h| h.len()), Some(0), "every source is turned off");
    }
}
