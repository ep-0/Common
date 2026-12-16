//! The crate's error type (frozen in DESIGN §4.1; cb-core maps it to `CoreError`).

use cb_llm::LlmError;
use cb_store::StoreError;
use cb_types::{DialogueId, QuestionId, TurnId};

/// Why a dialogue operation failed.
#[derive(Debug, Clone, thiserror::Error)]
pub enum DialogueError {
    /// A reply is streaming in this dialogue; nothing is queued. Returned by `send`, `regenerate`, `edit_and_resend`
    /// and `continue_reply`.
    #[error("a reply is still streaming in this dialogue")]
    Busy { dialogue: DialogueId, turn: TurnId },
    #[error("dialogue {0} not found")]
    NotFound(DialogueId),
    #[error("turn {0} not found")]
    TurnNotFound(TurnId),
    /// The request does not apply to that turn, e.g. editing a turn that is not the last user turn.
    #[error("not editable: {0}")]
    NotEditable(String),
    /// The model needed for the reply is not available (host down, model missing).
    #[error("model unavailable: {0}")]
    ModelUnavailable(String),
    /// The prompt still exceeds the context after folding.
    #[error("the prompt needs about {estimated} tokens but the context holds {limit}")]
    ContextOverflow { estimated: u32, limit: u32 },
    /// The operation waits for the user's answer to a question (e.g. the lifecycle gate's eviction question).
    #[error("waiting for an answer to question {0}")]
    AwaitingAnswer(QuestionId),
    /// A model call failed (including `LlmError::ForeignModel`, which ends the turn as `failed` with the reason).
    #[error("model call failed: {0}")]
    Llm(#[from] LlmError),
    #[error("store error: {0}")]
    Store(#[from] StoreError),
    #[error("cancelled")]
    Cancelled,
}
