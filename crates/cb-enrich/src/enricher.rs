//! `Enricher`: the per-entry stage DAG, its in-flight window and its limits.
#![expect(
    unused_variables,
    reason = "scaffold stub: bodies are todo!() until the enrich unit implements them"
)]

use std::sync::Arc;

use cb_llm::Scheduler;
use cb_scholar::ScholarHub;
use cb_semantic::SemanticIndex;
use cb_store::Store;
use cb_types::{EntryId, EventSink, JobId, Priority, RefineStyle, Settings, StageSet};

use crate::error::EnrichError;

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
    #[expect(
        dead_code,
        reason = "scaffold stub: the enrich unit implements the pipeline"
    )]
    inner: Arc<Inner>,
}

/// Shared state: the dependencies and the current limits.
#[expect(
    dead_code,
    reason = "scaffold stub: the enrich unit implements the pipeline"
)]
struct Inner {
    deps: EnrichDeps,
    limits: EnrichLimits,
}

impl Enricher {
    /// Builds the enricher. Called by cb-core on its tokio runtime (the pipeline's tasks are spawned there).
    #[must_use]
    pub fn new(deps: EnrichDeps) -> Self {
        todo!("enrich")
    }

    /// Queues the full stage DAG for a new capture (`Priority::UserVisible` for new captures).
    pub fn on_captured(&self, entry: EntryId, priority: Priority) {
        todo!("enrich")
    }

    /// Re-runs `stages` for the entry's latest original version. `force` re-runs stages whose idempotency key is already
    /// `done` (and resets the call-cap count for those stages). Re-runs append new refinements and supersede only
    /// suggested resources, never saved or dismissed ones.
    pub fn rerun(&self, entry: EntryId, stages: StageSet, force: bool) {
        todo!("enrich")
    }

    /// Cancels every queued and running stage of the entry (its scheduler jobs and scholarly fan-out included).
    pub fn cancel(&self, entry: EntryId) {
        todo!("enrich")
    }

    /// At startup: re-queues every stage left `queued`, `running` or `waiting` (`Stages::resumable`). Returns how many
    /// entries were re-queued.
    pub async fn resume_pending(&self) -> Result<u32, EnrichError> {
        todo!("enrich")
    }

    /// Transient, user-initiated source search for arbitrary text (may use the OpenAlex reserve). Results arrive as
    /// `CoreEvent::TransientSources { job, .. }` for the returned job id; nothing is stored as an entry.
    #[must_use]
    pub fn find_sources_for_text(&self, text: String) -> JobId {
        todo!("enrich")
    }

    /// On-demand refinement in `style`, or Try again (always forced, new seed). Skipped for model-authored originals;
    /// quotations and excerpts are glossed, never rephrased.
    pub fn refine(&self, entry: EntryId, style: RefineStyle) {
        todo!("enrich")
    }

    /// Pauses (`true`) or resumes (`false`) background enrichment. Paused stages stay queued in `stage_status`.
    pub fn pause(&self, paused: bool) {
        todo!("enrich")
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
