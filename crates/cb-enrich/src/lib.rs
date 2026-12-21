//! The enrichment pipeline: the per-entry stage DAG, retries and status events (DESIGN §4.13, §8).
//!
//! [`Enricher`] runs these stages for each (entry, original version): Embed -> Link, beside Analyze -> Refine (with the
//! faithfulness gate, and one more try in the Minimal style when it rejects; a quotation is not reworded), then
//! Retrieve -> Rank. The other stages of §8.1 (Verify, Provenance, Annotate) are recorded as `Skipped`.
//! At most four entries are in flight; every stage's state is persisted in `stage_status` with an
//! idempotency key, so work resumes after a crash ([`Enricher::resume_pending`]) and re-runs append rather than
//! overwrite. Progress reaches the UI as `CoreEvent`s through the [`EventSink`].
//!
//! Every public item is re-exported at the crate root.

mod bears;
mod enricher;
mod error;
mod words;

// Both defined in cb-types (§4.1): `CoreApi::enrich` takes `StageSet`; cb-dialogue takes `EventSink`.
pub use cb_types::{EventSink, StageSet};
pub use enricher::{EnrichDeps, Enricher};
pub use error::EnrichError;

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_send_sync<T: Send + Sync + 'static>() {}
    fn assert_send<T: Send>(_: &T) {}

    /// Type-checks only (never called): cb-core spawns this future on its tokio runtime, so it must be `Send`.
    fn futures_are_send(e: &Enricher) {
        assert_send(&e.resume_pending());
    }

    #[test]
    fn public_types_are_thread_safe() {
        assert_send_sync::<Enricher>();
        assert_send_sync::<EnrichDeps>();
        assert_send_sync::<EnrichError>();
        let _ = futures_are_send;
    }
}
