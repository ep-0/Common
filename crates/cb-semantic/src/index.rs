//! `SemanticIndex`: embedding, the persisted vector table, related entries, near-duplicates and suggestions.
//!
//! Prototype implementation (reduced rigor): brute-force search over an in-memory table of the latest original of
//! every entry; every operation is a graceful no-op (or FTS-only) when no embed profile is configured.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, RwLock};

use cb_llm::{EmbedKind, Scheduler};
use cb_store::{Store, VecOwner, VecOwnerKind};
use cb_types::{EmbedProfile, EntryId, Priority, Refinement, Resource, SuggestionWhy};

use crate::embed::{
    CHUNK_WORDS, Embedder, ResourceCache, chunk_text, map_llm, mean_normalized, normalize,
    resource_text, text_hash,
};
use crate::error::SemanticError;
use crate::table::{VectorTable, above, top_k};

mod likeness;

/// How many related entries the Link stage stores as `entry_links(kind = semantic)` (§8.8).
pub const RELATED_K: usize = 5;
/// Minimum cosine for a related entry (§8.8; also the "Use my book" block's threshold, §8.9).
pub const RELATED_MIN_SCORE: f32 = 0.55;
/// Minimum cosine for a near-duplicate (§8.8). Text-identical duplicates are found by `entries.norm_hash` instead.
pub const NEAR_DUPLICATE_MIN_SCORE: f32 = 0.95;

/// The instruction of query-side embeddings (Qwen3-Embedding style `Instruct: ...\nQuery: ...`).
const PASSAGE_INSTRUCT: &str =
    "Given a passage of an essay, retrieve notes from a commonplace book that are relevant to it";
/// Candidates taken from each retriever before fusion (§8.8).
const FUSE_TOP: usize = 30;
/// Reciprocal rank fusion constant.
const RRF_K: f32 = 60.0;
/// Most FTS terms taken from a passage (by idf).
const PASSAGE_TERMS: usize = 8;
/// Backfill batch size.
const BACKFILL_BATCH: u32 = 16;
/// `app_meta` key holding the dimensions in use for a model (`semantic.dims.<model>`).
fn dims_key(model: &str) -> String {
    format!("semantic.dims.{model}")
}

/// The semantic index. Cheap to clone (all clones share one table). Every method that embeds goes through the
/// scheduler's Embed lane, so requests are deferred (never failed) while a foreign embedder is resident (§7.4).
#[derive(Clone)]
pub struct SemanticIndex {
    inner: Arc<Inner>,
}

