//! The enrichment pipeline: the per-entry stage DAG, call caps, retries and status events (DESIGN §4.13, §8).
//!
//! [`Enricher`] runs the stage DAG of §8.1 for each (entry, original version): Embed -> Link, opt-in Instant
//! Wikipedia, Analyze -> Refine (rephrase or gloss) -> Gate -> Verify, Provenance, and Retrieve -> Rank -> Annotate.
//! At most [`EnrichLimits::window`] entries are in flight; every stage's state is persisted in `stage_status` with an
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
pub use enricher::{EnrichDeps, EnrichLimits, Enricher};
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

    #[test]
    fn default_limits_match_the_design() {
        let l = EnrichLimits::default();
        assert_eq!(l.max_llm_calls_per_entry, 6);
        assert_eq!(l.window, 4);
    }
}
