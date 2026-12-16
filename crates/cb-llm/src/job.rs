//! Jobs: what callers submit to the scheduler and what they get back (DESIGN §4.7, §6.2, §6.3).

use cb_types::{
    ChatMessage, GenMetrics, JobId, JobOwner, Lane, ModelRole, Priority, Sampling, TaskKind,
};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use crate::error::LlmError;

/// One generation request for [`crate::Scheduler::submit`].
#[derive(Clone, Debug, PartialEq)]
pub struct GenRequest {
    pub task: TaskKind,
    pub priority: Priority,
    /// Acceptable model roles, in preference order.
    pub models: Vec<ModelRole>,
    pub messages: Vec<ChatMessage>,
    /// Sent explicitly on every request; `false` for every JSON task (§7.2).
    pub think: bool,
    /// Per-request sampling only; load options always come from the profile.
    pub sampling: Sampling,
    /// JSON schema for structured output (`format`).
    pub format: Option<serde_json::Value>,
    /// Prompt family, for lane affinity and prefix reuse (§6.2).
    pub family: &'static str,
    pub owner: JobOwner,
}

/// Progress of a job, delivered on [`JobHandle::events`] (bounded 64, coalesced: deltas concatenate while the consumer
/// is behind, so the HTTP reader is never stalled).
#[derive(Clone, Debug, PartialEq)]
pub enum GenEvent {
    /// Waiting in the priority queue.
    Queued { position: u32 },
    /// The model is being loaded (first request after an absence).
    Loading { model: String },
    /// Dispatched to a lane.
    Started { model: String, lane: Lane },
    /// Emitted when a preempted job restarts (on the same or another lane): the consumer discards all deltas so far.
    Restarted { lane: Lane },
    /// A thinking delta.
    Thinking(String),
    /// A content delta.
    Content(String),
    /// The job finished successfully (errors are returned by [`JobHandle::finish`]).
    Done(GenOutcome),
}

/// A finished generation.
#[derive(Clone, Debug, PartialEq)]
pub struct GenOutcome {
    pub model: String,
    pub lane: Lane,
    pub text: String,
    pub thinking: Option<String>,
    pub done_reason: DoneReasonT,
    pub metrics: GenMetrics,
}

/// Why generation stopped (`load`/`unload` replies never reach a job).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum DoneReasonT {
    Stop,
    /// Hit `num_predict`.
    Length,
    Other(String),
}

/// The caller's side of a submitted job. Dropping it cancels the job (which drops the HTTP stream, so Ollama aborts).
#[derive(Debug)]
#[must_use = "dropping a JobHandle cancels the job"]
pub struct JobHandle {
    pub id: JobId,
    /// Bounded 64, coalesced.
    pub events: async_channel::Receiver<GenEvent>,
    cancel: CancellationToken,
    /// The job's result; taken by `finish`.
    result: Option<oneshot::Receiver<Result<GenOutcome, LlmError>>>,
}

impl JobHandle {
    /// Only `Scheduler::submit` makes one.
    pub(crate) fn new(
        id: JobId,
        events: async_channel::Receiver<GenEvent>,
        cancel: CancellationToken,
        result: oneshot::Receiver<Result<GenOutcome, LlmError>>,
    ) -> Self {
        Self {
            id,
            events,
            cancel,
            result: Some(result),
        }
    }

    /// Cancels the job; `finish` then returns `LlmError::Cancelled`.
    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    /// Waits for the job to end. Events not read yet are dropped with the handle; the result does not depend on them.
    /// A job the scheduler dropped without an answer (it was shut down or dropped) ends with `LlmError::ShuttingDown`.
    pub async fn finish(mut self) -> Result<GenOutcome, LlmError> {
        match self.result.take() {
            Some(rx) => rx.await.unwrap_or(Err(LlmError::ShuttingDown)),
            None => Err(LlmError::Cancelled),
        }
    }
}

impl Drop for JobHandle {
    /// Cancels the job: dropping the handle drops the HTTP stream.
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

/// A validated structured output (§8.10 failure ladder).
#[derive(Clone, Debug, PartialEq)]
pub struct Validated<T> {
    pub value: T,
    pub model: String,
    pub lane: Lane,
    /// Model calls made (1 = first try).
    pub attempts: u8,
    /// Local syntactic repair or the validator-feedback repair produced the value.
    pub repaired: bool,
    /// The value is `StructuredOutput::fallback` (stage state `Degraded`).
    pub degraded: bool,
    /// Raw output of the last attempt.
    pub raw: String,
    pub metrics: GenMetrics,
}

/// What an embedding is for (§8.8): documents are embedded with no prefix; queries as
/// `Instruct: {instruct}\nQuery: {text}`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EmbedKind {
    Document,
    Query { instruct: &'static str },
}