/// Shared state: the store, the embedder, the table of original vectors and the active key.
struct Inner {
    store: Store,
    embedder: Arc<dyn Embedder>,
    table: RwLock<VectorTable>,
    /// (model, dims) when enabled.
    key: RwLock<Option<(String, u32)>>,
    resources: Mutex<ResourceCache>,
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
        Self::load_with(store, Arc::new(sched), profile).await
    }

    /// [`SemanticIndex::load`] over any embedder (tests script vectors through this seam).
    pub(crate) async fn load_with(
        store: Store,
        embedder: Arc<dyn Embedder>,
        profile: Option<EmbedProfile>,
    ) -> Result<Self, SemanticError> {
        let key = match profile {
            None => None,
            Some(p) => {
                let stored = store
                    .meta()
                    .get(dims_key(&p.name))
                    .await?
                    .and_then(|v| v.parse::<u32>().ok())
                    .filter(|d| *d > 0);
                Some((p.name.clone(), stored.unwrap_or(p.dims)))
            }
        };
        let ix = Self {
            inner: Arc::new(Inner {
                store,
                embedder,
                table: RwLock::new(VectorTable::default()),
                key: RwLock::new(key),
                resources: Mutex::new(ResourceCache::default()),
            }),
        };
        ix.reload_table().await?;
        Ok(ix)
    }

    /// Rebuilds the in-memory table from the store for the active key (latest version of each entry only).
    async fn reload_table(&self) -> Result<(), SemanticError> {
        let Some((model, dims)) = self.key() else {
            *self.write_table() = VectorTable::default();
            return Ok(());
        };
        let rows = self
            .inner
            .store
            .vectors()
            .load_all(VecOwnerKind::Original, model, dims)
            .await?;
        // Keep the highest version per entry.
        let mut latest: HashMap<EntryId, (u32, Vec<f32>)> = HashMap::new();
        for (owner, v) in rows {
            if let VecOwner::Original { entry, version } = owner {
                if v.len() != dims as usize {
                    continue;
                }
                let replace = latest.get(&entry).is_none_or(|(have, _)| version > *have);
                if replace {
                    latest.insert(entry, (version, v));
                }
            }
        }
        let mut t = VectorTable {
            dims: dims as usize,
            ..VectorTable::default()
        };
        for (entry, (version, v)) in latest {
            t.owners.push(VecOwner::Original { entry, version });
            t.data.extend_from_slice(&v);
        }
        *self.write_table() = t;
        Ok(())
    }

    fn read_table(&self) -> std::sync::RwLockReadGuard<'_, VectorTable> {
        self.inner
            .table
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn write_table(&self) -> std::sync::RwLockWriteGuard<'_, VectorTable> {
        self.inner
            .table
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn require_key(&self) -> Result<(String, u32), SemanticError> {
        self.key().ok_or(SemanticError::Disabled)
    }

    /// Embeds documents (chunked and averaged when long), checking the dimensions.
    async fn embed_doc(&self, text: &str, priority: Priority) -> Result<Vec<f32>, SemanticError> {
        let (_, dims) = self.require_key()?;
        let chunks = chunk_text(text, CHUNK_WORDS);
        let vecs = self
            .inner
            .embedder
            .embed(chunks, EmbedKind::Document, priority)
            .await
            .map_err(map_llm)?;
        for v in &vecs {
            if v.len() != dims as usize {
                return Err(SemanticError::DimsMismatch {
                    expected: dims,
                    got: u32::try_from(v.len()).unwrap_or(u32::MAX),
                });
            }
        }
        let mut v = if vecs.len() == 1 {
            vecs.into_iter().next().unwrap_or_default()
        } else {
            mean_normalized(&vecs)
        };
        normalize(&mut v);
        Ok(v)
    }

    /// Embeds a probe with `dimensions: 512`. If the returned length is not 512 (or the server ignores MRL), switches to the
    /// model's native size (1024 for qwen3-embedding:0.6b), stores (model, dims), and schedules a backfill.
    /// Returns the dimensions in use.
    pub async fn validate_dims(&self) -> Result<u32, SemanticError> {
        let (model, dims) = self.require_key()?;
        let vecs = self
            .inner
            .embedder
            .embed(
                vec!["dimension probe".to_owned()],
                EmbedKind::Document,
                Priority::Background,
            )
            .await
            .map_err(map_llm)?;
        let got = vecs
            .first()
            .map_or(0, |v| u32::try_from(v.len()).unwrap_or(u32::MAX));
        if got == 0 {
            return Err(SemanticError::DimsMismatch { expected: dims, got });
        }
        if got != dims {
            tracing::info!(%model, expected = dims, got, "the embedder uses another size; switching");
            self.inner
                .store
                .meta()
                .set(dims_key(&model), got.to_string())
                .await?;
            *self
                .inner
                .key
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some((model, got));
            self.inner
                .resources
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clear();
            self.reload_table().await?;
            // TODO(prototype): the caller (cb-core) schedules `backfill`; nothing is spawned here.
        }
        Ok(got)
    }

    /// True when an embed profile is configured (and its dimensions are known).
    #[must_use]
    pub fn enabled(&self) -> bool {
        self.key().is_some()
    }

    /// Whether `entry` has been read by the embedding model, so that it can be matched by meaning.
    #[must_use]
    pub fn knows(&self, entry: EntryId) -> bool {
        self.entry_vector(entry).is_some()
    }

    /// The active key: (embedding model, dimensions). `None` when disabled.
    #[must_use]
    pub fn key(&self) -> Option<(String /* model */, u32 /* dims */)> {
        self.inner
            .key
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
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
        let (model, dims) = self.require_key()?;
        let v = self.embed_doc(text, Priority::Background).await?;
        self.inner
            .store
            .vectors()
            .put(
                VecOwner::Original { entry, version },
                model,
                dims,
                v.clone(),
                text_hash(text),
            )
            .await?;
        self.upsert_row(entry, version, &v);
        Ok(v)
    }

    /// Replaces (or adds) `entry`'s row when `version` is at least the one in the table.
    fn upsert_row(&self, entry: EntryId, version: u32, v: &[f32]) {
        let mut t = self.write_table();
        if t.dims != v.len() {
            return;
        }
        let dims = t.dims;
        let existing = t.owners.iter().position(
            |o| matches!(o, VecOwner::Original { entry: e, .. } if *e == entry),
        );
        match existing {
            Some(i) => {
                if let VecOwner::Original { version: have, .. } = t.owners[i]
                    && have > version
                {
                    return;
                }
                t.owners[i] = VecOwner::Original { entry, version };
                t.data[i * dims..(i + 1) * dims].copy_from_slice(v);
            }
            None => {
                t.owners.push(VecOwner::Original { entry, version });
                t.data.extend_from_slice(v);
            }
        }
    }

    /// Embeds a refinement as a document and stores it under `VecOwner::Refinement`.
    pub async fn embed_refinement(&self, r: &Refinement) -> Result<Vec<f32>, SemanticError> {
        let (model, dims) = self.require_key()?;
        let v = self.embed_doc(&r.text, Priority::Background).await?;
        self.inner
            .store
            .vectors()
            .put(
                VecOwner::Refinement(r.id),
                model,
                dims,
                v.clone(),
                text_hash(&r.text),
            )
            .await?;
        Ok(v)
    }

    /// Embeds resources (title + snippet) as documents, one vector per resource in input order. Cached by
    /// `ResourceId`: vectors already stored for the active key are not re-embedded.
    pub async fn embed_resources(&self, rs: &[Resource]) -> Result<Vec<Vec<f32>>, SemanticError> {
        let (model, dims) = self.require_key()?;
        let texts: Vec<String> = rs.iter().map(resource_text).collect();
        let hashes: Vec<u64> = texts.iter().map(|t| text_hash(t)).collect();
        let mut out: Vec<Option<Vec<f32>>> = {
            let mut cache = self
                .inner
                .resources
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            hashes
                .iter()
                .map(|h| cache.get(*h, dims as usize))
                .collect()
        };
        let missing: Vec<usize> = (0..rs.len()).filter(|i| out[*i].is_none()).collect();
        if !missing.is_empty() {
            let batch: Vec<String> = missing.iter().map(|i| texts[*i].clone()).collect();
            let vecs = self
                .inner
                .embedder
                .embed(batch, EmbedKind::Document, Priority::Background)
                .await
                .map_err(map_llm)?;
            if vecs.len() != missing.len() {
                return Err(SemanticError::Cancelled);
            }
            for (i, mut v) in missing.into_iter().zip(vecs) {
                if v.len() != dims as usize {
                    return Err(SemanticError::DimsMismatch {
                        expected: dims,
                        got: u32::try_from(v.len()).unwrap_or(u32::MAX),
                    });
                }
                normalize(&mut v);
                self.inner
                    .store
                    .vectors()
                    .put(
                        VecOwner::Resource(rs[i].id),
                        model.clone(),
                        dims,
                        v.clone(),
                        hashes[i],
                    )
                    .await?;
                self.inner
                    .resources
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .put(hashes[i], dims as usize, v.clone());
                out[i] = Some(v);
            }
        }
        Ok(out.into_iter().map(Option::unwrap_or_default).collect())
    }

    /// Cosine similarity of two texts, both embedded as documents (the faithfulness gate's `min_cosine` input).
    pub async fn cosine_text(&self, a: &str, b: &str) -> Result<f32, SemanticError> {
        let va = self.embed_doc(a, Priority::UserVisible).await?;
        let vb = self.embed_doc(b, Priority::UserVisible).await?;
        Ok(crate::table::dot(&va, &vb))
    }

    /// The table row of `entry`'s latest original, cloned.
    fn entry_vector(&self, entry: EntryId) -> Option<Vec<f32>> {
        let t = self.read_table();
        t.owners
            .iter()
            .position(|o| matches!(o, VecOwner::Original { entry: e, .. } if *e == entry))
            .map(|i| t.row(i).to_vec())
    }

    /// Entry ids of table rows, with their scores.
    fn rows_to_entries(&self, rows: Vec<(usize, f32)>) -> Vec<(EntryId, f32)> {
        let t = self.read_table();
        rows.into_iter()
            .filter_map(|(i, s)| match t.owners.get(i) {
                Some(VecOwner::Original { entry, .. }) => Some((*entry, s)),
                _ => None,
            })
            .collect()
    }

    /// Drops entries that no longer exist.
    async fn live(&self, hits: Vec<(EntryId, f32)>, k: usize) -> Result<Vec<(EntryId, f32)>, SemanticError> {
        let mut out = Vec::new();
        for (e, s) in hits {
            if out.len() >= k {
                break;
            }
            // TODO(prototype): also skip trashed entries once the store exposes it cheaply.
            if self.inner.store.entries().summary(e).await?.is_some() {
                out.push((e, s));
            }
        }
        Ok(out)
    }

    /// Up to `k` other live entries whose latest original is at least `min_score` similar to `entry`'s, best first
    /// (the Link stage uses [`RELATED_K`] and [`RELATED_MIN_SCORE`]).
    pub async fn related(
        &self,
        entry: EntryId,
        k: usize,
        min_score: f32,
    ) -> Result<Vec<(EntryId, f32)>, SemanticError> {
        self.require_key()?;
        let Some(q) = self.entry_vector(entry) else {
            return Ok(Vec::new());
        };
        let rows = {
            let t = self.read_table();
            let exclude =
                |o: &VecOwner| matches!(o, VecOwner::Original { entry: e, .. } if *e == entry);
            // Over-fetch a little: some hits may be gone from the store.
            top_k(&q, &t, k.saturating_mul(2).max(k), &exclude)
                .into_iter()
                .filter(|(_, s)| *s >= min_score)
                .collect::<Vec<_>>()
        };
        let hits = self.rows_to_entries(rows);
        self.live(hits, k).await
    }

    /// Other entries with cosine [`NEAR_DUPLICATE_MIN_SCORE`] (0.95) or more to `entry`, best first.
    pub async fn near_duplicates(
        &self,
        entry: EntryId,
    ) -> Result<Vec<(EntryId, f32)>, SemanticError> {
        self.require_key()?;
        let Some(q) = self.entry_vector(entry) else {
            return Ok(Vec::new());
        };
        let rows = {
            let t = self.read_table();
            let exclude =
                |o: &VecOwner| matches!(o, VecOwner::Original { entry: e, .. } if *e == entry);
            above(&q, &t, NEAR_DUPLICATE_MIN_SCORE, &exclude)
        };
        let hits = self.rows_to_entries(rows);
        self.live(hits, usize::MAX).await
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
        if k == 0 || passage.trim().is_empty() {
            return Ok(Vec::new());
        }
        let excluded: HashSet<EntryId> = exclude.iter().copied().collect();

        // Vector side (skipped when disabled or when the embedder fails).
        let mut vector_hits: Vec<EntryId> = Vec::new();
        if self.enabled() {
            match self
                .inner
                .embedder
                .embed(
                    vec![passage.to_owned()],
                    EmbedKind::Query {
                        instruct: PASSAGE_INSTRUCT,
                    },
                    Priority::UserVisible,
                )
                .await
            {
                Ok(mut vecs) if !vecs.is_empty() => {
                    let mut q = vecs.swap_remove(0);
                    normalize(&mut q);
                    let rows = {
                        let t = self.read_table();
                        let ex = |o: &VecOwner| {
                            matches!(o, VecOwner::Original { entry, .. } if excluded.contains(entry))
                        };
                        if q.len() == t.dims {
                            top_k(&q, &t, FUSE_TOP, &ex)
                        } else {
                            Vec::new()
                        }
                    };
                    vector_hits = self
                        .rows_to_entries(rows)
                        .into_iter()
                        .map(|(e, _)| e)
                        .collect();
                }
                Ok(_) => {}
                Err(e) => {
                    if matches!(map_llm(e.clone()), SemanticError::Cancelled) {
                        return Err(SemanticError::Cancelled);
                    }
                    tracing::debug!(error = %e, "passage embedding failed; keyword suggestions only");
                }
            }
        }

        // Keyword side: the passage's highest-idf terms, OR-joined.
        let terms = passage_terms(passage);
        let mut keyword_hits: Vec<EntryId> = Vec::new();
        let mut top_terms: Vec<String> = Vec::new();
        if !terms.is_empty() {
            let mut idf = self.inner.store.search().idf(terms).await?;
            idf.retain(|(_, w)| *w > 0.0);
            idf.sort_by(|a, b| b.1.total_cmp(&a.1));
            idf.truncate(PASSAGE_TERMS);
            top_terms = idf.into_iter().map(|(t, _)| t).collect();
            let query = top_terms
                .iter()
                .map(|t| format!("\"{}\"", t.replace('"', "\"\"")))
                .collect::<Vec<_>>()
                .join(" OR ");
            if !query.is_empty() {
                keyword_hits = self
                    .inner
                    .store
                    .search()
                    .entries_bm25(query, u32::try_from(FUSE_TOP).unwrap_or(30))
                    .await?
                    .into_iter()
                    .map(|(e, _)| e)
                    .filter(|e| !excluded.contains(e))
                    .collect();
            }
        }

        // Reciprocal rank fusion.
        let mut fused: HashMap<EntryId, (f32, bool, bool)> = HashMap::new();
        for (rank, e) in vector_hits.iter().enumerate() {
            let slot = fused.entry(*e).or_insert((0.0, false, false));
            slot.0 += 1.0 / (RRF_K + rank as f32 + 1.0);
            slot.1 = true;
        }
        for (rank, e) in keyword_hits.iter().enumerate() {
            let slot = fused.entry(*e).or_insert((0.0, false, false));
            slot.0 += 1.0 / (RRF_K + rank as f32 + 1.0);
            slot.2 = true;
        }
        // TODO(prototype): homeless (x1.15) and recent-capture (x1.05) boosts.
        let mut ranked: Vec<(EntryId, f32, SuggestionWhy)> = fused
            .into_iter()
            .map(|(e, (score, sem, kw))| {
                let why = match (sem, kw) {
                    (true, true) => SuggestionWhy::Both,
                    (true, false) => SuggestionWhy::Semantic,
                    _ => SuggestionWhy::Keyword(top_terms.clone()),
                };
                (e, score, why)
            })
            .collect();
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        ranked.truncate(k);
        Ok(ranked)
    }

    /// Re-embeds everything missing for the active key after a model or dims change, in batches at Background
    /// priority, calling `progress(done, total)` after each batch. Returns the number of vectors written.
    pub async fn backfill(
        &self,
        progress: Box<dyn Fn(u32, u32) + Send + Sync>,
    ) -> Result<u32, SemanticError> {
        let (model, dims) = self.require_key()?;
        let mut written = 0u32;
        for kind in [VecOwnerKind::Original, VecOwnerKind::Refinement] {
            loop {
                let batch = self
                    .inner
                    .store
                    .vectors()
                    .missing(kind, model.clone(), dims, BACKFILL_BATCH)
                    .await?;
                if batch.is_empty() {
                    break;
                }
                let mut progressed = false;
                for (owner, text) in batch {
                    let v = match self.embed_doc(&text, Priority::Background).await {
                        Ok(v) => v,
                        Err(SemanticError::Cancelled) => return Err(SemanticError::Cancelled),
                        Err(e) => {
                            tracing::debug!(error = %e, "backfill: one text could not be embedded");
                            continue;
                        }
                    };
                    self.inner
                        .store
                        .vectors()
                        .put(owner.clone(), model.clone(), dims, v.clone(), text_hash(&text))
                        .await?;
                    if let VecOwner::Original { entry, version } = owner {
                        self.upsert_row(entry, version, &v);
                    }
                    written += 1;
                    progressed = true;
                }
                progress(written, written);
                if !progressed {
                    // Every text of the batch failed: stop instead of looping on it forever.
                    break;
                }
            }
        }
        Ok(written)
    }
}

