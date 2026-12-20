//! FakeCore (feature `fake`): an in-memory `CoreApi` for UI development and headless UI tests (DESIGN §4.16).
//!
//! Owned by the `api-fake` unit (§13). Nothing here touches the disk (but see the user dictionary note below) or
//! needs tokio: the library is an in-memory tree, the recovery journal an in-memory map, and delayed work (latency,
//! streamed deltas, enrichment stages, pull progress, scripted questions) runs on one plain thread named "fake-core".
//!
//! Behaviour worth knowing when writing UI tests against it:
//! - Every `Pending` resolves after `FakeScript::latency` (immediately when zero); events are emitted before.
//! - Citation keys are assigned at capture and never change; a merge keeps the absorbed key as an alias; a source
//!   gets its key on its first citation (`format_insert` with CitationKey or Footnote), which also saves it.
//! - Enrichment runs every requested stage about 60 ms apart; `fail_rate` makes stages fail (deterministically per
//!   entry and run) with a Notice carrying `NoticeAction::Retry`. Private entries and Offline mode send nothing:
//!   their network stages (Provenance, Retrieve, Rank, Annotate) end `Skipped("Private")` / `Skipped("Offline")`.
//! - Dialogue replies stream at `tokens_per_s` words per second; while one streams, send/regenerate/edit/continue
//!   fail with `CoreError::busy()`. They go through the steps of their depth: thinking, writing, and from "Think twice"
//!   on the draft is tested and written again. `expected_times` never changes. What a message has in it changes its
//!   reply: `[fails]` breaks off, and trying it again works; `[fails again]` is whole and breaks off when it is asked
//!   for again; `[waits]` and `[loads]` stand in the queue or load for two seconds first; `[stalls]` sends one piece and
//!   then nothing, until it is stopped or hurried. A changed message with `[only stored]` in it is stored and gets no
//!   reply, as when the disk is full; the next try works.
//! - Scripted questions are raised 2 s after start, then one a second. One offering the choices `allow` and `deny`
//!   stands for the lifecycle gate's question (§7.4): while it is open, `refine` waits as `Waiting(ForeignModel)`
//!   (unless `models.allow_evict_foreign` decides), and answering runs (`allow`) or fails (`deny`, with a Retry) the
//!   waiting rewrites. "Remember" is honoured only when the question offers it.
//! - The model inventory lists `qwen3.8:27b` as installed (as on the reference machine), never with a role.
//! - A scripted placement whose document title matches a scripted file's name binds that file to the placement's
//!   DocId, and the document gets a folio holding the entries placed in it.
//! - A file whose name contains "1252" opens read-only (it stands for a non-UTF-8 file). Names compare without case
//!   (as on NTFS); `.trash` and Windows device names (CON, NUL, COM1, ...) are refused for files and folders.
//! - Paths FakeCore hands out never point into the library for its own files: `spell_config().user_dict` is under a
//!   per-process folder in `%TEMP%` (cb-spell creates it when a word is learned; the only thing that may touch the
//!   disk), and `print_doc`'s file exists only in memory.

use std::sync::Arc;
use std::time::Duration;

use cb_types::{DialogueView, EntryDetail, HostState, LibraryNodeView, UserQuestion};

use crate::CoreApi;

mod backup;
mod books;
mod cite;
mod collections;
mod core_impl;
mod dialogue;
mod enrich;
mod entries;
mod gathered;
mod hub;
mod lessons;
mod library;
mod reading;
mod recovery;
mod sample;
mod sched;
mod settings_edit;
mod shelf;
mod state;
mod system;
mod text;
mod trash;
mod written;

/// What FakeCore starts with and how it behaves.
#[derive(Clone, Debug)]
pub struct FakeScript {
    pub entries: Vec<EntryDetail>,
    pub dialogues: Vec<DialogueView>,
    /// Speed of scripted dialogue and refinement deltas.
    pub tokens_per_s: f32,
    /// Fraction (0.0 to 1.0) of enrichment stages that fail.
    pub fail_rate: f32,
    pub host: HostState,
    /// Added before each `Pending` resolves.
    pub latency: Duration,
    /// The in-memory library tree.
    pub library: Vec<LibraryNodeView>,
    /// Raised once each, a few seconds after start.
    pub questions: Vec<UserQuestion>,
    /// The first n `capture()` calls fail with a retryable `CoreError` (CaptureBar tests).
    pub fail_captures: u32,
    /// The PC is not plugged in: notes wait for their rewording.
    pub on_battery: bool,
    /// Ollama runs without a model the app could use.
    pub no_models: bool,
}

/// Implements every `CoreApi` method in memory (the library is an in-memory tree; nothing touches the disk), streams
/// scripted dialogue deltas and enrichment stages on a plain thread.
pub fn start(script: FakeScript) -> Arc<dyn CoreApi> {
    core_impl::start(script)
}

/// 60 varied entries, 2 dialogues, a small library and one question.
#[must_use]
pub fn sample_script() -> FakeScript {
    sample::script()
}
