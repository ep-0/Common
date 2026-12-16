//! The crate's error type (frozen in DESIGN §4.1; cb-core maps it to `CoreError`).

use cb_llm::LlmError;
use cb_store::StoreError;
use cb_types::EntryId;

/// Why an enrichment operation failed. Per-stage failures are not errors of this type: they are recorded as
/// `StageState`s (`Failed`, `Degraded`, `Waiting`, `Skipped`) and emitted as `CoreEvent::Stage`.
#[derive(Debug, Clone, thiserror::Error)]
pub enum EnrichError {
    /// The entry does not exist (or was deleted while queued).
    #[error("entry {0} not found")]
    NotFound(EntryId),
    #[error("store error: {0}")]
    Store(#[from] StoreError),
    #[error("model call failed: {0}")]
    Llm(#[from] LlmError),
    #[error("cancelled")]
    Cancelled,
    /// The enricher is shutting down and accepts no new work.
    #[error("the enricher is shutting down")]
    ShuttingDown,
}