/// Distinct lowercase words (3+ letters) of a passage, the candidates for the keyword side.
fn passage_terms(passage: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    passage
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 3)
        .map(str::to_lowercase)
        .filter(|w| seen.insert(w.clone()))
        .take(64)
        .collect()
}

#[cfg(test)]
mod tests {
    use cb_llm::LlmError;
    use futures::FutureExt as _;
    use futures::future::BoxFuture;

    use super::*;

    /// A deterministic embedder: a bag-of-letters vector of `dims` dimensions.
    struct Letters(usize);

    impl Embedder for Letters {
        fn embed(
            &self,
            texts: Vec<String>,
            _kind: EmbedKind,
            _priority: Priority,
        ) -> BoxFuture<'static, Result<Vec<Vec<f32>>, LlmError>> {
            let dims = self.0;
            async move {
                Ok(texts
                    .iter()
                    .map(|t| {
                        let mut v = vec![0.0f32; dims];
                        for c in t.to_lowercase().chars().filter(char::is_ascii_lowercase) {
                            v[(c as usize - 'a' as usize) % dims] += 1.0;
                        }
                        normalize(&mut v);
                        v
                    })
                    .collect())
            }
            .boxed()
        }
    }

    fn profile(dims: u32) -> EmbedProfile {
        EmbedProfile {
            dims,
            ..EmbedProfile::recommended()
        }
    }

    #[tokio::test]
    async fn disabled_index_is_a_graceful_no_op() {
        let (store, _dir) = Store::open_temp().expect("temp store");
        let ix = SemanticIndex::load_with(store, Arc::new(Letters(26)), None)
            .await
            .expect("load");
        assert!(!ix.enabled());
        assert!(matches!(
            ix.embed_original(EntryId::new(), 1, "x").await,
            Err(SemanticError::Disabled)
        ));
        // Suggestions fall back to keywords (empty store: nothing found, no error).
        let s = ix
            .suggest_for_passage("virtue and fortune", &[], 5)
            .await
            .expect("fts only");
        assert!(s.is_empty());
    }

    #[tokio::test]
    async fn validate_dims_switches_to_the_native_size() {
        let (store, _dir) = Store::open_temp().expect("temp store");
        let ix = SemanticIndex::load_with(store, Arc::new(Letters(26)), Some(profile(512)))
            .await
            .expect("load");
        assert_eq!(ix.validate_dims().await.expect("probe"), 26);
        assert_eq!(ix.key().map(|k| k.1), Some(26));
    }
}
