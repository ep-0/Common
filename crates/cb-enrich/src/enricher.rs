//! `Enricher`: the per-entry stage DAG, its in-flight window and its limits.
//!
//! Prototype implementation (reduced rigor): each entry runs its stages sequentially on one of `window` worker tasks:
//! Embed -> Link -> Analyze -> Refine (rephrase or gloss, original never touched) -> Retrieve -> Rank. Verify,
//! Provenance and Annotate are recorded as `Skipped` (TODO(prototype)). The per-entry call cap is not enforced yet
//! (TODO(prototype)).

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use cb_llm::Scheduler;
use cb_scholar::{ScholarHub, SourceEvent};
use cb_semantic::SemanticIndex;
use cb_store::Store;
use cb_types::{
    Analysis, CoreEvent, EntryDetail, EntryId, EntryKind, EventSink, JobId, JobOwner, LinkKind,
    ModelProvenance, ModelRole, Priority, RankedResource, RefineStyle, Refinement, RefinementId,
    RefinementKind, RefinementStatus, Resource, RunId, Settings, Stage, StageSet, StageState,
    TextAuthor, Timestamp,
};
use tokio_util::sync::CancellationToken;

use crate::error::EnrichError;

/// Resources kept per entry after ranking.
const KEEP_RESOURCES: usize = 12;
/// Related entries kept by the Link stage.
const RELATED_K: usize = 8;
/// Least cosine for a semantic link.
const RELATED_MIN: f32 = 0.55;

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
    inner: Arc<Inner>,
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
struct Inner {
    deps: EnrichDeps,
    #[expect(
        dead_code,
        reason = "TODO(prototype): the per-entry call cap is not enforced yet"
    )]
    limits: EnrichLimits,
    high: async_channel::Sender<Job>,
    low: async_channel::Sender<Job>,
    active: Mutex<HashMap<EntryId, CancellationToken>>,
    paused: tokio::sync::watch::Sender<bool>,
}

