//! FakeCore's in-memory state and the effect buffer every operation writes its events and delayed tasks into.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use cb_types::{
    Attention, CollectionId, CollectionKind, CoreEvent, DialogueId, DialogueView, DocId, DraftCapture,
    EntryDetail, EntryId, HostState, JobId, LibraryNodeView, LinkKind, MachineFacts, QuestionId,
    RefineStyle, ResourceId, Secrets, SessionState, Settings, StageSet, Timestamp, TurnId, UserQuestion,
    WorkStep,
};

use super::core_impl::Inner;
use super::library::Library;
use super::recovery::FakeRecovery;
use super::sched::Task;
use super::text;
use crate::CoreError;

/// Where FakeCore's library lives when the script has no library to derive it from.
pub(super) const DEFAULT_LIBRARY_ROOT: &str = r"C:\Common Sample\Library";

/// Remembered retryable jobs (`NoticeAction::Retry`); the oldest is forgotten beyond this.
pub(super) const MAX_JOBS: usize = 32;

/// Installed on the reference machine but never offered for a role ("too slow here", §14): FakeCore lists it as
/// installed so the advisor UI and the conformance suite have it to show.
pub(super) const SLOW_MODEL: &str = "qwen3.8:27b";

/// Events and delayed tasks produced by one operation. Applied while the state lock is still held, so events reach
/// subscribers in the order the state changed.
#[derive(Default)]
pub(super) struct Fx {
    pub(super) events: Vec<CoreEvent>,
    pub(super) tasks: Vec<(Duration, Task)>,
}

impl Fx {
    pub(super) fn emit(&mut self, event: CoreEvent) {
        self.events.push(event);
    }

    /// Runs `task` on the scheduler thread after `delay`.
    pub(super) fn later(&mut self, delay: Duration, task: impl FnOnce(&Inner) + Send + 'static) {
        self.tasks.push((delay, Box::new(task)));
    }
}

/// Who a citation key belongs to. One namespace for entries, merge aliases and cited sources (§5.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum KeyOwner {
    Entry(EntryId),
    /// The key of an entry absorbed by a merge; resolves to the keeper.
    Alias(EntryId),
    Resource {
        entry: EntryId,
        resource: ResourceId,
    },
}

pub(super) struct FakeEntry {
    pub(super) detail: EntryDetail,
    /// Creation order; sorting ties break on `seq` descending (§4.1).
    pub(super) seq: u64,
    pub(super) trashed: bool,
    /// Outgoing links; `has_links` looks at both directions.
    pub(super) links: Vec<(EntryId, LinkKind)>,
    /// Model tags the user removed; enrichment never re-adds them.
    pub(super) blocked_tags: BTreeSet<String>,
    /// Stated work and locator (capture grammar or script), used for the attribution line and the cite key.
    pub(super) work: Option<String>,
    pub(super) locator: Option<String>,
}

impl FakeEntry {
    /// Text of the latest original version.
    pub(super) fn original(&self) -> String {
        self.detail
            .originals
            .iter()
            .max_by_key(|o| o.version)
            .map(|o| o.text.clone())
            .unwrap_or_else(|| self.detail.summary.display_text.clone())
    }

    pub(super) fn original_version(&self) -> u32 {
        self.detail
            .originals
            .iter()
            .map(|o| o.version)
            .max()
            .unwrap_or(1)
    }

    /// Lowercased text the `text` filter and search look at.
    pub(super) fn haystack(&self) -> String {
        let s = &self.detail.summary;
        let mut hay = format!("{} {} {}", s.title, s.display_text, s.cite_key);
        for o in &self.detail.originals {
            hay.push(' ');
            hay.push_str(&o.text);
        }
        for t in &s.tags {
            hay.push(' ');
            hay.push_str(&t.name);
        }
        for extra in [&s.author, &self.detail.user_source].into_iter().flatten() {
            hay.push(' ');
            hay.push_str(extra);
        }
        text::casefold(&hay)
    }

    pub(super) fn has_tag(&self, name: &str) -> bool {
        let want = normalize_tag(name);
        self.detail
            .summary
            .tags
            .iter()
            .any(|t| text::casefold(&t.name) == want)
    }

    /// Marks a user action: `updated_at` now and, when `reviewed`, out of the Inbox.
    pub(super) fn touch(&mut self, reviewed: bool) {
        self.detail.summary.updated_at = Timestamp::now();
        if reviewed {
            self.detail.summary.in_inbox = false;
        }
    }
}

/// Tag names compare case-insensitively and without a leading '#'.
pub(super) fn normalize_tag(name: &str) -> String {
    text::casefold(name.trim().trim_start_matches('#').trim())
}

