//! The scheduler's error type (DESIGN §4.7, §11).

use cb_types::ValidationIssue;

/// Every way a scheduled model call can fail. cb-core converts it into `CoreError` (`impl From<LlmError>`).
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum LlmError {
    /// No usable Ollama server or model (host down, model not installed); stages wait as `Waiting(ModelUnavailable)`.
    #[error("the model is unavailable: {0}")]
    Unavailable(String),
    /// Ollama answered with an error (HTTP status, mid-stream `{"error"}`, incomplete stream) after retries.
    #[error("Ollama error: {0}")]
    Ollama(String),
    /// The output failed validation and every rung of the repair ladder (§8.10) failed, with no fallback.
    #[error("the model output failed validation ({} issue(s))", issues.len())]
    Invalid {
        /// The validator issues of the last attempt.
        issues: Vec<ValidationIssue>,
        /// The raw output of the last attempt.
        raw: String,
    },
    /// The output hit `num_predict` even after the doubled retry.
    #[error("the model output was cut off at the length limit")]
    Truncated,
    /// Cancelled by the caller (`JobHandle::cancel`, a dropped handle, `Scheduler::cancel_owner`).
    #[error("cancelled")]
    Cancelled,
    /// The prompt does not fit the model's context window.
    #[error("the prompt needs about {estimated} tokens but the context holds {limit}")]
    ContextOverflow {
        /// Estimated prompt tokens (`TokenEstimator`).
        estimated: u32,
        /// The profile's `num_ctx`.
        limit: u32,
    },
    /// The per-entry LLM call cap (§4.13) was reached.
    #[error("the model call cap for this item was reached")]
    CallCapReached,
    /// `Scheduler::shutdown` ran; no new work is accepted.
    #[error("the scheduler is shutting down")]
    ShuttingDown,
    /// The lifecycle gate refused to displace another client's model (the user said no, or remembered no).
    #[error("Another app is using {model}, so this wasn't sent.")]
    ForeignModel {
        /// The foreign model that would have been displaced.
        model: String,
    },
}
