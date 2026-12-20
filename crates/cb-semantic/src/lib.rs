//! Embeddings and semantic search: the in-memory vector table, related entries, near-duplicates and hybrid passage
//! suggestions (DESIGN §4.12, §8.8).
//!
//! Vectors are L2-normalized, so a dot product is a cosine. At 512 dimensions 10k entries are about 20 MB and a
//! brute-force scan takes under 2 ms, so there is no vector database: [`VectorTable`] is one flat `Vec<f32>` and
//! [`top_k`] scans it. [`SemanticIndex`] owns the table, embeds through the scheduler's Embed lane
//! (`cb_llm::Scheduler::embed`), persists vectors with `cb_store::Vectors` keyed by (model, dims), and answers
//! related-entry, near-duplicate and suggestions-while-writing queries.
//!
//! Every public item is re-exported at the crate root.

mod embed;
mod error;
mod index;
mod table;

pub use error::SemanticError;
pub use index::{NEAR_DUPLICATE_MIN_SCORE, RELATED_K, RELATED_MIN_SCORE, SemanticIndex};
pub use table::{VectorTable, dot, top_k};

#[cfg(test)]
mod tests {
    use cb_types::{EntryId, Refinement, Resource};

    use super::*;

    fn assert_send_sync<T: Send + Sync + 'static>() {}
    fn assert_send<T: Send>(_: &T) {}

    /// Type-checks only (never called): cb-core spawns these futures on its tokio runtime, so they must be `Send`.
    fn futures_are_send(ix: &SemanticIndex, e: EntryId, r: &Refinement, rs: &[Resource]) {
        assert_send(&ix.validate_dims());
        assert_send(&ix.embed_original(e, 1, "text"));
        assert_send(&ix.embed_refinement(r));
        assert_send(&ix.embed_resources(rs));
        assert_send(&ix.cosine_text("a", "b"));
        assert_send(&ix.related(e, RELATED_K, RELATED_MIN_SCORE));
        assert_send(&ix.near_duplicates(e));
        assert_send(&ix.suggest_for_passage("passage", &[e], 5));
        assert_send(&ix.likeness("passage", &[]));
        assert_send(&ix.backfill(Box::new(|_, _| {})));
    }

    #[test]
    fn public_types_are_thread_safe() {
        assert_send_sync::<SemanticIndex>();
        assert_send_sync::<VectorTable>();
        assert_send_sync::<SemanticError>();
        let _ = futures_are_send;
    }

    #[test]
    fn dot_of_normalized_vectors_is_the_cosine() {
        assert!((dot(&[0.6, 0.8], &[0.6, 0.8]) - 1.0).abs() < 1e-6);
        assert!(dot(&[1.0, 0.0], &[0.0, 1.0]).abs() < 1e-6);
        assert!((dot(&[1.0, 0.0], &[-1.0, 0.0]) + 1.0).abs() < 1e-6);
    }
}