pub(super) struct FakeCollection {
    pub(super) id: CollectionId,
    pub(super) name: String,
    pub(super) kind: CollectionKind,
    /// Ordered members (manual collections and folios).
    pub(super) members: Vec<EntryId>,
}

/// One step of a reply, and the pieces that come in it.
pub(super) struct Step {
    pub(super) step: WorkStep,
    pub(super) pieces: VecDeque<String>,
}

/// A reply being written.
pub(super) struct Streaming {
    pub(super) turn: TurnId,
    pub(super) generation: u64,
    /// What is left to do; the first one is being done.
    pub(super) steps: VecDeque<Step>,
    pub(super) thinking: Option<String>,
    pub(super) expected_ms: Option<u32>,
    pub(super) started: Instant,
    /// Time that was spent waiting.
    pub(super) waited: Duration,
    pub(super) waiting_since: Option<Instant>,
    pub(super) signs: u32,
    pub(super) heard: Instant,
    pub(super) told: Instant,
    pub(super) tokens: u32,
    /// There is a whole draft, which is the reply if nothing better comes.
    pub(super) drafted: bool,
    /// What it was written again as, so far.
    pub(super) again: String,
    /// `hurry_turn` was called.
    pub(super) hurried: bool,
    /// The reply breaks off in the middle.
    pub(super) breaks: bool,
    /// After the next piece nothing comes any more.
    pub(super) stalls: bool,
    /// Nothing comes until somebody does something.
    pub(super) stands_still: bool,
}

pub(super) struct FakeDialogue {
    pub(super) view: DialogueView,
    pub(super) archived: bool,
    pub(super) updated_at: Timestamp,
    pub(super) deleted_at: Option<Timestamp>,
    pub(super) streaming: Option<Streaming>,
}

/// A failed enrichment stage remembered for `retry(job)`.
pub(super) struct RetryJob {
    pub(super) job: JobId,
    pub(super) entry: EntryId,
    pub(super) stages: StageSet,
}

/// A raised question waiting for `answer_question`.
pub(super) struct OpenQuestion {
    pub(super) question: UserQuestion,
    /// Raise order (the oldest open gate question is the one a new rewrite waits on).
    pub(super) seq: u64,
    /// A lifecycle-gate question (its choices include `allow` and `deny`, cb-llm's `gate::CHOICE_ALLOW` and
    /// `CHOICE_DENY`, §7.4): rewrites wait on it, and a remembered answer sets `models.allow_evict_foreign`. Any
    /// other question only answers itself.
    pub(super) gate: bool,
}

/// A user-initiated rewrite (`refine`) waiting, as `Waiting(ForeignModel)`, for the answer to an open gate question.
pub(super) struct GatedRefine {
    pub(super) entry: EntryId,
    pub(super) style: RefineStyle,
    pub(super) model: String,
}

/// An enrichment run in progress.
pub(super) struct EnrichRun {
    pub(super) run: u64,
    pub(super) stages: StageSet,
    pub(super) style: Option<RefineStyle>,
}

pub(super) struct State {
    pub(super) settings: Arc<Settings>,
    /// What `SettingsOp::Reset` restores (the settings FakeCore started with).
    pub(super) defaults: Settings,
    pub(super) secrets: Secrets,
    pub(super) host: HostState,
    pub(super) attention: Attention,
    pub(super) draft: Option<DraftCapture>,
    pub(super) fail_captures: u32,
    pub(super) backups: super::backup::FakeBackups,
    pub(super) recovery: Arc<FakeRecovery>,

    pub(super) entries: HashMap<EntryId, FakeEntry>,
    pub(super) next_seq: u64,
    /// Lowercased key -> owner.
    pub(super) keys: HashMap<String, KeyOwner>,
    pub(super) resource_keys: HashMap<ResourceId, String>,
    pub(super) runs: HashMap<EntryId, EnrichRun>,
    /// Runs that wait for Ollama (host down); started by `retry_ollama`.
    pub(super) waiting_runs: Vec<(EntryId, StageSet)>,
    pub(super) jobs: VecDeque<RetryJob>,
    /// Generation counter shared by enrichment runs and dialogue streams.
    pub(super) next_generation: u64,

    pub(super) collections: Vec<FakeCollection>,
    pub(super) library: Library,
    /// The essays go along when they are kept elsewhere.
    pub(super) essays_move: bool,
    pub(super) ignored_words: HashMap<DocId, Vec<String>>,
    /// Readings found for a passage that an essay cites, by key.
    pub(super) readings: HashMap<String, cb_types::Resource>,
    pub(super) reading_list: Vec<cb_types::ReadingItem>,
    pub(super) books: super::books::Books,
    /// Today's note to come back to, and whether it was hidden.
    pub(super) earlier: Option<(EntryId, bool)>,
    /// The bibliography entries made for an essay so far.
    pub(super) written: HashMap<DocId, Vec<String>>,
    pub(super) session: SessionState,
    pub(super) dialogues: HashMap<DialogueId, FakeDialogue>,
    pub(super) questions: HashMap<QuestionId, OpenQuestion>,
    /// Rewrites waiting on an open gate question; its answer runs them (allow) or fails them (deny).
    pub(super) gated: Vec<GatedRefine>,

