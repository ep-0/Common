//! `DialogueEngine`: dialogues, streaming turns, controls, folds, harvest and critique.
#![expect(
    unused_variables,
    reason = "scaffold stub: bodies are todo!() until the dialogue unit implements them"
)]

use std::sync::Arc;

use cb_llm::Scheduler;
use cb_store::Store;
use cb_types::{
    CritiqueComment, CritiqueIssue, DialogueControl, DialogueId, DialogueView, EntryId, EventSink,
    HarvestResult, InsightCandidate, Settings, StartDialogue, TurnId, TurnOptions,
};

use crate::book::BookContext;
use crate::error::DialogueError;

/// The dialogue engine. Cheap to clone (all clones share one set of streaming dialogues). Replies stream as
/// `CoreEvent::Dialogue` events through the [`cb_types::EventSink`]; at most one reply streams per dialogue.
#[derive(Clone)]
pub struct DialogueEngine {
    #[expect(
        dead_code,
        reason = "scaffold stub: the dialogue unit implements the engine"
    )]
    inner: Arc<Inner>,
}

/// Shared state: store, scheduler, events, settings and the book context.
#[expect(
    dead_code,
    reason = "scaffold stub: the dialogue unit implements the engine"
)]
struct Inner {
    store: Store,
    sched: Scheduler,
    events: Arc<dyn EventSink>,
    settings: tokio::sync::watch::Receiver<Settings>,
    book: Arc<dyn BookContext>,
}

impl DialogueEngine {
    /// `events` is cb_types::EventSink (cb-dialogue does not depend on cb-enrich).
    #[must_use]
    pub fn new(
        store: Store,
        sched: Scheduler,
        events: Arc<dyn EventSink>,
        settings: tokio::sync::watch::Receiver<Settings>,
        book: Arc<dyn BookContext>,
    ) -> Self {
        todo!("dialogue")
    }

    /// Builds the byte-stable system message once and stores it with Dialogues::create(NewDialogue{..}). For an
    /// Opener::Model mode without first_message it appends the synthetic opener user turn (§2.3) and starts the reply.
    pub async fn start(&self, s: StartDialogue) -> Result<DialogueView, DialogueError> {
        todo!("dialogue")
    }

    /// Rebuilt from Dialogues::load (DialogueRecord).
    pub async fn view(&self, id: DialogueId) -> Result<DialogueView, DialogueError> {
        todo!("dialogue")
    }

    /// Err(Busy) while a reply is streaming in this dialogue (also for regenerate, edit_and_resend, continue_reply).
    /// Appends the user turn (text + `<guide>`) and starts the reply, which streams via events.
    pub async fn send(
        &self,
        id: DialogueId,
        text: String,
        opts: TurnOptions,
    ) -> Result<TurnId, DialogueError> {
        todo!("dialogue")
    }

    /// Supersedes the last reply and resends the same prompt with a new seed.
    pub async fn regenerate(
        &self,
        id: DialogueId,
        opts: TurnOptions,
    ) -> Result<TurnId, DialogueError> {
        todo!("dialogue")
    }

    /// Supersedes user turn `turn` (the last user turn) and everything after it, then sends `text` in its place.
    pub async fn edit_and_resend(
        &self,
        id: DialogueId,
        turn: TurnId,
        text: String,
        opts: TurnOptions,
    ) -> Result<TurnId, DialogueError> {
        todo!("dialogue")
    }

    /// After done_reason == length: asks the model to continue exactly where it stopped.
    pub async fn continue_reply(&self, id: DialogueId) -> Result<TurnId, DialogueError> {
        todo!("dialogue")
    }

    /// Stops the reply streaming in this dialogue, if any. Never blocks.
    pub fn stop(&self, id: DialogueId) {
        todo!("dialogue")
    }

    /// Every control carries the DialogueId. Persists through `Dialogues::update_meta` and `save_state`; never rewrites
    /// the stored system prompt (only a fold does).
    pub async fn control(&self, id: DialogueId, c: DialogueControl) -> Result<(), DialogueError> {
        todo!("dialogue")
    }

    /// Extracts insight candidates (plus the thesis, open-question and objection extras) with `user_words` aligned to
    /// author turns.
    pub async fn harvest(&self, id: DialogueId) -> Result<HarvestResult, DialogueError> {
        todo!("dialogue")
    }

    /// One Entries::create_insight(InsightCapture) per pick: user_words -> original by the user + Distilled refinement;
    /// no user_words -> original by Model{model} (author_model set). Links derived_from the seed entry.
    pub async fn save_insights(
        &self,
        id: DialogueId,
        picks: Vec<InsightCandidate>,
    ) -> Result<Vec<EntryId>, DialogueError> {
        todo!("dialogue")
    }

    /// Located comments on `passage`, whose first byte is at document offset `base`; each comment's quote is aligned to
    /// the passage (exact or fuzzy >= 0.9) and unalignable comments are dropped.
    pub async fn critique(
        &self,
        passage: String,
        base: usize,
        focus: Option<CritiqueIssue>,
    ) -> Result<Vec<CritiqueComment>, DialogueError> {
        todo!("dialogue")
    }
}
