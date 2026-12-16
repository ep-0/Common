//! The crate's error type (frozen in DESIGN §4.1; cb-core maps it to `CoreError`).

use cb_llm::LlmError;
use cb_store::StoreError;

/// Why a semantic operation failed.
#[derive(Debug, Clone, thiserror::Error)]
pub enum SemanticError {
    /// No embed profile is configured, or its model is not installed. Callers fall back to FTS-only behaviour.
    #[error("semantic search is disabled (no embedding model)")]
    Disabled,
    /// The embedder returned vectors of another length than the active (model, dims) key expects.
    #[error("embedding has {got} dimensions, expected {expected}")]
    DimsMismatch { expected: u32, got: u32 },
    /// The embed request failed (including `LlmError::ForeignModel` while a foreign embedder is resident).
    #[error("embedding request failed: {0}")]
    Llm(#[from] LlmError),
    /// Reading or writing the `vectors` table (or `app_meta`) failed.
    #[error("vector store error: {0}")]
    Store(#[from] StoreError),
    /// The operation was cancelled (shutdown, or superseded by a newer request).
    #[error("cancelled")]
    Cancelled,
}