    pub(super) installed: BTreeSet<String>,
    pub(super) machine: MachineFacts,
    /// Speed of scripted dialogue deltas (one word = one token); 0 or less delivers a reply at once.
    pub(super) tokens_per_s: f32,
    pub(super) on_battery: bool,
    pub(super) lessons: super::lessons::FakeLessons,
    pub(super) gathered: Vec<super::gathered::Gathered>,
}

impl State {
    pub(super) fn new(
        entries: Vec<EntryDetail>,
        dialogues: Vec<DialogueView>,
        host: HostState,
        library: &[LibraryNodeView],
        fail_captures: u32,
        recovery: Arc<FakeRecovery>,
    ) -> Self {
        let root = library
            .first()
            .and_then(|n| n.path.parent())
            .map_or_else(|| PathBuf::from(DEFAULT_LIBRARY_ROOT), Path::to_path_buf);
        let settings = Settings {
            library_dir: root.clone(),
            ..Settings::default()
        };
        let installed = [
            Some(settings.models.primary.name.clone()),
            Some(settings.models.fast.name.clone()),
            settings.models.embedding.as_ref().map(|e| e.name.clone()),
            Some(SLOW_MODEL.to_owned()),
        ]
        .into_iter()
        .flatten()
        .collect();
        let mut state = Self {
            defaults: settings.clone(),
            settings: Arc::new(settings),
            secrets: Secrets::default(),
            host,
            attention: Attention::default(),
            draft: None,
            backups: super::backup::FakeBackups::sample(Timestamp::now()),
            fail_captures,
            recovery,
            entries: HashMap::new(),
            next_seq: 1,
            keys: HashMap::new(),
            resource_keys: HashMap::new(),
            runs: HashMap::new(),
            waiting_runs: Vec::new(),
            jobs: VecDeque::new(),
            next_generation: 1,
            collections: Vec::new(),
            library: Library::new(root, library),
            essays_move: false,
            ignored_words: HashMap::new(),
            readings: HashMap::new(),
            reading_list: Vec::new(),
            books: super::books::Books::default(),
            earlier: None,
            written: HashMap::new(),
            session: SessionState::default(),
            dialogues: HashMap::new(),
            questions: HashMap::new(),
            gated: Vec::new(),
            installed,
            machine: MachineFacts::default(),
            tokens_per_s: 40.0,
            on_battery: false,
            lessons: Default::default(),
            gathered: Vec::new(),
        };
        for detail in entries {
            state.ingest_entry(detail);
        }
        state.link_placed_docs();
        for view in dialogues {
            let updated_at = view
                .turns
                .iter()
                .map(|t| t.created_at)
                .max()
                .unwrap_or_else(Timestamp::now);
            state.dialogues.insert(
                view.id,
                FakeDialogue {
                    view,
                    archived: false,
                    updated_at,
                    deleted_at: None,
                    streaming: None,
                },
            );
        }
        state
    }

    pub(super) fn generation(&mut self) -> u64 {
        self.next_generation += 1;
        self.next_generation
    }

    /// True when Ollama answers (External or Owned).
    pub(super) fn host_up(&self) -> bool {
        matches!(
            self.host,
            HostState::External { .. } | HostState::Owned { .. }
        )
    }

    pub(super) fn entry(&self, id: EntryId) -> Result<&FakeEntry, CoreError> {
        self.entries.get(&id).ok_or_else(|| not_found("note"))
    }

    pub(super) fn entry_mut(&mut self, id: EntryId) -> Result<&mut FakeEntry, CoreError> {
        self.entries.get_mut(&id).ok_or_else(|| not_found("note"))
    }
}

/// "Not found" for something that no longer exists.
pub(super) fn not_found(what: &str) -> CoreError {
    CoreError::new("Not found", format!("That {what} no longer exists."), false)
}

/// A request the core refuses (nothing changed).
pub(super) fn refused(title: &str, detail: impl Into<String>) -> CoreError {
    CoreError::new(title, detail, false)
}

/// The error for model work while Ollama is not answering.
pub(super) fn ollama_down() -> CoreError {
    CoreError::new(
        "Ollama isn't running",
        "Start Ollama, or keep writing; this will wait until it answers.",
        true,
    )
}
