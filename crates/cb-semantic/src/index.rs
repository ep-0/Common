//! `SemanticIndex`: embedding, the persisted vector table, related entries, near-duplicates and suggestions.
#![expect(
    unused_variables,
    reason = "scaffold stub: bodies are todo!() until the semantic unit implements them"
)]

use std::sync::{Arc, RwLock};

use cb_llm::Scheduler;
use cb_store::Store;
use cb_types::{EmbedProfile, EntryId, Refinement, Resource, SuggestionWhy};

use crate::error::SemanticError;
use crate::table::VectorTable;

/// How many related entries the Link stage stores as `entry_links(kind = semantic)` (§8.8).
pub const RELATED_K: usize = 5;
/// Minimum cosine for a related entry (§8.8; also the "Use my book" block's threshold, §8.9).
pub const RELATED_MIN_SCORE: f32 = 0.55;
/// Minimum cosine for a near-duplicate (§8.8). Text-identical duplicates are found by `entries.norm_hash` instead.
pub const NEAR_DUPLICATE_MIN_SCORE: f32 = 0.95;

/// The semantic index. Cheap to clone (all clones share one table). Every method that embeds goes through the
/// scheduler's Embed lane, so requests are deferred (never failed) while a foreign embedder is resident (§7.4).
#[derive(Clone)]
pub struct SemanticIndex {
    #[expect(
        dead_code,
        reason = "scaffold stub: the semantic unit implements the index"
    )]
    inner: Arc<Inner>,
}

/// Shared state: the store, the scheduler, the table of original vectors and the active embed profile.
#[expect(
    dead_code,
    reason = "scaffold stub: the semantic unit implements the index"
)]
struct Inner {
    store: Store,
    sched: Scheduler,
    table: RwLock<VectorTable>,
    profile: Option<EmbedProfile>,
}

impl SemanticIndex {
    /// Loads every stored vector of the active (model, dims) key (`app_meta`) into memory. With `profile == None` the
    /// index is created disabled: [`SemanticIndex::enabled`] is false and embedding methods return
    /// [`SemanticError::Disabled`].
    pub async fn load(
        store: Store,
        sched: Scheduler,
        profile: Option<EmbedProfile>,
    ) -> Result<Self, SemanticError> {
        todo!("semantic")
    }

    /// Embeds a probe with `dimensions: 512`. If the returned length is not 512 (or the server ignores MRL), switches to the
    /// model's native size (1024 for qwen3-embedding:0.6b), stores (model, dims), and schedules a backfill.
    /// Returns the dimensions in use.
    pub async fn validate_dims(&self) -> Result<u32, SemanticError> {
        todo!("semantic")
    }

    /// True when an embed profile is configured (and its dimensions are known).
    #[must_use]
    pub fn enabled(&self) -> bool {
        todo!("semantic")
    }

    /// The active key: (embedding model, dimensions). `None` when disabled.
    #[must_use]
    pub fn key(&self) -> Option<(String /* model */, u32 /* dims */)> {
        todo!("semantic")
    }

    /// Embeds an original version as a document (no prefix), stores it under `VecOwner::Original` and adds it to the
    /// in-memory table. Inputs over about 1,500 words are chunked by paragraph and the chunk vectors averaged and
    /// re-normalized.
    pub async fn embed_original(
        &self,
        entry: EntryId,
        version: u32,
        text: &str,
    ) -> Result<Vec<f32>, SemanticError> {
        todo!("semantic")
    }

    /// Embeds a refinement as a document and stores it under `VecOwner::Refinement`.
    pub async fn embed_refinement(&self, r: &Refinement) -> Result<Vec<f32>, SemanticError> {
        todo!("semantic")
    }

    /// Embeds resources (title + snippet) as documents, one vector per resource in input order. Cached by
    /// `ResourceId`: vectors already stored for the active key are not re-embedded.
    pub async fn embed_resources(&self, rs: &[Resource]) -> Result<Vec<Vec<f32>>, SemanticError> {
        todo!("semantic")
    }

    /// Cosine similarity of two texts, both embedded as documents (the faithfulness gate's `min_cosine` input).
    pub async fn cosine_text(&self, a: &str, b: &str) -> Result<f32, SemanticError> {
        todo!("semantic")
    }

    /// Up to `k` other live entries whose latest original is at least `min_score` similar to `entry`'s, best first
    /// (the Link stage uses [`RELATED_K`] and [`RELATED_MIN_SCORE`]).
    pub async fn related(
        &self,
        entry: EntryId,
        k: usize,
        min_score: f32,
    ) -> Result<Vec<(EntryId, f32)>, SemanticError> {
        todo!("semantic")
    }

    /// Other entries with cosine [`NEAR_DUPLICATE_MIN_SCORE`] (0.95) or more to `entry`, best first.
    pub async fn near_duplicates(
        &self,
        entry: EntryId,
    ) -> Result<Vec<(EntryId, f32)>, SemanticError> {
        todo!("semantic")
    }

    /// Suggestions while writing (§8.8): the passage is embedded as a query (`Instruct: ...\nQuery: ...`); vector top 30
    /// and FTS5 BM25 top 30 (terms by TF-IDF from `entry_vocab`) are fused with RRF; entries in `exclude` (already cited
    /// in the document) are dropped; homeless entries are boosted by 1.15 and captures from the last 7 days by 1.05.
    /// Returns the top `k` with the reason each matched. Without an embedder it uses FTS only (never `Disabled`).
    pub async fn suggest_for_passage(
        &self,
        passage: &str,
        exclude: &[EntryId],
        k: usize,
    ) -> Result<Vec<(EntryId, f32, SuggestionWhy)>, SemanticError> {
        todo!("semantic")
    }

    /// Re-embeds everything missing for the active key after a model or dims change, in batches at Background
    /// priority, calling `progress(done, total)` after each batch. Returns the number of vectors written.
    pub async fn backfill(
        &self,
        progress: Box<dyn Fn(u32, u32) + Send + Sync>,
    ) -> Result<u32, SemanticError> {
        todo!("semantic")
    }
}
