//! Events core sends to the UI, and the sink backend crates emit them through.

use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::dialogue::{ContextReport, ModeStateView, TurnStatus};
use crate::docs::RecoveryItem;
use crate::entry::{EntrySummary, NearDuplicate, QueryLogEntry, Refinement, RelatedEntry};
use crate::ids::{DialogueId, DocId, EntryId, JobId, TurnId};
use crate::llm::GenMetrics;
use crate::resource::{QuoteAttribution, RankedResource};
use crate::settings::Settings;
use crate::working::Working;
use crate::status::{PullProgressView, Stage, StageState, SystemStatus, UserNotice, UserQuestion};

/// Everything the UI event pump receives (one consumer, `CoreApi::subscribe`).
#[derive(Clone, Debug, PartialEq)]
pub enum CoreEvent {
    /// Coalesced, at most 4 Hz.
    System(SystemStatus),
    EntryCreated(EntrySummary),
    EntryUpdated(EntrySummary),
    EntryRemoved(EntryId),
    /// It is out of the trash again. A note that is still in there can be `EntryUpdated` too.
    EntryRestored(EntryId),
    Stage {
        entry: EntryId,
        stage: Stage,
        state: StageState,
    },
    /// Coalesced, at most 30 Hz.
    RefinementStreaming {
        entry: EntryId,
        text_so_far: String,
    },
    RefinementReady {
        entry: EntryId,
        refinement: Refinement,
    },
    Resources {
        entry: EntryId,
        resources: Vec<RankedResource>,
        is_final: bool,
    },
    Attribution {
        entry: EntryId,
        attribution: QuoteAttribution,
    },
    Related {
        entry: EntryId,
        related: Vec<RelatedEntry>,
    },
    TransientSources {
        job: JobId,
        resources: Vec<RankedResource>,
        is_final: bool,
        /// False when no source could be reached, so an empty list says nothing about the passage.
        reached: bool,
    },
    NearDuplicate {
        entry: EntryId,
        dup: NearDuplicate,
    },
    QueryLogged {
        entry: EntryId,
        rec: QueryLogEntry,
    },
    Dialogue(DialogueEvent),
    /// Where `harvest` or `critique_passage` is, by the job the caller gave it.
    Working {
        job: JobId,
        now: Working,
    },
    Pull {
        job: JobId,
        model: String,
        progress: PullProgressView,
    },
    Notice(UserNotice),
    Question(UserQuestion),
    RecoveryAvailable(Vec<RecoveryItem>),
    /// Emitted after update_settings succeeds (and after a migration on load). The UI stores it in its settings global;
    /// views observe it and re-apply theme, fonts and editor options.
    SettingsChanged(Arc<Settings>),
    /// A library rename, move, Save As or trash changed a document's path or its title; open views update their
    /// DocMeta. `from` is `to` when only the title changed ("What is time" became "What is time?").
    DocMoved {
        doc: DocId,
        from: PathBuf,
        to: PathBuf,
        title: String,
        trashed: bool,
    },
    /// A folder of essays was renamed, moved, deleted or brought back. The `DocMoved` of its essays come after it.
    FolderMoved {
        from: PathBuf,
        to: PathBuf,
        trashed: bool,
    },
    /// A backup was made, or failed.
    BackupsChanged,
    /// Many notes or dialogues were added at once: lists are to be read again.
    ListsChanged,
    /// A reading was put on the list of what to read, or taken off it, or was read.
    ReadingListChanged,
    /// Lessons were added, changed or removed, or the person was somewhere else in them.
    LessonsChanged,
    /// A remark, an objection or a step beside this essay was added, changed or removed.
    BesideChanged(DocId),
    /// The notes that bear on this question changed.
    GatheredChanged(EntryId),
}

/// Implemented by cb-core (coalescing, §6.3). Lives in cb-types so cb-enrich and cb-dialogue can both take it.
pub trait EventSink: Send + Sync {
    fn emit(&self, e: CoreEvent);
}

/// Streaming dialogue events.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DialogueEvent {
    /// "Loading qwen3.5:9b…", "Queued".
    Waiting {
        dialogue: DialogueId,
        reason: String,
    },
    TurnStarted {
        dialogue: DialogueId,
        turn: TurnId,
        model: String,
    },
    /// Where the AI is with the reply: when the step changes, and at most every half second when something came.
    Working {
        dialogue: DialogueId,
        turn: TurnId,
        now: Working,
    },
    /// Preempted and restarted: discard deltas.
    Restarted { dialogue: DialogueId, turn: TurnId },
    /// Appended deltas, coalesced at 30 Hz.
    Delta {
        dialogue: DialogueId,
        turn: TurnId,
        content: String,
        thinking: String,
    },
    TurnFinished {
        dialogue: DialogueId,
        turn: TurnId,
        status: TurnStatus,
        metrics: Option<GenMetrics>,
    },
    StateChanged {
        dialogue: DialogueId,
        state: ModeStateView,
    },
    Context {
        dialogue: DialogueId,
        report: ContextReport,
    },
    Renamed { dialogue: DialogueId, title: String },
    /// Put in the trash (`deleted`), or brought back from it.
    Trashed { dialogue: DialogueId, deleted: bool },
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::dialogue::Challenge;
    use crate::test_util::round_trip;

    #[derive(Default)]
    struct Recorder(Mutex<Vec<CoreEvent>>);

    impl EventSink for Recorder {
        fn emit(&self, e: CoreEvent) {
            self.0.lock().expect("lock").push(e);
        }
    }

    #[test]
    fn event_sink_is_object_safe_and_shareable() {
        let rec = Arc::new(Recorder::default());
        let sink: Arc<dyn EventSink> = rec.clone();
        let entry = EntryId::new();
        sink.emit(CoreEvent::EntryRemoved(entry));
        sink.emit(CoreEvent::SettingsChanged(Arc::new(Settings::default())));
        let events = rec.0.lock().expect("lock");
        assert_eq!(events[0], CoreEvent::EntryRemoved(entry));
        assert!(matches!(events[1], CoreEvent::SettingsChanged(_)));
        fn assert_send_sync<T: Send + Sync + Clone>() {}
        assert_send_sync::<CoreEvent>();
    }

    #[test]
    fn dialogue_events_round_trip() {
        let dialogue = DialogueId::new();
        let turn = TurnId::new();
        for e in [
            DialogueEvent::Waiting {
                dialogue,
                reason: "Queued".into(),
            },
            DialogueEvent::TurnStarted {
                dialogue,
                turn,
                model: "qwen3.5:9b".into(),
            },
            DialogueEvent::Restarted { dialogue, turn },
            DialogueEvent::Delta {
                dialogue,
                turn,
                content: "Why".into(),
                thinking: String::new(),
            },
            DialogueEvent::TurnFinished {
                dialogue,
                turn,
                status: TurnStatus::Complete,
                metrics: None,
            },
            DialogueEvent::StateChanged {
                dialogue,
                state: ModeStateView {
                    phase: None,
                    phases: vec![],
                    phase_ix: 0,
                    moves: vec![],
                    card: vec![],
                    moves_used: vec![],
                    turn: 0,
                    challenge: Challenge::Gentle,
                    use_book: false,
                },
            },
            DialogueEvent::Context {
                dialogue,
                report: ContextReport::default(),
            },
        ] {
            round_trip(&e);
        }
    }
}