impl Inner {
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
        if tx.try_send(job).is_err() {
            tracing::warn!("enrichment queue closed; job dropped");
        }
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
        let paused = deps.settings.borrow().enrichment.paused;
        let inner = Arc::new(Inner {
            deps,
            limits,
            high,
            low,
            active: Mutex::new(HashMap::new()),
            paused: tokio::sync::watch::Sender::new(paused),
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

    /// Pauses (`true`) or resumes (`false`) background enrichment. Paused stages stay queued in `stage_status`.
    pub fn pause(&self, paused: bool) {
        self.inner.paused.send_replace(paused);
    }
}

async fn worker(
    weak: Weak<Inner>,
    high: async_channel::Receiver<Job>,
    low: async_channel::Receiver<Job>,
) {
    loop {
        let job = tokio::select! {
            biased;
            j = high.recv() => j,
            j = low.recv() => j,
        };
        let Ok(job) = job else { break };
        let Some(inner) = weak.upgrade() else { break };
        let res = cb_guard(run_job(&inner, job)).await;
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

async fn run_job(inner: &Arc<Inner>, job: Job) {
    match job {
        Job::Sources { job, text } => {
            let cancel = CancellationToken::new();
            let resources = transient_sources(inner, &text, cancel).await;
            inner.emit(CoreEvent::TransientSources {
                job,
                resources,
                is_final: true,
            });
        }
        Job::Entry {
            entry,
            stages,
            force,
            style,
        } => {
            // Wait while paused (user-requested refinements are not held back).
            if style.is_none() {
                let mut rx = inner.paused.subscribe();
                let _ = rx.wait_for(|p| !*p).await;
            }
            let cancel = CancellationToken::new();
            inner.active().insert(entry, cancel.clone());
            let r = tokio::select! {
                r = run_entry(inner, entry, stages, force, style, &cancel) => r,
                () = cancel.cancelled() => Err(EnrichError::Cancelled),
            };
            inner.active().remove(&entry);
            match r {
                Ok(()) => {}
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

async fn run_entry(
    inner: &Arc<Inner>,
    entry: EntryId,
    stages: StageSet,
    force: bool,
    style: Option<RefineStyle>,
    cancel: &CancellationToken,
) -> Result<(), EnrichError> {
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
    let mut analysis = detail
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

    // --- Embed + Link -------------------------------------------------------------------------------------------
    let semantic = inner.deps.semantic.as_ref().filter(|s| s.enabled());
    if should_run(Stage::Embed).await {
        match semantic {
            None => {
                inner
                    .set_stage(entry, version, Stage::Embed, StageState::Skipped("no embedding model".into()))
                    .await;
            }
            Some(sem) => {
                inner.set_stage(entry, version, Stage::Embed, running()).await;
                let st = match sem.embed_original(entry, version, &text).await {
                    Ok(_) => StageState::Done,
                    Err(e) => failed(e),
                };
                inner.set_stage(entry, version, Stage::Embed, st).await;
            }
        }
    }
    if should_run(Stage::Link).await {
        match semantic {
            None => {
                inner
                    .set_stage(entry, version, Stage::Link, StageState::Skipped("no embedding model".into()))
                    .await;
            }
            Some(sem) => {
                inner.set_stage(entry, version, Stage::Link, running()).await;
                let st = link(inner, sem, entry).await;
                inner.set_stage(entry, version, Stage::Link, st).await;
            }
        }
    }

    // --- Analyze ------------------------------------------------------------------------------------------------
    if should_run(Stage::Analyze).await {
        inner.set_stage(entry, version, Stage::Analyze, running()).await;
        match analyze(inner, entry, version, &text, &detail).await {
            Ok(a) => {
                let st = if a.degraded {
                    StageState::Degraded("fallback analysis".into())
                } else {
                    StageState::Done
                };
                analysis = Some(a);
                inner.set_stage(entry, version, Stage::Analyze, st).await;
            }
            Err(e) => inner.set_stage(entry, version, Stage::Analyze, failed(e)).await,
        }
    }

    // --- Refine (+ Verify) --------------------------------------------------------------------------------------
    if should_run(Stage::Refine).await {
        if matches!(original.author, TextAuthor::Model { .. }) {
            inner
                .set_stage(entry, version, Stage::Refine, StageState::Skipped("model-authored original".into()))
                .await;
        } else {
            inner.set_stage(entry, version, Stage::Refine, running()).await;
            let kind = analysis.as_ref().map_or(detail.summary.kind, |a| a.kind);
            let style = style.unwrap_or(settings.enrichment.default_style);
            let st = match refine(inner, entry, version, &text, kind, style, analysis.as_ref(), &detail, &settings)
                .await
            {
                Ok(st) => st,
                Err(e) => failed(e),
            };
            inner.set_stage(entry, version, Stage::Refine, st).await;
        }
    }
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
        let skip = if settings.network.offline {
            Some("offline")
        } else if detail.summary.private {
            Some("private entry")
        } else if analysis.is_none() {
            Some("needs analysis")
        } else {
            None
        };
        if let Some(reason) = skip {
            for s in [Stage::Retrieve, Stage::Rank] {
                inner
                    .set_stage(entry, version, s, StageState::Skipped(reason.into()))
                    .await;
            }
        } else if let Some(a) = analysis.as_ref() {
            inner.set_stage(entry, version, Stage::Retrieve, running()).await;
            let cfg = inner.deps.hub.config();
            let plan = cb_scholar::plan_retrieval(a, &text, false, false, &cfg);
            let hits = collect_hits(inner, plan, cancel.child_token(), |partial| {
                inner.emit(CoreEvent::Resources {
                    entry,
                    resources: partial,
                    is_final: false,
                });
            })
            .await;
            inner
                .set_stage(entry, version, Stage::Retrieve, StageState::Done)
                .await;
            inner.set_stage(entry, version, Stage::Rank, running()).await;
            let ranked = rank(&text, hits);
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
        }
    }
    if should_run(Stage::Annotate).await {
        // TODO(prototype): LLM relevance judgments and "why" notes.
        inner
            .set_stage(entry, version, Stage::Annotate, StageState::Skipped("not in prototype".into()))
            .await;
    }
    Ok(())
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

async fn analyze(
    inner: &Arc<Inner>,
    entry: EntryId,
    version: u32,
    text: &str,
    detail: &EntryDetail,
) -> Result<Analysis, EnrichError> {
    let store = &inner.deps.store;
    let vocab = store.entries().tag_vocabulary(40).await.unwrap_or_default();
    let blocked = store.entries().blocked_tags(entry).await.unwrap_or_default();
    let input = cb_prompts::analyze::Input {
        note: text,
        kind_hint: None,
        tag_vocab: &vocab,
        user_source: detail.user_source.as_deref(),
    };
    // TODO(prototype): the Split strategy (three smaller calls) is not used.
    let req = cb_prompts::analyze::build(&input, blocked);
    let (prompt_id, prompt_version) = (req.prompt_id, req.version);
    let v = inner
        .deps
        .sched
        .structured::<cb_prompts::analyze::Out>(
            req,
            Priority::Background,
            vec![ModelRole::Fast, ModelRole::Primary],
            JobOwner::Entry(entry),
        )
        .await?;
    let degraded = v.degraded;
    let mut a = v.value.into_analysis(
        version,
        ModelProvenance {
            model: v.model,
            digest: None,
            prompt_id: prompt_id.into(),
            prompt_version,
        },
        detail.user_source.as_deref(),
    );
    a.degraded |= degraded;
    store.entries().put_analysis(entry, a.clone()).await?;
    let summary = store.entries().apply_model_metadata(entry, &a).await?;
    inner.emit(CoreEvent::EntryUpdated(summary));
    Ok(a)
}

#[expect(
    clippy::too_many_arguments,
    reason = "prototype: one flat function per stage"
)]
async fn refine(
    inner: &Arc<Inner>,
    entry: EntryId,
    version: u32,
    text: &str,
    kind: EntryKind,
    style: RefineStyle,
    analysis: Option<&Analysis>,
    detail: &EntryDetail,
    settings: &Settings,
) -> Result<StageState, EnrichError> {
    let sched = &inner.deps.sched;
    let lang = analysis.map_or("en", |a| a.language.as_str()).to_owned();
    let (refinement_kind, rewrite, faith, status, model, prompt_id, prompt_version) =
        if kind.is_verbatim() {
            let author = detail.summary.author.clone().or_else(|| {
                analysis
                    .and_then(|a| a.quote.as_ref())
                    .and_then(|q| q.author.clone())
            });
            let req = cb_prompts::gloss::build(text, author.as_deref());
            let (pid, pv) = (req.prompt_id, req.version);
            let v = sched
                .structured::<cb_prompts::gloss::Out>(
                    req,
                    Priority::UserVisible,
                    vec![ModelRole::Primary, ModelRole::Fast],
                    JobOwner::Entry(entry),
                )
                .await?;
            (
                RefinementKind::Gloss,
                v.value.gloss,
                None,
                RefinementStatus::Ok,
                v.model,
                pid,
                pv,
            )
        } else {
            let entities = analysis.map(|a| a.entities.clone()).unwrap_or_default();
            let must_keep = cb_faithful::protected_terms(text, &entities, &lang);
            let mut style_now = style;
            let mut retry_issues: Option<Vec<String>> = None;
            let mut attempt = 0;
            loop {
                attempt += 1;
                let req = cb_prompts::rephrase::build(&cb_prompts::rephrase::Input {
                    note: text,
                    kind,
                    must_keep: must_keep.clone(),
                    style: style_now,
                    retry_issues: retry_issues.clone(),
                });
                let (pid, pv) = (req.prompt_id, req.version);
                let v = sched
                    .structured::<cb_prompts::rephrase::Out>(
                        req,
                        Priority::UserVisible,
                        vec![ModelRole::Primary, ModelRole::Fast],
                        JobOwner::Entry(entry),
                    )
                    .await?;
                let opts = cb_faithful::FaithOptions::for_style(style_now);
                let report = cb_faithful::check(
                    text,
                    &v.value.rewrite,
                    &must_keep,
                    style_now,
                    &lang,
                    &opts,
                    None,
                );
                let status = cb_faithful::status_of(&report);
                if status == RefinementStatus::Rejected && attempt < 2 {
                    retry_issues = Some(
                        report
                            .violations
                            .iter()
                            .map(|v| format!("{v:?}"))
                            .collect(),
                    );
                    style_now = RefineStyle::Minimal;
                    continue;
                }
                break (
                    RefinementKind::Rephrase(style_now),
                    v.value.rewrite,
                    Some(report),
                    status,
                    v.model,
                    pid,
                    pv,
                );
            }
        };
    let r = Refinement {
        id: RefinementId::new(),
        entry,
        original_version: version,
        kind: refinement_kind,
        text: rewrite,
        provenance: Some(ModelProvenance {
            model,
            digest: None,
            prompt_id: prompt_id.into(),
            prompt_version,
        }),
        faith,
        status,
        created_at: Timestamp::now(),
    };
    let store = &inner.deps.store;
    store.entries().insert_refinement(r.clone()).await?;
    if status == RefinementStatus::Ok && settings.enrichment.headline_refined_when_ok {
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

/// Drives one fan-out to completion; `partial` receives the hits ranked so far after each answer.
async fn collect_hits(
    inner: &Arc<Inner>,
    plan: cb_scholar::RetrievalPlan,
    cancel: CancellationToken,
    partial: impl Fn(Vec<RankedResource>),
) -> Vec<Resource> {
    let rx = inner.deps.hub.fan_out(plan, cancel);
    let mut hits: Vec<Resource> = Vec::new();
    let note = String::new();
    while let Ok(ev) = rx.recv().await {
        match ev {
            SourceEvent::Results { hits: h, .. } => {
                if !h.is_empty() {
                    hits.extend(h);
                    partial(rank(&note, hits.clone()));
                }
            }
            SourceEvent::Failed { source, error } => {
                tracing::debug!(?source, %error, "source failed");
            }
            SourceEvent::Skipped { .. } => {}
            SourceEvent::Finished => break,
        }
    }
    hits
}

fn rank(note: &str, hits: Vec<Resource>) -> Vec<RankedResource> {
    let candidates = cb_rank::dedupe(hits);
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
    ranked.truncate(KEEP_RESOURCES);
    ranked
}

async fn transient_sources(
    inner: &Arc<Inner>,
    text: &str,
    cancel: CancellationToken,
) -> Vec<RankedResource> {
    let cfg = inner.deps.hub.config();
    if cfg.offline || text.trim().is_empty() {
        return Vec::new();
    }
    let a = pseudo_analysis(text);
    let plan = cb_scholar::plan_retrieval(&a, text, false, true, &cfg);
    let hits = collect_hits(inner, plan, cancel, |_| {}).await;
    rank(text, hits)
}

/// A minimal analysis for a transient search (no model call): the content words as one keyword query.
fn pseudo_analysis(text: &str) -> Analysis {
    let words = cb_text::tokens::content_words(text, "en");
    let query: Vec<String> = words.into_iter().take(8).collect();
    let semantic: String = text.chars().take(300).collect();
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
        semantic_query: semantic,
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
