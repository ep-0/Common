# The public API of the crates

Written by `cargo xtask contracts --write`; do not edit the listings by hand. `cargo xtask check-contracts` says when the code and
this file differ. Changing a public item is allowed: change it, its callers and (for `cb-api`) the fake core, then write this file
again. It is here so that a change to what other crates use shows up in a review. What each crate is for is in
[`PROJECT.md`](PROJECT.md), section 5.

---

---

## cb-api

```rust
pub trait CoreApi: Send + Sync + 'static {
    fn add_lessons(&self, text: String, update: Option<CourseId>) -> Pending<CourseId>;
    fn add_to_collection(&self, c: CollectionId, e: EntryId) -> Pending<()>;
    fn answer_question(&self, id: QuestionId, choice: String, remember: bool) -> Pending<()>;
    fn back_up_now(&self) -> Pending<()>;
    fn backups(&self) -> Pending<Backups>;
    fn begin_lesson_essay(&self, at: LessonRef, title: String) -> Pending<DocId>;
    fn beside(&self, doc: DocId) -> Pending<Vec<cb_types::Beside>>;
    fn bibliography(&self, doc: DocId, text: String) -> Pending<Bibliography>;
    fn book(&self, id: cb_types::BookId) -> Pending<cb_types::BookFile>;
    fn book_marks(&self, id: cb_types::BookId) -> Pending<Vec<cb_types::BookMark>>;
    fn books(&self) -> Pending<Vec<cb_types::BookFile>>;
    fn bring_in_notes(&self, folder: PathBuf) -> Pending<BroughtIn>;
    fn calibrate(&self) -> Pending<CalibrationResult>;
    fn cancel_enrich(&self, id: EntryId) -> Pending<()>;
    fn capture(&self, c: Capture) -> Pending<EntrySummary>;
    fn check_lessons(&self, from: LessonsFrom) -> Pending<LessonsCheck>;
    fn cite_book(&self, id: cb_types::BookId, place: String, before: Vec<String>) -> Pending<String>;
    fn cite_reading(&self, reading: Resource, before: Vec<String>) -> Pending<String>;
    fn cited_book(&self, key: String) -> Pending<Option<cb_types::BookId>>;
    fn close_doc(&self, doc: DocId, unsaved: Option<String>, title: Option<String>) -> Pending<()>;
    fn collections(&self) -> Pending<Vec<CollectionView>>;
    fn complete_titles(&self, prefix: String, limit: u32) -> Pending<Vec<(EntryId, String)>>;
    fn continue_reply(&self, id: DialogueId) -> Pending<TurnId>;
    fn course(&self, id: CourseId) -> Pending<CourseView>;
    fn courses(&self) -> Pending<Vec<CourseSummary>>;
    fn create_collection(&self, name: String, kind: CollectionKind) -> Pending<CollectionView>;
    fn create_folder(&self, parent: PathBuf, name: String) -> Pending<PathBuf>;
    fn critique_passage(&self, passage: String, base_offset: usize, focus: Option<CritiqueIssue>, job: JobId) -> Pending<Vec<CritiqueComment>>;
    fn cuttings(&self, doc: DocId) -> Pending<Vec<cb_types::Cutting>>;
    fn delete_beside(&self, id: cb_types::BesideId) -> Pending<()>;
    fn delete_book_mark(&self, id: cb_types::BookMarkId) -> Pending<()>;
    fn delete_cutting(&self, id: cb_types::CuttingId) -> Pending<()>;
    fn delete_dialogue(&self, id: DialogueId) -> Pending<()>;
    fn delete_entry(&self, id: EntryId, mode: DeleteMode) -> Pending<()>;
    fn delete_for_good(&self, what: Vec<TrashRef>) -> Pending<u32>;
    fn deleted_dialogues(&self) -> Pending<Vec<TrashedDialogue>>;
    fn dialogue(&self, id: DialogueId) -> Pending<DialogueView>;
    fn dialogue_control(&self, id: DialogueId, c: DialogueControl) -> Pending<()>;
    fn discuss_idea(&self, at: LessonRef, again: bool) -> Pending<DialogueView>;
    fn discuss_point(&self, s: StartDialogue, point: String) -> Pending<DialogueView>;
    fn draft_in(&self, draft: DocId, dir: PathBuf) -> Pending<()>;
    fn earlier_note(&self, another: bool) -> Pending<Option<cb_types::EarlierNote>>;
    fn edit_and_resend(&self, id: DialogueId, turn: TurnId, text: String, o: TurnOptions) -> Pending<TurnId>;
    fn edit_original(&self, id: EntryId, text: String) -> Pending<u32>;
    fn emergency_stop(&self);
    fn enrich(&self, id: EntryId, stages: StageSet, force: bool) -> Pending<()>;
    fn entry_detail(&self, id: EntryId) -> Pending<Option<EntryDetail>>;
    fn essays_folder(&self) -> Pending<cb_types::EssaysFolder>;
    fn expected_times(&self) -> Pending<Vec<(Depth, u32)>>;
    fn export_doc(&self, doc: DocId, text: String, fmt: ExportFormat, dest: PathBuf) -> Pending<PathBuf>;
    fn facets(&self, q: EntryQuery) -> Pending<Facets>;
    fn find_book(&self, id: cb_types::BookId, path: PathBuf) -> Pending<cb_types::BookFile>;
    fn find_sources_for_text(&self, text: String) -> StreamHandle<Vec<RankedResource>>;
    fn folder_contents(&self, dir: PathBuf) -> Pending<FolderContents>;
    fn folio(&self, doc: DocId) -> Pending<Folio>;
    fn forget_recent(&self, doc: DocId) -> Pending<()>;
    fn format_insert(&self, target: InsertTarget, format: InsertFormat, style: CiteStyle) -> Pending<InsertPayload>;
    fn gather_for(&self, question: EntryId) -> Pending<Vec<EntrySummary>>;
    fn gathered(&self, question: EntryId) -> Pending<Vec<EntrySummary>>;
    fn harvest(&self, id: DialogueId, job: JobId) -> Pending<HarvestResult>;
    fn hide_earlier_note(&self) -> Pending<()>;
    fn hurry_turn(&self, id: DialogueId) -> Pending<()>;
    fn ignore_word(&self, doc: DocId, word: String) -> Pending<()>;
    fn ignored_words(&self, doc: DocId) -> Pending<Vec<String>>;
    fn insert_cited(&self, target: InsertTarget, format: InsertFormat, before: Vec<String>) -> Pending<InsertPayload>;
    fn keep_beside(&self, it: cb_types::Beside) -> Pending<()>;
    fn keep_book_mark(&self, mark: cb_types::BookMark) -> Pending<()>;
    fn keep_essays_in(&self, folder: PathBuf, move_them: bool) -> Pending<cb_types::EssaysFolder>;
    fn leave_book(&self, id: cb_types::BookId, page: u32, place: f32, zoom: f32) -> Pending<()>;
    fn leave_off(&self, at: LessonRef) -> Pending<()>;
    fn leave_out(&self, question: EntryId, entry: EntryId, out: bool) -> Pending<()>;
    fn lesson_of(&self, what: WorkRef) -> Pending<Option<LessonPlace>>;
    fn lesson_say(&self, id: DialogueId, say: LessonSay) -> Pending<DialogueView>;
    fn lessons_before(&self, id: CourseId) -> Pending<()>;
    fn library_tree(&self) -> Pending<Vec<LibraryNodeView>>;
    fn list_dialogues(&self, q: DialogueQuery) -> Pending<Page<DialogueSummary>>;
    fn load_draft(&self) -> Pending<Option<DraftCapture>>;
    fn mark_seen(&self, id: EntryId);
    fn model_inventory(&self) -> Pending<Vec<ModelStatus>>;
    fn move_path(&self, from: PathBuf, to_dir: PathBuf) -> Pending<PathBuf>;
    fn name_after_text(&self, doc: DocId, title: String) -> Pending<()>;
    fn name_book(&self, id: cb_types::BookId, title: Option<String>, author: Option<String>) -> Pending<()>;
    fn new_doc(&self, dir: Option<PathBuf>, title: String) -> Pending<OpenedDoc>;
    fn open_book(&self, path: PathBuf) -> Pending<cb_types::BookFile>;
    fn open_doc(&self, path: PathBuf) -> Pending<OpenedDoc>;
    fn open_essay(&self, doc: DocId) -> Pending<OpenedDoc>;
    fn open_in_mode(&self, id: DialogueId, mode: DialogueMode, o: TurnOptions) -> Pending<DialogueView>;
    fn patch_entry(&self, id: EntryId, p: EntryPatch) -> Pending<EntrySummary>;
    fn prewarm(&self, role: ModelRole);
    fn print_doc(&self, doc: DocId, text: String) -> Pending<PathBuf>;
    fn pull_model(&self, name: String) -> StreamHandle<PullProgressView>;
    fn put_aside(&self, doc: DocId, text: String) -> Pending<cb_types::Cutting>;
    fn put_on_reading_list(&self, item: cb_types::ReadingItem) -> Pending<ResourceId>;
    fn put_to(&self, question: EntryId, entry: EntryId) -> Pending<()>;
    fn query_entries(&self, q: EntryQuery) -> Pending<Page<EntrySummary>>;
    fn reading_list(&self) -> Pending<Vec<cb_types::ReadingItem>>;
    fn recent_docs(&self, limit: u32) -> Pending<Vec<RecentDoc>>;
    fn record_insertion(&self, doc: DocId, payload: InsertPayload) -> Pending<()>;
    fn recovery(&self) -> Arc<dyn RecoveryRegistry>;
    fn recovery_items(&self) -> Pending<Vec<RecoveryItem>>;
    fn refine(&self, id: EntryId, style: RefineStyle) -> Pending<()>;
    fn regenerate(&self, id: DialogueId, o: TurnOptions) -> Pending<TurnId>;
    fn remove_collection(&self, c: CollectionId) -> Pending<()>;
    fn remove_from_collection(&self, c: CollectionId, e: EntryId) -> Pending<()>;
    fn remove_from_reading_list(&self, id: ResourceId) -> Pending<()>;
    fn remove_lessons(&self, id: CourseId) -> Pending<()>;
    fn rename_collection(&self, c: CollectionId, name: String) -> Pending<()>;
    fn rename_path(&self, from: PathBuf, to_name: String) -> Pending<PathBuf>;
    fn reorder_collection(&self, c: CollectionId, e: EntryId, after: Option<EntryId>) -> Pending<()>;
    fn resolve_cite_key(&self, key: String) -> Pending<Option<CiteTargetView>>;
    fn resolve_duplicate(&self, id: EntryId, other: EntryId, merge: bool) -> Pending<()>;
    fn resolve_recovery(&self, doc: DocId, choice: RecoveryChoice) -> Pending<Option<String>>;
    fn restore_at_next_start(&self, backup: Option<String>) -> Pending<()>;
    fn restore_beside(&self, id: cb_types::BesideId) -> Pending<()>;
    fn restore_book_mark(&self, id: cb_types::BookMarkId) -> Pending<()>;
    fn restore_cutting(&self, id: cb_types::CuttingId) -> Pending<()>;
    fn restore_dialogue(&self, id: DialogueId) -> Pending<()>;
    fn restore_from_trash(&self, what: TrashRef) -> Pending<()>;
    fn retry(&self, job: JobId) -> Pending<()>;
    fn retry_ollama(&self) -> Pending<()>;
    fn save_doc(&self, doc: DocId, text: String, reason: SaveReason) -> Pending<SavedDoc>;
    fn save_doc_as(&self, doc: DocId, text: String, dest: PathBuf) -> Pending<SavedDoc>;
    fn save_draft(&self, d: Option<DraftCapture>) -> Pending<()>;
    fn save_insights(&self, id: DialogueId, picks: Vec<InsightCandidate>) -> Pending<Vec<EntryId>>;
    fn save_lessons_copy(&self, id: CourseId, dest: PathBuf) -> Pending<()>;
    fn save_new_doc(&self, draft: DocId, text: String, reason: SaveReason) -> Pending<SavedDoc>;
    fn save_session(&self, session: SessionState) -> Pending<()>;
    fn search_everything(&self, q: String, limit: u32) -> Pending<Vec<SearchHit>>;
    fn secrets_status(&self) -> Pending<SecretsStatus>;
    fn send_turn(&self, id: DialogueId, text: String, o: TurnOptions) -> Pending<TurnId>;
    fn session(&self) -> Pending<SessionState>;
    fn set_attention(&self, a: Attention);
    fn set_headline(&self, id: EntryId, pref: HeadlinePref) -> Pending<()>;
    fn set_resource_state(&self, entry: EntryId, res: ResourceId, s: SuggestionState) -> Pending<()>;
    fn set_where_stopped(&self, doc: DocId, note: Option<String>) -> Pending<()>;
    fn settings(&self) -> Pending<Settings>;
    fn shelf(&self) -> Pending<Shelf>;
    fn shutdown(&self, budget: Duration) -> Pending<ShutdownReport>;
    fn snapshot_now(&self, doc: DocId, text: String) -> Pending<SnapshotMeta>;
    fn snapshot_text(&self, doc: DocId, id: i64) -> Pending<String>;
    fn snapshots(&self, doc: DocId) -> Pending<Vec<SnapshotMeta>>;
    fn spell_config(&self) -> Pending<SpellConfig>;
    fn start_dialogue(&self, s: StartDialogue) -> Pending<DialogueView>;
    fn stop_turn(&self, id: DialogueId) -> Pending<()>;
    fn subscribe(&self) -> StreamHandle<CoreEvent>;
    fn suggest_for_passage(&self, doc: Option<DocId>, passage: String) -> Pending<Vec<Suggestion>>;
    fn system_status(&self) -> Pending<SystemStatus>;
    fn text_in_file(&self, doc: DocId) -> Pending<cb_types::FileText>;
    fn took_text(&self, doc: DocId, text: String, before: String) -> Pending<()>;
    fn trash(&self) -> Pending<Vec<TrashItem>>;
    fn trash_path(&self, path: PathBuf) -> Pending<PathBuf>;
    fn update_secrets(&self, p: SecretsPatch) -> Pending<SecretsStatus>;
    fn update_settings(&self, edit: SettingsEdit) -> Pending<Arc<Settings>>;
    fn where_stopped(&self, doc: DocId) -> Pending<Option<String>>;
    fn written_before(&self, doc: Option<DocId>, passage: String) -> Pending<Vec<cb_types::EarlierPassage>>;
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoreError { pub title: String, pub detail: String, pub retryable: bool }
impl CoreError {
    pub const BUSY_TITLE: &'static str;
    pub const CHANGED_ELSEWHERE_TITLE: &'static str;
    pub const CORE_STOPPED_TITLE: &'static str;
    pub const INTERNAL_TITLE: &'static str;
    pub const NAME_TAKEN_TITLE: &'static str;
    pub fn busy() -> Self;
    pub fn changed_elsewhere() -> Self;
    pub fn core_stopped() -> Self;
    pub fn internal(detail: impl Into<String>) -> Self;
    pub fn is_busy(&self) -> bool;
    pub fn is_changed_elsewhere(&self) -> bool;
    pub fn is_name_taken(&self) -> bool;
    pub fn name_taken(folder: &str, place: Option<&str>) -> Self;
    pub fn new(title: impl Into<String>, detail: impl Into<String>, retryable: bool) -> Self;
}
impl fmt::Display for CoreError {}
impl std::error::Error for CoreError {}
pub struct Pending<T> { .. }
impl<T> Pending<T> {
    pub fn channel() -> (Resolver<T>, Pending<T>);
    pub fn ready(r: Result<T, CoreError>) -> Self;
}
impl<T> FusedFuture for Pending<T> {}
impl<T> Future for Pending<T> {
    type Output = Result<T, CoreError>;
}
impl<T> fmt::Debug for Pending<T> {}
pub trait RecoveryRegistry: Send + Sync {
    fn flush_all_sync(&self) -> usize;
    fn moved(&self, doc: DocId, to: PathBuf);
    fn saved(&self, doc: DocId, revision: u64);
    fn update(&self, doc: DocId, path: PathBuf, text: Arc<str>, revision: u64);
}
pub struct Resolver<T> { .. }
impl<T> Resolver<T> {
    pub async fn canceled(&mut self);
    pub fn is_canceled(&self) -> bool;
    pub fn resolve(self, r: Result<T, CoreError>);
}
impl<T> fmt::Debug for Resolver<T> {}
pub struct StreamHandle<T> { .. }
impl<T> StreamHandle<T> {
    pub async fn next(&self) -> Option<T>;
    pub fn cancel(&self);
    pub fn new(rx: async_channel::Receiver<T>, cancel: Arc<dyn Fn() + Send + Sync>) -> Self;
    pub fn try_next(&self) -> Option<T>;
}
impl<T> Drop for StreamHandle<T> {}
impl<T> fmt::Debug for StreamHandle<T> {}
#[cfg(feature = "conformance")]
pub mod conformance {
    pub async fn run_all(api: Arc<dyn CoreApi>) -> Vec<(&'static str, Result<(), String>)>;
    pub async fn run_folders(api: Arc<dyn CoreApi>) -> Vec<(&'static str, Result<(), String>)>;
    pub async fn run_lessons(api: Arc<dyn CoreApi>) -> Vec<(&'static str, Result<(), String>)>;
}
#[cfg(feature = "fake")]
pub mod fake {
    #[derive(Clone, Debug)]
    pub struct FakeScript {
        pub entries: Vec<EntryDetail>,
        pub dialogues: Vec<DialogueView>,
        pub tokens_per_s: f32,
        pub fail_rate: f32,
        pub host: HostState,
        pub latency: Duration,
        pub library: Vec<LibraryNodeView>,
        pub questions: Vec<UserQuestion>,
        pub fail_captures: u32,
        pub on_battery: bool,
        pub no_models: bool,
    }
    pub fn sample_script() -> FakeScript;
    pub fn start(script: FakeScript) -> Arc<dyn CoreApi>;
}
pub mod guard {
    pub const CAUGHT_UPSTREAM: &[&str];
    pub async fn guarded<F: Future>(f: F) -> Result<F::Output, String>;
    pub fn guarded_call<R>(f: impl FnOnce() -> R) -> Result<R, String>;
    pub fn in_guarded_scope() -> bool;
    pub fn is_fatal(location_file: &str) -> bool;
    pub fn is_main_thread() -> bool;
    pub fn register_main_thread();
}
```

---

## cb-core

```rust
pub use cb_ollama_host::KillSwitch;
pub use cb_ollama_host::pc_state;
pub use cb_store::StoreError;
pub fn adopt_previous(new: &AppDirs, previous: &[AppDirs]) -> Adopted;
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Adopted {
    Nothing,
    BroughtOver { from: PathBuf, notes: u64 },
    OldAppRunning,
    Failed { previous: Box<AppDirs>, reason: String },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AtStart { Nothing, Done(Restored), Failed(String) }
pub struct CoreConfig {
    pub dirs: AppDirs,
    pub settings: Settings,
    pub secrets: Secrets,
    pub worker_threads: usize,
    pub kill: KillSwitch,
    pub recovery: Arc<dyn RecoveryRegistry>,
    pub env_ollama_host: Option<String>,
}
impl CoreConfig { pub const DEFAULT_WORKER_THREADS: usize; }
pub struct CoreHandle { .. }
impl CoreHandle {
    pub fn api(&self) -> Arc<dyn CoreApi>;
    pub fn release_runtime(mut self, budget: Duration);
}
impl Drop for CoreHandle {}
pub fn crash_marker_path(dirs: &AppDirs) -> PathBuf;
pub fn install_panic_hook(kill: KillSwitch, recovery: Arc<dyn RecoveryRegistry>, crash_marker: PathBuf);
pub fn new_recovery_registry(dirs: &AppDirs) -> Arc<dyn RecoveryRegistry>;
pub fn newest_good_backup(dirs: &AppDirs) -> Option<BackupView>;
pub fn restore_backup(dirs: &AppDirs, library: &Path, id: &str) -> Result<Restored, String>;
pub fn restore_if_asked(dirs: &AppDirs, library: &Path) -> AtStart;
pub fn start(cfg: CoreConfig) -> Result<CoreHandle, StartError>;
pub fn start_considerate(cfg: CoreConfig) -> Result<CoreHandle, StartError>;
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum StartError {
    Database { error: StoreError },
    Essays { folder: std::path::PathBuf, error: String },
    Other(CoreError),
}
pub fn with_standard_folder(settings: &Settings, dirs: &cb_settings::AppDirs) -> Settings;
```

---

## cb-dialogue

```rust
pub fn advance_phase(spec: &ModeSpec, state: &mut ModeState, chosen_move: Option<&str>);
pub fn assemble(stored_system: &str, turns: &[StoredTurn], new_user_text: &str, guide: &str, budget: &ContextBudget, est: &dyn Fn(&str) -> u32) -> Result<PromptPlan, LlmError>;
pub trait BookContext: Send + Sync {
    fn context_block(&self, seed: &Seed) -> BoxFuture<'static, Option<String>>;
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContextBudget {
    pub num_ctx: u32,
    pub reserve_output: u32,
    pub max_seed: u32,
    pub max_context_block: u32,
    pub max_record: u32,
    pub min_verbatim_turns: u32,
    pub margin: f32,
    pub fold_trigger: f32,
}
impl ContextBudget {
    pub fn new(num_ctx: u32, think: bool) -> Self;
    pub fn room(&self) -> u32;
}
impl Default for ContextBudget {}
#[derive(Clone)]
pub struct DialogueEngine { .. }
impl DialogueEngine {
    pub async fn continue_reply(&self, id: DialogueId) -> Result<TurnId, DialogueError>;
    pub async fn control(&self, id: DialogueId, c: DialogueControl) -> Result<(), DialogueError>;
    pub async fn critique(&self, passage: String, base: usize, focus: Option<CritiqueIssue>, job: JobId) -> Result<Vec<CritiqueComment>, DialogueError>;
    pub async fn delete(&self, id: DialogueId) -> Result<(), DialogueError>;
    pub async fn edit_and_resend(&self, id: DialogueId, turn: TurnId, text: String, opts: TurnOptions) -> Result<TurnId, DialogueError>;
    pub async fn expected_times(&self) -> Vec<(Depth, u32)>;
    pub async fn harvest(&self, id: DialogueId, job: JobId) -> Result<HarvestResult, DialogueError>;
    pub async fn lesson_say(&self, id: DialogueId, say: LessonSay) -> Result<DialogueView, DialogueError>;
    pub async fn open_in_mode(&self, id: DialogueId, mode: DialogueMode, opts: TurnOptions) -> Result<DialogueView, DialogueError>;
    pub async fn regenerate(&self, id: DialogueId, opts: TurnOptions) -> Result<TurnId, DialogueError>;
    pub async fn restore(&self, id: DialogueId) -> Result<(), DialogueError>;
    pub async fn save_insights(&self, id: DialogueId, picks: Vec<InsightCandidate>) -> Result<Vec<EntryId>, DialogueError>;
    pub async fn send(&self, id: DialogueId, text: String, opts: TurnOptions) -> Result<TurnId, DialogueError>;
    pub async fn start(&self, s: StartDialogue) -> Result<DialogueView, DialogueError>;
    pub async fn start_from_point(&self, s: StartDialogue, point: String) -> Result<DialogueView, DialogueError>;
    pub async fn view(&self, id: DialogueId) -> Result<DialogueView, DialogueError>;
    pub fn hurry(&self, id: DialogueId);
    pub fn new(store: Store, sched: Scheduler, events: Arc<dyn EventSink>, settings: tokio::sync::watch::Receiver<Settings>, book: Arc<dyn BookContext>) -> Self;
    pub fn stop(&self, id: DialogueId);
}
#[derive(Debug, Clone, thiserror::Error)]
pub enum DialogueError {
    Busy { dialogue: DialogueId, turn: TurnId },
    NotFound(DialogueId),
    TurnNotFound(TurnId),
    NotEditable(String),
    ModelUnavailable(String),
    ContextOverflow { estimated: u32, limit: u32 },
    AwaitingAnswer(QuestionId),
    Llm(#[from] LlmError),
    Store(#[from] StoreError),
    Cancelled,
}
pub fn lint_reply(spec: &ModeSpec, state: &mut ModeState, reply: &str) -> Vec<String>;
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModeState {
    pub mode: DialogueMode,
    pub phase_ix: usize,
    pub user_turns_in_phase: u32,
    pub turn: u32,
    pub moves_used: Vec<String>,
    pub card: BTreeMap<String, String>,
    pub challenge: Challenge,
    pub pending_mode_switch: bool,
    pub lints_for_next: Vec<String>,
}
impl ModeState { pub fn new(mode: DialogueMode, challenge: Challenge) -> Self; }
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MovePlan {
    pub move_id: Option<&'static str>,
    pub extra: Vec<String>,
    pub max_words: u32,
}
pub fn plan_move(spec: &ModeSpec, state: &ModeState, last_user: &str, chosen: Option<&str>, length: LengthHint) -> MovePlan;
#[derive(Clone, Debug, PartialEq)]
pub struct PromptPlan {
    pub system: String,
    pub history: Vec<ChatMessage>,
    pub new_user: ChatMessage,
    pub estimate: u32,
    pub report: ContextReport,
    pub needs_fold: Option<Range<u32>>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredTurn {
    pub n: u32,
    pub role: TurnRole,
    pub sent_content: String,
    pub status: TurnStatus,
    pub folded: bool,
}
```

---

## cb-docs

```rust
pub fn content_hash(bytes: &[u8]) -> u64;
pub fn detect_format(bytes: &[u8]) -> TextFormat;
pub const DOC_EXTENSIONS: [&str; 3];
pub fn encode(text: &str, f: TextFormat) -> Vec<u8>;
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ExportError { Io(String), Docx(String), Render(String) }
impl From<io::Error> for ExportError {}
pub fn in_use(e: &io::Error) -> bool;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Library { .. }
impl Library {
    pub fn contents(&self, dir: &Path) -> io::Result<FolderContents>;
    pub fn create(&self, dir: &Path, title: &str) -> io::Result<PathBuf>;
    pub fn create_dir(&self, parent: &Path, name: &str) -> io::Result<PathBuf>;
    pub fn delete_for_good(&self, p: &Path) -> io::Result<()>;
    pub fn holds(&self, p: &Path) -> bool;
    pub fn in_trash(&self, p: &Path) -> bool;
    pub fn is_in_the_cloud(&self, p: &Path) -> bool;
    pub fn list(&self) -> io::Result<Vec<LibraryNode>>;
    pub fn list_all(&self) -> io::Result<Vec<LibraryNode>>;
    pub fn move_to(&self, from: &Path, to_dir: &Path) -> io::Result<PathBuf>;
    pub fn open(root: PathBuf) -> io::Result<Self>;
    pub fn put_back(&self, from: &Path, was: &Path) -> io::Result<PathBuf>;
    pub fn read(&self, p: &Path) -> io::Result<ReadText>;
    pub fn relocate(&self, to: &Library, mut moved: impl FnMut(&Path, &Path)) -> io::Result<u32>;
    pub fn remake_folder_of(&self, file: &Path) -> io::Result<()>;
    pub fn rename(&self, from: &Path, to_name: &str) -> io::Result<PathBuf>;
    pub fn retitle(&self, from: &Path, title: &str) -> io::Result<PathBuf>;
    pub fn root(&self) -> &Path;
    pub fn trash(&self, p: &Path) -> io::Result<PathBuf>;
    pub fn trashed(&self) -> io::Result<Vec<PathBuf>>;
    pub fn write_atomic(&self, p: &Path, text: &str) -> io::Result<()>;
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryNode {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    pub cloud_only: bool,
    pub unread: bool,
    pub only_other_files: bool,
    pub modified: Option<Timestamp>,
    pub bytes: u64,
    pub children: Vec<LibraryNode>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadText { pub text: String, pub format: TextFormat, pub lossy: bool }
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveryJournal { .. }
impl RecoveryJournal {
    pub fn clear(&self, doc: DocId) -> io::Result<()>;
    pub fn dir(&self) -> &Path;
    pub fn moved(&self, doc: DocId, to: &Path) -> io::Result<()>;
    pub fn open(dir: PathBuf) -> io::Result<Self>;
    pub fn pending(&self) -> io::Result<Vec<RecoveryItem>>;
    pub fn read(&self, doc: DocId) -> io::Result<Option<String>>;
    pub fn write(&self, doc: DocId, path: &Path, text: &str) -> io::Result<()>;
    pub fn write_with(&self, doc: DocId, path: &Path, text: &str, retry: fsx::Retry) -> io::Result<()>;
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct TextFormat { pub bom: bool, pub crlf: bool }
pub const TRASH_DIR: &str;
pub mod cite {
    #[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
    pub struct BibItem {
        pub key: String,
        pub authors: Vec<String>,
        pub year: Option<i32>,
        pub title: String,
        pub venue: Option<String>,
        pub url: Option<String>,
        pub doi: Option<String>,
    }
    pub fn bibliography(items: &[BibItem], style: CiteStyle) -> String;
    pub fn inline(item: &BibItem, style: CiteStyle, locator: Option<&str>) -> String;
    pub fn note(s: &Source, style: CiteStyle, short: bool) -> String;
    pub fn quote_block(quote: &str, attribution: Option<&str>) -> String;
    pub fn quote_text(d: &EntryDetail) -> String;
    pub fn same_work(a: &BibItem, b: &BibItem) -> bool;
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct Source { pub work: BibItem, pub locator: Option<String> }
    impl Source {
        pub fn of_entry(d: &EntryDetail) -> Option<Source>;
        pub fn of_reading(key: &str, r: &Resource) -> Source;
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Work { pub text: String, pub known_by: Vec<String> }
    pub fn works(items: &[BibItem], style: CiteStyle) -> Vec<Work>;
}
pub mod export {
    pub fn docx(md: &str, bib: &[BibItem], style: CiteStyle) -> Result<Vec<u8>, ExportError>;
    pub fn html(md: &str, bib: &[BibItem], style: CiteStyle) -> String;
    pub fn html_page(md: &str, bib: &[BibItem], style: CiteStyle, title: &str) -> String;
    pub fn markdown_with_bib(md: &str, bib: &[BibItem], style: CiteStyle) -> String;
    pub fn pdf_html(md: &str, bib: &[BibItem], style: CiteStyle, title: &str) -> String;
    pub fn print_html(md: &str, bib: &[BibItem], style: CiteStyle, title: &str) -> String;
    pub fn with_title<'a>(md: &'a str, title: &str) -> Cow<'a, str>;
}
```

---

## cb-enrich

```rust
pub use cb_types::EventSink;
pub use cb_types::StageSet;
pub struct EnrichDeps {
    pub store: Store,
    pub sched: Scheduler,
    pub hub: ScholarHub,
    pub semantic: Option<SemanticIndex>,
    pub settings: tokio::sync::watch::Receiver<Settings>,
    pub events: Arc<dyn EventSink>,
}
#[derive(Clone)]
pub struct Enricher { .. }
impl Enricher {
    pub async fn relate(&self, all: bool) -> Result<u32, EnrichError>;
    pub async fn resume_offline(&self) -> Result<u32, EnrichError>;
    pub async fn resume_pending(&self) -> Result<u32, EnrichError>;
    pub async fn what_bears(&self, id: EntryId, question: &str, notes: &[String]) -> Result<Option<Vec<u8>>, LlmError>;
    pub fn cancel(&self, entry: EntryId);
    pub fn find_sources_for_text(&self, text: String) -> JobId;
    pub fn hold(&self, why: Option<WaitReason>);
    pub fn new(deps: EnrichDeps) -> Self;
    pub fn on_captured(&self, entry: EntryId, priority: Priority);
    pub fn pause(&self, paused: bool);
    pub fn refine(&self, entry: EntryId, style: RefineStyle);
    pub fn rerun(&self, entry: EntryId, stages: StageSet, force: bool);
}
#[derive(Debug, Clone, thiserror::Error)]
pub enum EnrichError {
    NotFound(EntryId),
    Store(#[from] StoreError),
    Llm(#[from] LlmError),
    Cancelled,
    ShuttingDown,
}
```

---

## cb-epub

```rust
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block { pub kind: Kind, pub spans: Vec<Span> }
impl Block { pub fn text(&self) -> String; }
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Book {
    pub title: Option<String>,
    pub author: Option<String>,
    pub chapters: Vec<Chapter>,
    pub contents: Vec<Entry>,
    ..,
}
impl Book { pub fn place_name(&self, chapter: usize, block: usize) -> String; }
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chapter { pub name: Option<String>, pub blocks: Vec<Block>, .. }
pub fn cited(name: &str) -> Option<String>;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry { pub depth: u8, pub name: String, pub chapter: usize, pub block: usize }
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EpubError { NotFound, Locked, Damaged(String) }
impl std::error::Error for EpubError {}
impl std::fmt::Display for EpubError {}
pub fn from_bytes(bytes: &[u8]) -> Result<Book, EpubError>;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind { Heading(u8), Paragraph, Quote }
pub const MOST_CHAPTERS: usize;
pub const MOST_LINES: usize;
pub const MOST_PART: u64;
pub fn open(path: &Path) -> Result<Book, EpubError>;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span { pub text: String, pub italic: bool }
pub mod made {
    pub fn bomb() -> Vec<u8>;
    pub fn broken() -> Vec<u8>;
    pub const CAVE: &str;
    pub fn collected() -> Vec<u8>;
    pub fn deep_contents(deep: usize, ncx: bool) -> Vec<u8>;
    pub fn dialogues() -> Vec<u8>;
    pub fn ethics() -> Vec<u8>;
    pub const EVERY_ART: &str;
    pub fn laughter() -> Vec<u8>;
    pub fn lines_in_links(count: usize, ncx: bool) -> Vec<u8>;
    pub fn locked() -> Vec<u8>;
    pub fn long_spine(files: usize, times: usize, missing: usize, others: usize) -> Vec<u8>;
    pub const LONGEST_OF_HIS_WORKS: &str;
    pub fn nested() -> Vec<u8>;
    pub fn novel() -> Vec<u8>;
    pub const PIRAEUS: &str;
    pub fn republic() -> Vec<u8>;
    pub const SOME_END: &str;
    pub const TRUTH: &str;
    pub fn wonderland() -> Vec<u8>;
}
```

---

## cb-faithful

```rust
pub fn align_verbatim(haystack: &str, needle: &str) -> Option<(Range<usize>, f32)>;
pub fn change_ratio(original: &str, rewrite: &str) -> f32;
pub fn check(original: &str, rewrite: &str, protected: &[String], style: RefineStyle, lang: &str, opts: &FaithOptions, cosine: Option<f32>) -> FaithReport;
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FaithOptions {
    pub min_retention: f32,
    pub max_novelty: f32,
    pub min_cosine: f32,
    pub borderline_margin: f32,
}
impl FaithOptions { pub fn for_style(style: RefineStyle) -> Self; }
impl Default for FaithOptions {}
pub fn fuzzy_contains(haystack: &str, name: &str, min: f32) -> bool;
pub fn hedges(text: &str, lang: &str) -> Vec<String>;
pub fn is_borderline(r: &FaithReport, opts: &FaithOptions) -> bool;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Lexicon {
    pub negations: &'static [&'static str],
    pub hedges: &'static [&'static str],
    pub contractions: &'static [(&'static str, &'static str)],
}
pub fn lexicon(lang: &str) -> &'static Lexicon;
pub fn merge_verifier(report: &mut FaithReport, dropped: Vec<String>, added: Vec<String>, certainty_changed: bool, verdict: VerifierVerdict);
pub fn negations(text: &str, lang: &str) -> u32;
pub fn protected_terms(original: &str, entities: &[Entity], lang: &str) -> Vec<String>;
pub fn status_of(report: &FaithReport) -> RefinementStatus;
```

---

## cb-llm

```rust
pub use cb_types::CoResidencyReport;
pub trait Asker: Send + Sync {
    fn ask(&self, q: UserQuestion) -> BoxFuture<'static, Option<(String, bool)>>;
}
pub fn build_chat(profile: &ModelProfile, msgs: &[ChatMessage], think: Think, s: &Sampling, format: Option<serde_json::Value>) -> ChatRequest;
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum DoneReasonT { Stop, Length, Other(String) }
pub fn effective_profiles(s: &Settings, facts: &MachineFacts, host_mode: &str, kv_cache: &str, primary_installed: bool) -> (ModelProfiles, LanePolicy);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EmbedKind { Document, Query { instruct: &'static str } }
#[derive(Clone, Debug, PartialEq)]
pub enum GenEvent {
    Queued { position: u32 },
    Loading { model: String },
    Started { model: String, lane: Lane },
    Restarted { lane: Lane },
    Thinking(String),
    Content(String),
    Done(GenOutcome),
}
#[derive(Clone, Debug, PartialEq)]
pub struct GenOutcome {
    pub model: String,
    pub lane: Lane,
    pub text: String,
    pub thinking: Option<String>,
    pub done_reason: DoneReasonT,
    pub metrics: GenMetrics,
}
#[derive(Clone, Debug, PartialEq)]
pub struct GenRequest {
    pub task: TaskKind,
    pub priority: Priority,
    pub models: Vec<ModelRole>,
    pub messages: Vec<ChatMessage>,
    pub think: bool,
    pub sampling: Sampling,
    pub format: Option<serde_json::Value>,
    pub family: &'static str,
    pub owner: JobOwner,
}
#[derive(Debug)]
pub struct JobHandle { pub id: JobId, pub events: async_channel::Receiver<GenEvent>, .. }
impl JobHandle {
    pub async fn finish(mut self) -> Result<GenOutcome, LlmError>;
    pub fn cancel(&self);
}
impl Drop for JobHandle {}
#[derive(Clone, Debug, PartialEq)]
pub struct LaneHealth {
    pub lane: Lane,
    pub resident: bool,
    pub vram_ratio: Option<f32>,
    pub vram_baseline: Option<f32>,
    pub spilled: bool,
    pub tok_s_ema: Option<f32>,
    pub prefill_tok_s_ema: Option<f32>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct LanePolicy {
    pub single_gpu_lane: bool,
    pub pause_cpu_lane_during_dialogue: bool,
    pub single_model_mode: bool,
    pub fast_on_gpu: bool,
    pub gpu_for_background: GpuBackgroundPolicy,
    pub gpu_reservation_secs: u32,
    pub allow_evict_foreign: Option<bool>,
}
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum LlmError {
    Unavailable(String),
    Ollama(String),
    Invalid { issues: Vec<ValidationIssue>, raw: String },
    Truncated,
    Cancelled,
    ContextOverflow { estimated: u32, limit: u32 },
    CallCapReached,
    ShuttingDown,
    ForeignModel { model: String },
}
pub fn local_json_repair(raw: &str) -> Option<String>;
#[derive(Clone, Debug, PartialEq)]
pub struct ModelProfiles {
    pub primary: ModelProfile,
    pub fast: ModelProfile,
    pub embed: Option<EmbedProfile>,
    pub deep: Option<ModelProfile>,
}
pub trait ModelUseSink: Send + Sync {
    fn instance(&self) -> u64;
    fn is_ours(&self, model: &str) -> bool;
    fn loaded_by_us(&self, model: &str, instance: u64);
    fn unloaded(&self, model: &str);
}
#[derive(Clone)]
pub struct Scheduler { .. }
impl Scheduler {
    pub async fn calibrate_primary(&self, floor_tok_s: f32) -> Result<CalibrationResult, LlmError>;
    pub async fn embed(&self, texts: Vec<String>, kind: EmbedKind, priority: Priority) -> Result<Vec<Vec<f32>>, LlmError>;
    pub async fn enter_deep(&self) -> Result<(), LlmError>;
    pub async fn free_memory(&self) -> Option<Vec<String>>;
    pub async fn leave_deep(&self);
    pub async fn probe_co_residency(&self) -> Result<CoResidencyReport, LlmError>;
    pub async fn release_models(&self, per_model: Duration) -> Vec<String>;
    pub async fn shutdown(&self);
    pub async fn structured<T: StructuredOutput>(&self, p: PromptRequest, priority: Priority, models: Vec<ModelRole>, owner: JobOwner) -> Result<Validated<T>, LlmError>;
    pub async fn structured_watched<T: StructuredOutput>(&self, p: PromptRequest, priority: Priority, models: Vec<ModelRole>, owner: JobOwner, on: Box<dyn Fn(&GenEvent) + Send + Sync>) -> Result<Validated<T>, LlmError>;
    pub async fn update_profiles(&self, p: ModelProfiles, policy: LanePolicy);
    pub fn cancel_owner(&self, owner: JobOwner);
    pub fn estimator(&self) -> &TokenEstimator;
    pub fn models_chosen(&self);
    pub fn new(client: OllamaClient, profiles: ModelProfiles, policy: LanePolicy, host: watch::Receiver<HostState>, sink: Arc<dyn ModelUseSink>, asker: Arc<dyn Asker>, audit: Arc<dyn Fn(LlmAuditRecord) + Send + Sync>, rt: &tokio::runtime::Handle) -> Self;
    pub fn prewarm(&self, role: ModelRole);
    pub fn profile(&self, role: ModelRole) -> Option<ModelProfile>;
    pub fn set_attention(&self, a: Attention);
    pub fn set_free_ram_probe(&self, probe: Arc<dyn Fn() -> u64 + Send + Sync>);
    pub fn status(&self) -> watch::Receiver<SchedulerStatus>;
    pub fn submit(&self, req: GenRequest) -> JobHandle;
    pub fn wait_for_models(&self);
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SchedulerStatus {
    pub lanes: Vec<LaneStatus>,
    pub health: Vec<LaneHealth>,
    pub dialogue_reserved_until: Option<Timestamp>,
    pub single_gpu_lane: bool,
    pub single_model_mode: bool,
    pub deep_active: bool,
    pub eviction_observed: bool,
    pub waiting_on_foreign: Vec<String>,
}
#[derive(Debug, Default)]
pub struct TokenEstimator { .. }
impl TokenEstimator {
    pub const SEED_CHARS_PER_TOKEN: f32;
    pub fn estimate(&self, model: &str, text: &str) -> u32;
    pub fn estimate_chars(&self, model: &str, chars: usize) -> u32;
    pub fn observe(&self, model: &str, prompt_chars: usize, prompt_tokens: u32, cached_tokens: u32);
}
#[derive(Clone, Debug, PartialEq)]
pub struct Validated<T> {
    pub value: T,
    pub model: String,
    pub lane: Lane,
    pub attempts: u8,
    pub repaired: bool,
    pub degraded: bool,
    pub raw: String,
    pub metrics: GenMetrics,
}
pub mod gate {
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub enum Admission {
        Ready,
        WillLoad,
        Defer { model: String, recheck: Duration },
        Refused { model: String },
    }
    pub const CHOICE_ALLOW: &str;
    pub const CHOICE_DENY: &str;
    #[cfg(any(test, feature = "testing"))]
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub enum FakeAnswer { Allow, Deny, Dismiss }
    #[cfg(any(test, feature = "testing"))]
    #[derive(Debug, Default)]
    pub struct FakeAsker { .. }
    impl FakeAsker {
        pub fn approved(&self) -> Vec<String>;
        pub fn new() -> Self;
        pub fn questions(&self) -> Vec<UserQuestion>;
        pub fn set_answers(&self, model: &str, answers: impl IntoIterator<Item = FakeAnswer>);
        pub fn with_answers(self, model: &str, answers: impl IntoIterator<Item = FakeAnswer>) -> Self;
        pub fn with_remember(self, remember: bool) -> Self;
    }
    impl Asker for FakeAsker {}
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub enum LoadObservation { Done { load_duration_ms: u64 }, Interrupted }
    #[derive(Clone)]
    pub struct ModelGate { .. }
    impl ModelGate {
        pub async fn admit(&self, model: &str, load: &LoadOptions, placement: Placement, purpose: Purpose) -> Admission;
        pub async fn after_load(&self, model: &str, pre: &[RunningModel], outcome: LoadObservation) -> Vec<String>;
        pub async fn unload(&self, model: &str, purpose: Purpose) -> UnloadOutcome;
        pub fn new(client: OllamaClient, sink: Arc<dyn ModelUseSink>, asker: Arc<dyn Asker>, allow_evict_foreign: Option<bool>) -> Self;
        pub fn set_allow_evict_foreign(&self, v: Option<bool>);
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub enum Placement { Gpu, Cpu }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub enum Purpose { Interactive, UserInitiated, Background, Quit }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Residency { Absent, Ours, Foreign { on_gpu: bool, expiry: Option<Expiry> } }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub enum UnloadOutcome { Unloaded, NotResident, SkippedForeign, Refused }
}
```

---

## cb-ocr

```rust
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line { pub words: Vec<Word> }
pub fn read(bgra: &[u8], width: u32, height: u32) -> Result<Vec<Line>, Unread>;
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unread { NoReader, TooLarge(u32), Failed(String) }
impl std::error::Error for Unread {}
impl std::fmt::Display for Unread {}
#[derive(Clone, Debug, PartialEq)]
pub struct Word { pub text: String, pub x0: f32, pub y0: f32, pub x1: f32, pub y1: f32 }
```

---

## cb-ollama

```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatDelta {
    Thinking(String),
    Content(String),
    Done { reason: DoneReason, metrics: RawMetrics },
}
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChatRequest { .. }
impl ChatRequest {
    pub fn format(mut self, schema: serde_json::Value) -> Self;
    pub fn keep_alive(mut self, k: KeepAlive) -> Self;
    pub fn load_options(&self) -> &LoadOptions;
    pub fn model(&self) -> &str;
    pub fn new(model: impl Into<String>, messages: Vec<WireMessage>, think: Think, load: &LoadOptions) -> Self;
    pub fn sampling(mut self, s: SamplingOptions) -> Self;
}
pub type ChatStream = Pin<Box<dyn futures::Stream<Item = Result<ChatDelta, OllamaError>> + Send>>;
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DoneReason { Stop, Length, Load, Unload, Other(String) }
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EmbedRequest { .. }
impl EmbedRequest {
    pub fn keep_alive(mut self, k: KeepAlive) -> Self;
    pub fn load_options(&self) -> &LoadOptions;
    pub fn model(&self) -> &str;
    pub fn new(model: impl Into<String>, input: Vec<String>, dimensions: Option<u32>, load: &LoadOptions) -> Self;
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expiry { Never, In(Duration) }
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum KeepAlive { Seconds(f64), Duration(String) }
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LoadOptions { .. }
impl LoadOptions {
    pub fn new(num_ctx: u32, num_gpu: Option<i32>, num_thread: Option<u32>, draft_num_predict: Option<i32>) -> Self;
    pub fn num_ctx(&self) -> u32;
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelInfo {
    pub name: String,
    pub digest: String,
    pub size: u64,
    pub family: String,
    pub parameter_size: String,
    pub quantization: String,
    pub context_length: Option<u32>,
    pub capabilities: Vec<String>,
}
#[derive(Debug, Default)]
pub struct NdjsonDecoder { .. }
impl NdjsonDecoder {
    pub fn finish(self) -> Result<(), OllamaError>;
    pub fn new() -> Self;
    pub fn push(&mut self, chunk: &[u8]) -> Vec<Result<serde_json::Value, OllamaError>>;
}
#[derive(Clone)]
pub struct OllamaClient { .. }
impl OllamaClient {
    pub async fn chat_stream(&self, req: ChatRequest, cancel: CancellationToken) -> Result<ChatStream, OllamaError>;
    pub async fn embed(&self, req: EmbedRequest, cancel: CancellationToken) -> Result<Vec<Vec<f32>>, OllamaError>;
    pub async fn load(&self, model: &str, load: &LoadOptions, keep_alive: KeepAlive) -> Result<RawMetrics, OllamaError>;
    pub async fn ps(&self) -> Result<Vec<RunningModel>, OllamaError>;
    pub async fn show(&self, model: &str) -> Result<ShowInfo, OllamaError>;
    pub async fn tags(&self) -> Result<Vec<ModelInfo>, OllamaError>;
    pub async fn unload(&self, model: &str, timeout: Duration) -> Result<(), OllamaError>;
    pub async fn version(&self, timeout: Duration) -> Result<String, OllamaError>;
    pub fn base_url(&self) -> String;
    pub fn new(base_url: &str) -> Result<Self, OllamaError>;
    pub fn pull(&self, model: &str, cancel: CancellationToken) -> Pin<Box<dyn futures::Stream<Item = Result<PullProgress, OllamaError>> + Send>>;
    pub fn set_base_url(&self, url: &str);
}
impl fmt::Debug for OllamaClient {}
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OllamaError {
    Connect(String),
    Timeout,
    Http { status: u16, message: String },
    ModelNotFound(String),
    StreamError(String),
    Incomplete,
    Cancelled,
    Decode(String),
    ContextOverflow(String),
}
impl OllamaError { pub fn is_transient(&self) -> bool; }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullProgress {
    pub status: String,
    pub digest: Option<String>,
    pub total: Option<u64>,
    pub completed: Option<u64>,
}
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RawMetrics {
    pub total_duration: Option<u64>,
    pub load_duration: Option<u64>,
    pub prompt_eval_count: Option<u32>,
    pub prompt_eval_cached_count: Option<u32>,
    pub prompt_eval_duration: Option<u64>,
    pub eval_count: Option<u32>,
    pub eval_duration: Option<u64>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunningModel {
    pub name: String,
    pub size: u64,
    pub size_vram: u64,
    pub context_length: u32,
    pub expires_at: String,
}
impl RunningModel {
    pub fn remaining(&self, now: jiff::Timestamp) -> Option<Expiry>;
    pub fn vram_ratio(&self) -> f32;
}
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SamplingOptions {
    #[serde(skip_serializing_if = "Option::is_none")] pub temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")] pub top_p: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")] pub top_k: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")] pub min_p: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")] pub presence_penalty: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")] pub frequency_penalty: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")] pub repeat_penalty: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")] pub repeat_last_n: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")] pub seed: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")] pub num_predict: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")] pub stop: Option<Vec<String>>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShowInfo {
    pub capabilities: Vec<String>,
    pub thinking_values: Vec<serde_json::Value>,
    pub thinking_default: Option<serde_json::Value>,
    pub parameters: String,
    pub requires: Option<String>,
    pub context_length: Option<u32>,
    pub embedding_length: Option<u32>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum Think { Bool(bool), Level(String) }
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WireMessage { pub role: String, pub content: String }
```

---

## cb-ollama-host

```rust
pub use cb_types::ShutdownReport;
pub fn free_disk_bytes(path: &Path) -> Option<u64>;
pub fn free_ram_bytes() -> u64;
#[cfg(windows)]
pub fn graphics_memory_bytes() -> Option<u64>;
#[derive(Debug, Clone)]
pub struct HostConfig {
    pub host: ResolvedHost,
    pub exe_override: Option<PathBuf>,
    pub allow_spawn: bool,
    pub serve_log: PathBuf,
    pub readiness_timeout: Duration,
    pub poll_interval: Duration,
    pub probe_timeout: Duration,
    pub tray_wait: Duration,
    pub expected_models: Vec<String>,
    pub extra_env: Vec<(String, String)>,
}
impl HostConfig { pub fn new(host: ResolvedHost, serve_log: PathBuf) -> Self; }
#[derive(Clone)]
pub struct HostDeps {
    pub prober: Arc<dyn Prober>,
    pub spawner: Arc<dyn Spawner>,
    pub scan: Arc<dyn ProcessScan>,
}
impl HostDeps { pub fn real(client: OllamaClient) -> Self; }
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HostError { NotInstalled, SpawnFailed(String), Unreachable(String), Stopping }
#[derive(Clone)]
pub struct HostHandle { .. }
impl HostHandle {
    pub async fn graceful_shutdown(&self, budget: Duration) -> ShutdownReport;
    pub async fn retry_now(&self);
    pub fn begin_shutdown(&self);
    pub fn instance(&self) -> u64;
    pub fn is_ours(&self, model: &str) -> bool;
    pub fn note_loaded_by_us(&self, model: &str, instance: u64);
    pub fn note_unloaded(&self, model: &str);
    pub fn notices(&self) -> broadcast::Receiver<UserNotice>;
    pub fn ours(&self) -> Vec<String>;
    pub fn start(cfg: HostConfig, deps: HostDeps, kill: KillSwitch, rt: &tokio::runtime::Handle) -> HostHandle;
    pub fn state(&self) -> HostState;
    pub fn watch(&self) -> tokio::sync::watch::Receiver<HostState>;
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HostSource { Settings, Env, Default }
#[derive(Debug, Clone, Default)]
pub struct KillSwitch { .. }
impl KillSwitch {
    pub fn arm(&self, t: KillTarget);
    pub fn disarm(&self);
    pub fn fire(&self) -> bool;
    pub fn is_armed(&self) -> bool;
    pub fn is_fired(&self) -> bool;
    pub fn new() -> Self;
}
#[derive(Debug, Clone)]
pub enum KillTarget {
    #[cfg(windows)] Job(process_wrap::std::JobObjectHandle),
    #[cfg(any(test, feature = "test-util"))] Fake(Arc<AtomicU32>),
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelsDirHint { EnvVar(PathBuf), TrayCustom(PathBuf), Default { has_models: bool } }
impl Prober for OllamaClient {}
#[derive(Debug)]
pub struct OwnedChild { .. }
impl Drop for OwnedChild {}
impl ServerChild for OwnedChild {}
pub fn pc_state() -> PcState;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PcState { pub on_battery: bool, pub full_screen: bool }
pub trait Prober: Send + Sync {
    fn tags(&self) -> BoxFuture<'static, Result<Vec<ModelInfo>, OllamaError>>;
    fn version(&self, timeout: Duration) -> BoxFuture<'static, Result<String, OllamaError>>;
}
pub trait ProcessScan: Send + Sync {
    fn free_loopback_port(&self) -> Option<u16>;
    fn installer_running(&self) -> bool;
    fn locate_exe(&self, override_: Option<&Path>) -> Option<PathBuf>;
    fn models_dir_hint(&self) -> ModelsDirHint;
    fn port_free(&self, bind: &str) -> bool;
    fn tray_installed(&self) -> bool;
    fn tray_running(&self) -> bool;
}
#[derive(Debug, Default)]
pub struct ProcessWrapSpawner { .. }
impl ProcessWrapSpawner { pub fn new() -> Self; }
impl Spawner for ProcessWrapSpawner {}
pub fn resolve_host(setting: Option<&str>, env_ollama_host: Option<&str>) -> ResolvedHost;
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedHost { pub base_url: String, pub bind: Option<String>, pub source: HostSource }
pub trait ServerChild: Send {
    fn pid(&self) -> u32;
    fn try_wait(&mut self) -> io::Result<Option<i32>>;
}
pub trait Spawner: Send + Sync {
    fn spawn(&self, exe: &Path, env: &[(String, String)], log: &Path) -> io::Result<(Box<dyn ServerChild>, KillTarget)>;
}
#[derive(Debug, Default)]
pub struct SystemScan { .. }
impl SystemScan { pub fn new() -> Self; }
impl ProcessScan for SystemScan {}
pub fn total_ram_bytes() -> u64;
```

---

## cb-pdf

```rust
#[derive(Clone)]
pub struct Book { .. }
impl Book {
    pub fn author(&self) -> Option<String>;
    pub fn contents(&self) -> Vec<(u8, String, usize)>;
    pub fn draw(&self, page: usize, scale: f32) -> Drawn;
    pub fn draw_to_read(&self, page: usize, scale: f32) -> Option<Drawn>;
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Book, PdfError>;
    pub fn give_text(&self, page: usize, text: Arc<PageText>);
    pub fn given(&self, page: usize) -> Option<Arc<PageText>>;
    pub fn label(&self, page: usize) -> String;
    pub fn lexicon(&self) -> Arc<Lexicon>;
    pub fn lexicon_ready(&self) -> Option<Arc<Lexicon>>;
    pub fn open(path: &Path) -> Result<Book, PdfError>;
    pub fn pages(&self) -> usize;
    pub fn reference_at(&self, page: usize, offset: usize) -> Option<String>;
    pub fn reference_between(&self, from: (usize, usize), to: (usize, usize)) -> Option<String>;
    pub fn size(&self, page: usize) -> (f32, f32);
    pub fn text(&self, page: usize) -> PageText;
    pub fn text_shared(&self, page: usize) -> Arc<PageText>;
    pub fn title(&self) -> Option<String>;
}
#[derive(Clone, Copy, Debug)]
pub struct CharBox { pub at: usize, pub x0: f32, pub y0: f32, pub x1: f32, pub y1: f32 }
pub struct Drawn { pub width: u32, pub height: u32, pub bgra: Vec<u8> }
pub fn find(book: &Book, words: &str, on: &mut dyn FnMut(usize, Vec<Range<usize>>) -> bool);
pub fn find_on(book: &Book, words: &str, page: usize) -> Vec<Range<usize>>;
pub type GivenWord = (String, [f32; 4]);
#[derive(Debug, Default)]
pub struct Lexicon { .. }
impl Lexicon {
    pub fn has(&self, word: &str) -> bool;
    pub fn has_inline(&self, word: &str) -> bool;
    pub fn of<'a>(texts: impl IntoIterator<Item = &'a str>) -> Lexicon;
}
impl Words for Lexicon {}
#[derive(Clone, Debug, Default)]
pub struct PageText { pub text: String, pub chars: Vec<CharBox> }
impl PageText {
    pub fn at(&self, x: f32, y: f32) -> Option<usize>;
    pub fn body_end(&self) -> usize;
    pub fn body_start(&self) -> usize;
    pub fn body_start_among(&self, near: &[&PageText]) -> usize;
    pub fn boxes(&self, range: Range<usize>) -> Vec<[f32; 4]>;
    pub fn notes(&self) -> Option<Range<usize>>;
    pub fn of_lines(lines: &[Vec<GivenWord>]) -> PageText;
    pub fn quote(&self, range: Range<usize>) -> String;
    pub fn quote_among(&self, range: Range<usize>, near: &[&PageText], book: Option<&dyn Words>) -> String;
    pub fn quote_on(&self, before: &str, after: &str, near: &[&PageText], book: Option<&dyn Words>) -> String;
    pub fn word_at(&self, at: usize) -> Range<usize>;
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PdfError { NotFound, Locked, Damaged(String) }
impl std::error::Error for PdfError {}
impl std::fmt::Display for PdfError {}
pub trait Words {
    fn has(&self, word: &str) -> bool;
    fn has_inline(&self, word: &str) -> bool;
}
pub mod made {
    pub fn bekker() -> Vec<u8>;
    pub fn covers() -> Vec<u8>;
    pub fn drawn_apart() -> Vec<u8>;
    pub const LEFT: f32;
    pub const LINE: f32;
    pub fn locked() -> Vec<u8>;
    pub fn margined(pages: &[(&[&str], &[(usize, &str)])], x: f32) -> Vec<u8>;
    pub fn metaphysics() -> Vec<u8>;
    pub const PAGES: [&str; 3];
    pub fn pictures() -> Vec<u8>;
    pub fn republic() -> Vec<u8>;
    pub fn scanned() -> Vec<u8>;
    pub const WIDE: f32;
    pub fn with_notes() -> Vec<u8>;
}
```

---

## cb-prompts

```rust
pub use out::CommentOut;
pub use out::EntityOut;
pub use out::InsightOut;
pub use out::QuoteOut;
pub fn sampling(task: TaskKind, family: ModelFamily, think: bool) -> Sampling;
pub mod analyze {
    pub fn build(i: &Input<'_>, blocked_tags: Vec<String>) -> PromptRequest;
    #[derive(Clone, Copy, Debug)]
    pub struct Input<'a> {
        pub note: &'a str,
        pub kind_hint: Option<(EntryKind, Provenance)>,
        pub tag_vocab: &'a [String],
        pub user_source: Option<&'a str>,
    }
    #[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Out {
        pub language: String,
        pub kind: String,
        pub quote: QuoteOut,
        pub title: String,
        pub entities: Vec<EntityOut>,
        pub tags: Vec<String>,
        pub domains: Vec<String>,
        pub keyword_queries: Vec<String>,
        pub semantic_query: String,
    }
    impl Out {
        pub fn into_analysis(self, version: u32, prov: ModelProvenance, user_source: Option<&str>) -> Analysis;
    }
    impl StructuredOutput for Out {}
    impl Validate for Out {}
}
pub mod bears {
    pub fn build<S: AsRef<str>>(question: &str, notes: &[S]) -> PromptRequest;
    #[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Judgment { pub id: String, pub part: String, pub strength: u8 }
    #[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Out { pub judgments: Vec<Judgment> }
    impl Out { pub fn strengths(&self) -> Vec<u8>; }
    impl StructuredOutput for Out {}
    impl Validate for Out {}
}
pub mod catalog {
    pub const CATALOG_SYSTEM: &str;
    pub fn prefix(note: &str, tag_vocab: &[String]) -> Vec<ChatMessage>;
}
pub mod critic {
    pub fn build(passage: &str, focus: Option<CritiqueIssue>) -> PromptRequest;
    #[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Out { pub comments: Vec<CommentOut> }
    impl Out {
        pub fn into_comments(self, passage: &str, base_offset: usize) -> Vec<CritiqueComment>;
    }
    impl StructuredOutput for Out {}
    impl Validate for Out {}
}
pub mod dialogue {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Advance { UserTurns(u32), OnMove(&'static str), Never }
    pub fn best_line(answer: &str) -> Option<String>;
    pub fn challenge_line(c: Challenge) -> &'static str;
    pub const COMMON_RULES: &str;
    pub const CONSOLIDATE_MOVE: MoveSpec;
    pub const CONTINUE_GUIDE: &str;
    pub const EXAMPLE_MOVE: MoveSpec;
    #[derive(Clone, Copy, Debug)]
    pub struct GuideParts<'a> {
        pub mode_switch: Option<&'a ModeSpec>,
        pub phase: &'a PhaseSpec,
        pub move_spec: Option<&'a MoveSpec>,
        pub challenge: Challenge,
        pub steer: Option<&'a str>,
        pub max_words: u32,
        pub lints: &'a [String],
        pub turn: u32,
        pub record_note: Option<&'a str>,
        pub book_change: Option<&'a str>,
    }
    pub const LESSON_GAP_MOVE: MoveSpec;
    pub const LESSON_SEED: &str;
    pub const LESSON_STUCK_MOVE: MoveSpec;
    pub const LESSON_WORDS_MOVE: MoveSpec;
    pub const LESSON_WRITE_MOVE: MoveSpec;
    pub fn line_guide(line: &str) -> String;
    pub const LINES_GUIDE: &str;
    pub fn lines_schema() -> Value;
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct ModeSpec {
        pub mode: DialogueMode,
        pub name: &'static str,
        pub blurb: &'static str,
        pub system: &'static str,
        pub opener: Opener,
        pub phases: &'static [PhaseSpec],
        pub max_words: u32,
        pub max_questions: u32,
        pub label_lines: &'static [&'static str],
        pub recommended_for: &'static [EntryKind],
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct MoveSpec { pub id: &'static str, pub label: &'static str, pub guide: &'static str }
    pub fn notes_guide(notes: &str) -> String;
    pub fn objection(answer: &str) -> Option<&str>;
    pub fn objection_messages(passage: &str, said: &str, reply: &str) -> Vec<ChatMessage>;
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Opener { Model, User }
    pub const OPENER_USER_TEXT: &str;
    pub const OPENING_MAX_WORDS: u32;
    pub const OPENING_MOVE: MoveSpec;
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct PhaseSpec {
        pub id: &'static str,
        pub label: &'static str,
        pub rule: &'static str,
        pub advance: Advance,
        pub moves: &'static [MoveSpec],
    }
    pub const READING_RULES: &str;
    pub fn recommended_mode(kind: EntryKind, selection_words: Option<usize>) -> DialogueMode;
    pub fn render_guide(g: &GuideParts<'_>) -> String;
    pub fn rewrite_guide(objection: Option<&str>, findings: &[String]) -> String;
    pub fn scaffold_move(phase: &PhaseSpec) -> &'static MoveSpec;
    pub fn spec(mode: DialogueMode) -> &'static ModeSpec;
    pub fn system_message(spec: &ModeSpec, seed_kind: &str, seed: &str, context_block: Option<&str>) -> String;
    pub const TAKE_UP_MOVE: MoveSpec;
}
pub mod gloss {
    pub fn build(quote: &str, stated_author: Option<&str>) -> PromptRequest;
    #[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Out { pub gloss: String }
    impl StructuredOutput for Out {}
    impl Validate for Out {}
}
pub mod harvest {
    pub fn build(turns: &[(u32, TurnRole, &str)], record: &str) -> PromptRequest;
    #[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Out { pub insights: Vec<InsightOut>, pub open_questions: Vec<String> }
    impl Out { pub fn into_result(self, ctx: &ValidationCtx, model: &str) -> HarvestResult; }
    impl StructuredOutput for Out {}
    impl Validate for Out {}
}
pub mod note {
    pub fn build(i: &Input<'_>, blocked_tags: Vec<String>) -> PromptRequest;
    #[derive(Clone, Copy, Debug)]
    pub struct Input<'a> {
        pub note: &'a str,
        pub tag_vocab: &'a [String],
        pub must_keep: &'a [String],
        pub style: RefineStyle,
    }
    pub fn language(note: &str) -> &'static str;
    #[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct Out {
        pub kind: String,
        pub author: String,
        pub work: String,
        pub rewrite: String,
        pub title: String,
        pub entities: Vec<EntityOut>,
        pub tags: Vec<String>,
        pub domains: Vec<String>,
        pub keyword_queries: Vec<String>,
        pub semantic_query: String,
        ..,
    }
    impl Out {
        pub fn into_parts(self, version: u32, prov: ModelProvenance, user_source: Option<&str>) -> (Analysis, Option<String>);
    }
    impl StructuredOutput for Out {}
    impl Validate for Out {}
}
pub mod out {
    #[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct CommentOut { pub quote: String, pub issue: String, pub comment: String }
    #[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct EntityOut { pub name: String, #[serde(rename = "type")] pub kind: String }
    #[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct InsightOut {
        pub statement: String,
        pub kind: String,
        pub turns: Vec<u32>,
        pub user_words: String,
    }
    #[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct QuoteOut {
        pub text: String,
        pub author: String,
        pub work: String,
        pub locator: String,
    }
}
pub mod rephrase {
    pub fn build(i: &Input<'_>) -> PromptRequest;
    #[derive(Clone, Debug)]
    pub struct Input<'a> {
        pub note: &'a str,
        pub kind: EntryKind,
        pub must_keep: Vec<String>,
        pub style: RefineStyle,
        pub retry_issues: Option<Vec<String>>,
    }
    #[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Out { pub rewrite: String }
    impl StructuredOutput for Out {}
    impl Validate for Out {}
}
pub mod verify {
    pub fn build(original: &str, rewrite: &str) -> PromptRequest;
    #[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Out {
        pub dropped: Vec<String>,
        pub added: Vec<String>,
        pub certainty_changed: bool,
        pub verdict: String,
    }
    impl Out { pub fn verifier_verdict(&self) -> VerifierVerdict; }
    impl StructuredOutput for Out {}
    impl Validate for Out {}
}
```

---

## cb-rank

```rust
pub fn authority_prior(source: SourceId, kind: ResourceKind) -> f32;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate { pub resource: Resource, pub ranks: Vec<(SourceId, String, u32)> }
pub fn dedupe(hits: Vec<Resource>) -> Vec<Candidate>;
pub fn dedupe_key(r: &Resource) -> String;
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fit { Subject, Person }
pub fn lexical_similarity(a: &str, b: &str) -> f32;
pub fn normalize_doi(s: &str) -> Option<String>;
pub fn published(hits: Vec<Resource>) -> Vec<Candidate>;
#[derive(Clone, Debug)]
pub struct RankInput<'a> {
    pub candidates: Vec<Candidate>,
    pub note_text: &'a str,
    pub note_vec: Option<&'a [f32]>,
    pub rewrite_vec: Option<&'a [f32]>,
    pub cand_vecs: Option<&'a [Vec<f32>]>,
    pub judgments: Option<&'a [(usize, u8, Relation, String)]>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RankWeights {
    pub semantic: f32,
    pub lexical: f32,
    pub rrf: f32,
    pub llm: f32,
    pub authority: f32,
    pub impact: f32,
    pub access: f32,
}
impl Default for RankWeights {}
pub fn rrf(ranks: &[(SourceId, String, u32)], k: f32) -> f32;
pub fn score(input: RankInput<'_>, w: &RankWeights) -> Vec<RankedResource>;
pub fn title_key(title: &str) -> String;
#[derive(Clone, Debug, Default)]
pub struct Topics { .. }
impl Topics {
    pub fn covers(&self, c: &Candidate) -> bool;
    pub fn fit(&self, c: &Candidate) -> Option<Fit>;
    pub fn new<S: AsRef<str>, P: AsRef<str>>(queries: impl IntoIterator<Item = S>, people: impl IntoIterator<Item = P>) -> Self;
    pub fn of_note<S: AsRef<str>, N: AsRef<str>, P: AsRef<str>>(lang: &str, queries: impl IntoIterator<Item = S>, named: impl IntoIterator<Item = N>, people: impl IntoIterator<Item = P>) -> Self;
    pub fn with_works<S: AsRef<str>>(mut self, works: impl IntoIterator<Item = S>) -> Self;
}
```

---

## cb-richtext

```rust
pub use edit::Affinity;
pub use edit::EditIntent;
pub use edit::Editor;
pub use edit::Position;
pub use edit::Selection;
pub use edit::Step;
pub use edit::Transaction;
pub use inline::Inline;
pub use inline::Link;
pub use inline::LinkKind;
pub use inline::Marks;
pub use inline::RefForm;
pub use inline::Run;
pub use inline::Style;
pub use times::Video;
pub use times::VideoTime;
#[derive(Clone, Debug)]
pub struct Block {
    pub id: BlockId,
    pub kind: BlockKind,
    pub path: Vec<Container>,
    pub inline: Inline,
    pub times: Vec<VideoTime>,
    pub src: Option<SourceSpan>,
    pub dirty: bool,
    pub rev: u64,
}
impl Block {
    pub fn gaps(&self) -> Vec<Range<usize>>;
    pub fn is_clean(&self) -> bool;
    pub fn list_depth(&self) -> usize;
    pub fn list_item(&self) -> Option<&ListItem>;
    pub fn note_label(&self) -> Option<&str>;
    pub fn premise_label(&self) -> Option<&str>;
    pub fn quote_depth(&self) -> usize;
    pub fn same_content(&self, other: &Block) -> bool;
    pub fn text(&self) -> &str;
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BlockId(pub u64);
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BlockKind {
    Paragraph,
    Title,
    Heading(u8),
    Code { info: String },
    Rule,
    Raw,
    Note(Arc<str>),
    Premise(Arc<str>),
}
impl BlockKind {
    pub fn is_atomic(&self) -> bool;
    pub fn is_code(&self) -> bool;
    pub fn is_note(&self) -> bool;
    pub fn is_premise(&self) -> bool;
    pub fn is_textual(&self) -> bool;
    pub fn takes_times(&self) -> bool;
}
pub fn can_follow_tight(pa: &[Container], ka: &BlockKind, pb: &[Container], kb: &BlockKind, b_inline: &Inline, k: usize) -> bool;
pub fn common_prefix(a: &[Container], b: &[Container]) -> usize;
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Container { Quote { id: ContainerId }, Item(ListItem) }
impl Container {
    pub fn continued(&self) -> Container;
    pub fn id(&self) -> ContainerId;
    pub fn is_quote(&self) -> bool;
    pub fn quote() -> Container;
    pub fn same(&self, o: &Container) -> bool;
    pub fn set_id(&mut self, new: ContainerId);
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ContainerId(pub u32);
pub fn continuation_path(path: &[Container]) -> Vec<Container>;
#[derive(Clone, Debug)]
pub struct Document {
    pub blocks: Vec<Block>,
    pub source: Arc<str>,
    pub heading_map: HeadingMap,
    pub eol: Eol,
    pub bom: bool,
    pub last_ord: Option<u32>,
    ..,
}
impl Document {
    pub fn assign_ids(&mut self, path: &mut [Container]);
    pub fn block(&self, id: BlockId) -> Option<&Block>;
    pub fn debug_check(&self);
    pub fn display_number(&self, ix: usize) -> Option<u64>;
    pub fn fresh_cid(&mut self) -> ContainerId;
    pub fn fresh_id(&mut self) -> BlockId;
    pub fn fresh_rev(&mut self) -> u64;
    pub fn gaps(&self) -> Vec<(BlockId, Range<usize>)>;
    pub fn index_of(&self, id: BlockId) -> Option<usize>;
    pub fn new_block(&mut self, kind: BlockKind, mut path: Vec<Container>, mut inline: Inline) -> Block;
    pub fn normalize(&mut self, touched: Range<usize>) -> Vec<(usize, Block)>;
    pub fn note_numbers(&self) -> HashMap<String, usize>;
    pub fn notes_start(&self) -> usize;
    pub fn outline(&self) -> Vec<OutlineItem>;
    pub fn plain_text(&self) -> String;
    pub fn premise_numbers(&self) -> HashMap<String, usize>;
    pub fn title_slot(&self) -> usize;
    pub fn with_numbers(&self, inline: &Inline) -> String;
    pub fn word_count(&self) -> usize;
}
impl Default for Document {}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Eol { #[default] Lf, Crlf, Mixed }
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FindOptions { pub match_case: bool, pub whole_words: bool }
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HeadingMap { #[default] TitleFirst, Plain }
pub struct LeafView<'a> {
    pub path: &'a [Container],
    pub kind: &'a BlockKind,
    pub inline: &'a Inline,
    pub src: Option<&'a SourceSpan>,
}
pub fn list_gap(pa: &[Container], pb: &[Container], d: usize) -> Option<ListGap>;
pub fn list_runs(paths: &[&[Container]]) -> Vec<ListRun>;
pub fn list_tightness(leaves: &[LeafView], source: &str) -> Vec<(usize, Vec<usize>, bool)>;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListGap { Item, Child }
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListItem {
    pub id: ContainerId,
    pub kind: ListKind,
    pub first: bool,
    pub checked: Option<bool>,
    pub number: u64,
    pub tight: bool,
    pub pad: u8,
}
impl ListItem {
    pub fn continuation(&self) -> ListItem;
    pub fn new(kind: ListKind, checked: Option<bool>) -> ListItem;
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListKind { Bullet(u8), Ordered(u8) }
pub struct ListRun { pub depth: usize, pub blocks: Vec<usize> }
#[derive(Clone, Debug)]
pub struct OutlineItem { pub block: BlockId, pub level: u8, pub text: String }
pub fn same_instances(a: &[Container], b: &[Container]) -> bool;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceSpan { pub range: Range<usize>, pub ord: u32 }
pub mod edit {
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct ActiveState {
        pub marks: Marks,
        pub block: BlockKind,
        pub list: Option<ListKind>,
        pub task: bool,
        pub can_undo: bool,
        pub can_redo: bool,
        pub title_allowed: bool,
        pub headings_allowed: bool,
    }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum Affinity { Upstream, #[default] Downstream }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Anchor { pub pos: Position, pub version: u64 }
    pub const BIBLIOGRAPHY: &str;
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum EditIntent { Typing, Backspace, DeleteForward, Composition, Other }
    pub struct Editor { pub doc: Document, pub history: History, pub check_invariants: bool, .. }
    impl Editor {
        pub fn active_state(&self) -> ActiveState;
        pub fn anchor_at(&self, p: Position) -> Anchor;
        pub fn begin_composition(&mut self) -> u64;
        pub fn begins_paragraph(&self) -> bool;
        pub fn bibliography(&self) -> Option<Position>;
        pub fn caret_paragraph(&self) -> (BlockId, String);
        pub fn delete_backward(&mut self, now: Instant);
        pub fn delete_forward(&mut self, now: Instant);
        pub fn delete_selection_now(&mut self, now: Instant);
        pub fn end_composition(&mut self);
        pub fn ensure_text_caret(&mut self, now: Instant);
        pub fn find(&self, query: &str, how: FindOptions) -> Vec<(BlockId, Range<usize>)>;
        pub fn follow(&self, what: &str) -> Followed;
        pub fn followed_place(&self, at: &(BlockId, Range<usize>)) -> Option<Selection>;
        pub fn from_markdown(src: &str) -> Editor;
        pub fn in_quote(&self) -> bool;
        pub fn indent(&mut self, now: Instant) -> bool;
        pub fn insert_blocks_at(&mut self, at: Position, new: Vec<(BlockKind, Vec<Container>, Inline)>, now: Instant) -> Position;
        pub fn insert_footnote(&mut self, now: Instant) -> bool;
        pub fn insert_fragment_at(&mut self, at: Position, new: Fragment, now: Instant) -> Position;
        pub fn insert_inline_at(&mut self, at: Position, inline: Inline, now: Instant) -> Position;
        pub fn insert_line_break(&mut self, now: Instant);
        pub fn insert_text(&mut self, text: &str, now: Instant);
        pub fn insert_text_with(&mut self, text: &str, intent: EditIntent, now: Instant);
        pub fn insert_words_at(&mut self, at: Position, words: &Inline, lead: &str, trail: &str, now: Instant) -> Position;
        pub fn is_composing(&self) -> bool;
        pub fn ix(&self, id: BlockId) -> usize;
        pub fn labels_before(&self, at: Position) -> Vec<String>;
        pub fn link_at_caret(&self) -> Option<(BlockId, Range<usize>, Arc<Link>)>;
        pub fn mark_active(&self, mark: Marks) -> bool;
        pub fn mark_gap(&mut self, now: Instant) -> bool;
        pub fn mark_of(&self, key: &str) -> Option<Position>;
        pub fn move_left(&mut self, extend: bool);
        pub fn move_right(&mut self, extend: bool);
        pub fn move_section(&mut self, heading: BlockId, before: Option<BlockId>, now: Instant) -> bool;
        pub fn move_word_left(&mut self, extend: bool);
        pub fn move_word_right(&mut self, extend: bool);
        pub fn new(doc: Document) -> Editor;
        pub fn next_gap(&self) -> Option<Selection>;
        pub fn note_at_caret(&self) -> Option<String>;
        pub fn note_near_caret(&self) -> Option<(String, String, String)>;
        pub fn note_of(&self, key: &str) -> Option<Position>;
        pub fn ordered(&self) -> (Position, Position);
        pub fn outdent(&mut self, now: Instant) -> bool;
        pub fn passage_meant(&self) -> Option<Selection>;
        pub fn paste_markdown(&mut self, md: &str, now: Instant);
        pub fn paste_plain(&mut self, text: &str, now: Instant);
        pub fn places_for(&self, heading: BlockId) -> Vec<Option<BlockId>>;
        pub fn premise_of(&self, label: &str) -> Option<Position>;
        pub fn premises_meant(&self) -> Vec<String>;
        pub fn redo(&mut self) -> bool;
        pub fn remove_time(&mut self, block: BlockId, time: &VideoTime, now: Instant) -> bool;
        pub fn replace_all(&mut self, query: &str, how: FindOptions, with: &str, now: Instant) -> usize;
        pub fn replace_match(&mut self, (block, range): (BlockId, Range<usize>), with: &str, now: Instant);
        pub fn replace_text(&mut self, markdown: &str, now: Instant);
        pub fn resolve(&self, p: Position) -> Position;
        pub fn resolve_anchor(&self, a: Anchor) -> Position;
        pub fn section_at_caret(&self) -> Option<BlockId>;
        pub fn sections(&self) -> Vec<Section>;
        pub fn select_all(&mut self);
        pub fn selected_plain(&self) -> String;
        pub fn selected_ranges(&self) -> Vec<(BlockId, Range<usize>)>;
        pub fn selected_text(&self) -> String;
        pub fn selection(&self) -> Selection;
        pub fn selection_markdown(&self) -> String;
        pub fn set_bibliography(&mut self, works: Vec<Work>, written: &[String], now: Instant) -> bool;
        pub fn set_block_kind(&mut self, kind: BlockKind, now: Instant);
        pub fn set_link(&mut self, url: Option<&str>, now: Instant);
        pub fn set_selection(&mut self, sel: Selection);
        pub fn shift_section(&mut self, heading: BlockId, down: bool, now: Instant) -> bool;
        pub fn split_block(&mut self, now: Instant);
        pub fn times_replaced(&self) -> u64;
        pub fn to_markdown(&self) -> String;
        pub fn toggle_checked_at(&mut self, block: BlockId, now: Instant) -> bool;
        pub fn toggle_list(&mut self, choice: ListChoice, now: Instant);
        pub fn toggle_mark(&mut self, mark: Marks, now: Instant);
        pub fn toggle_premise(&mut self, now: Instant) -> bool;
        pub fn toggle_quote(&mut self, now: Instant);
        pub fn type_plainly(&mut self, text: &str, now: Instant);
        pub fn type_text(&mut self, text: &str, now: Instant);
        pub fn undo(&mut self) -> bool;
        pub fn version(&self) -> u64;
        pub fn watching(&mut self, time: Option<VideoTime>);
        pub fn word_to_follow(&self) -> Option<String>;
    }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct FindOptions { pub match_case: bool, pub whole_words: bool }
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct Followed { pub found: Vec<(BlockId, Range<usize>)>, pub headings: Vec<BlockId> }
    impl Followed { pub fn passages(&self) -> Vec<BlockId>; }
    pub type Fragment = Vec<(BlockKind, Vec<Container>, Inline)>;
    #[derive(Debug)]
    pub struct History { pub group_interval: Duration, pub limit: usize, .. }
    impl History {
        pub fn barrier(&mut self);
        pub fn can_redo(&self) -> bool;
        pub fn can_undo(&self) -> bool;
        pub fn is_empty(&self) -> bool;
        pub fn len(&self) -> usize;
    }
    impl Default for History {}
    pub const INDENT: &str;
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum ListChoice { Bulleted, Numbered, Checklist }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub struct Position { pub block: BlockId, pub offset: usize }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Section { pub heading: BlockId, pub level: u8, pub text: String, pub movable: bool }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Seg {
        pub from: BlockId,
        pub lo: usize,
        pub hi: usize,
        pub to: BlockId,
        pub at: usize,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Selection { pub anchor: Position, pub head: Position }
    impl Selection {
        pub fn caret(p: Position) -> Selection;
        pub fn is_collapsed(&self) -> bool;
    }
    #[derive(Clone, Debug)]
    pub enum Step {
        Text { block: BlockId, at: usize, removed: Inline, inserted: Inline, dirty: (bool, bool) },
        Blocks { index: usize, removed: Vec<Block>, inserted: Vec<Block>, map: Vec<Seg> },
        Times { block: BlockId, removed: Vec<VideoTime>, inserted: Vec<VideoTime>, dirty: (bool, bool) },
        Whole { removed: Arc<Document>, inserted: Arc<Document>, map: Vec<Seg> },
    }
    impl Step {
        pub fn apply(&self, doc: &mut Document);
        pub fn inverted(&self) -> Step;
    }
    #[derive(Clone, Debug)]
    pub struct Transaction {
        pub steps: Vec<Step>,
        pub before: Selection,
        pub after: Selection,
        pub intent: EditIntent,
        pub time: Instant,
        pub group: Option<u64>,
    }
    #[derive(Clone, Debug)]
    pub struct Work { pub entry: Inline, pub known_by: Vec<String> }
}
pub mod gaps {
    pub const CLOSE: &str;
    pub fn gaps_in(text: &str) -> Vec<Range<usize>>;
    pub const OPEN: &str;
}
pub mod inline {
    pub const ATOM_CHAR: char;
    pub const ATOM_STR: &str;
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct Inline { pub text: String, pub runs: Vec<Run> }
    impl Inline {
        pub fn all_have(&self, range: Range<usize>, mark: Marks) -> bool;
        pub fn append(&mut self, other: &Inline);
        pub fn atom(raw: &str, marks: Marks) -> Inline;
        pub fn atom_with(raw: &str, marks: Marks, link: Option<Arc<Link>>) -> Inline;
        pub fn canonical(&self) -> Inline;
        pub fn debug_check(&self);
        pub fn is_blank(&self) -> bool;
        pub fn is_empty(&self) -> bool;
        pub fn len(&self) -> usize;
        pub fn link_range_at(&self, offset: usize) -> Option<(Range<usize>, Arc<Link>)>;
        pub fn plain(text: &str) -> Inline;
        pub fn push(&mut self, text: &str, style: Style);
        pub fn replace(&mut self, range: Range<usize>, with: &Inline) -> Inline;
        pub fn restyled(&self, range: Range<usize>, f: impl Fn(&Style) -> Style) -> Inline;
        pub fn slice(&self, range: Range<usize>) -> Inline;
        pub fn source_text(&self) -> String;
        pub fn spans(&self) -> impl Iterator<Item = (Range<usize>, &Style)> + '_;
        pub fn style_at(&self, offset: usize) -> Style;
        pub fn styled(text: &str, style: Style) -> Inline;
        pub fn typing_style(&self, offset: usize) -> Style;
        pub fn with_inline_links(&self) -> Inline;
    }
    #[derive(Clone, Debug, PartialEq, Eq, Hash)]
    pub struct Link { pub url: String, pub title: String, pub kind: LinkKind }
    #[derive(Clone, Debug, PartialEq, Eq, Hash)]
    pub enum LinkKind { Inline, Autolink, Email, Reference { label: String, form: RefForm } }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub struct Marks(pub u8);
    impl Marks {
        pub const ALL: [Marks; 5];
        pub const BOLD: Marks;
        pub const CODE: Marks;
        pub const ITALIC: Marks;
        pub const NONE: Marks;
        pub const STRIKE: Marks;
        pub const UNDERLINE: Marks;
        pub fn contains(self, m: Marks) -> bool;
        pub fn is_empty(self) -> bool;
        pub fn with(self, m: Marks, on: bool) -> Marks;
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub enum RefForm { Full, Collapsed, Shortcut }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Run { pub len: usize, pub style: Style }
    #[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
    pub struct Style { pub marks: Marks, pub link: Option<Arc<Link>>, pub atom: Option<Arc<str>> }
    impl Style {
        pub fn marks(marks: Marks) -> Style;
        pub fn plain() -> Style;
    }
}
pub mod markdown {
    pub fn citations_to_atoms(inl: &Inline) -> Inline;
    pub fn flat(inl: &Inline) -> Inline;
    pub fn inline_markdown(inl: &Inline, cont_prefix: &str, defs: &str) -> String;
    pub fn options() -> Options;
    pub fn parse(src: &str) -> Document;
    pub fn parse_fragment(md: &str) -> Vec<(BlockKind, Vec<Container>, Inline)>;
    pub fn parse_with(src: &str, map: Option<HeadingMap>) -> Document;
    pub fn persisted(doc: &Document) -> Vec<Cow<'_, Block>>;
    pub fn serialize(doc: &Document) -> String;
    #[derive(Debug, PartialEq)]
    pub struct Skel {
        pub kind: BlockKind,
        pub path: Vec<(char, u32, Option<(ListKind, bool, Option<bool>, bool)>)>,
        pub inline: Inline,
        pub times: Vec<crate::VideoTime>,
    }
    pub fn skeleton<'a>(blocks: impl IntoIterator<Item = &'a Block>) -> Vec<Skel>;
    pub fn verify(doc: &Document, saved: &str) -> Result<(), String>;
}
pub mod notes {
    pub fn mark_label(atom: &str) -> Option<&str>;
    pub fn marks_in(inline: &Inline) -> impl Iterator<Item = (Range<usize>, String)> + '_;
    pub fn note_key(label: &str) -> String;
}
pub mod premises {
    pub fn reference_label(atom: &str) -> Option<&str>;
    pub fn references_in(inline: &Inline) -> impl Iterator<Item = (Range<usize>, &str)> + '_;
}
pub mod times {
    pub fn clock(secs: u64) -> String;
    #[derive(Clone, Debug, PartialEq, Eq, Hash)]
    pub enum Video { YouTube(String), File(String) }
    #[derive(Clone, Debug, PartialEq, Eq, Hash)]
    pub struct VideoTime { pub secs: u32, pub video: Video, pub name: String }
    impl VideoTime {
        pub fn address(&self) -> String;
        pub fn label(&self) -> String;
        pub fn new(secs: u32, video: Video, name: &str) -> Self;
        pub fn read(name: &str, address: &str) -> Option<VideoTime>;
        pub fn says(&self) -> String;
    }
}
```

---

## cb-scholar

```rust
pub use cb_types::links;
#[derive(Debug)]
pub struct Breaker { .. }
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Endpoints {
    pub openalex: String,
    pub wikipedia: String,
    pub wikiquote: String,
    pub wikidata: String,
    pub sep: String,
    pub iep: String,
    pub openlibrary: String,
    pub crossref: String,
    pub semantic_scholar: String,
    pub core: String,
    pub doaj: String,
    pub arxiv: String,
    pub europepmc: String,
}
impl Default for Endpoints {}
pub trait GutenbergIndex: Send + Sync {
    fn is_loaded(&self) -> BoxFuture<'static, bool>;
    fn search(&self, terms: String, limit: u32) -> BoxFuture<'static, Vec<GutenbergRow>>;
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum HostGroup { Wikimedia }
#[derive(Debug)]
pub struct Pacer { .. }
impl Pacer {
    pub async fn acquire(&self) -> PacerPermit;
    pub fn defer_until(&self, t: Instant);
    pub fn new(min_interval: Duration, concurrency: u32) -> Self;
}
#[derive(Debug)]
pub struct PacerPermit { .. }
pub fn plan_retrieval(a: &Analysis, original: &str, private: bool, user_initiated: bool, cfg: &ScholarConfig) -> RetrievalPlan;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProvenanceInput<'a> {
    pub quote: &'a str,
    pub claimed_author: Option<&'a str>,
    pub author_hint: Option<&'a str>,
    pub lang: &'a str,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueryKind { Keyword, Semantic, Phrase, Entity }
pub trait QueryLogSink: Send + Sync {
    fn log(&self, entry: Option<EntryId>, rec: QueryLogEntry);
}
#[derive(Debug)]
pub struct RateGate { .. }
#[derive(Clone, Debug, PartialEq)]
pub struct RetrievalPlan {
    pub entry: Option<EntryId>,
    pub queries: Vec<(SourceId, SourceQuery)>,
    pub deadline: Duration,
    pub trigger: QueryTrigger,
}
#[derive(Clone, Debug, PartialEq)]
pub struct ScholarConfig {
    pub offline: bool,
    pub enabled: BTreeSet<SourceId>,
    pub user_agent: String,
    pub endpoints: Endpoints,
    pub keys: Secrets,
    pub semantic_query_policy: SemanticQueryPolicy,
    pub max_requests_per_entry: u32,
    pub openalex_reserve_frac: f64,
    pub openalex_floor_usd: f64,
}
impl ScholarConfig {
    pub const OPENALEX_FLOOR_USD: f64;
    pub fn from_settings(net: &NetworkSettings, keys: Secrets, user_agent: String, endpoints: Endpoints) -> Self;
}
#[derive(Clone)]
pub struct ScholarHub { .. }
impl ScholarHub {
    pub async fn quote_provenance(&self, entry: Option<EntryId>, input: ProvenanceInput<'_>, cancel: CancellationToken) -> Result<QuoteAttribution, SourceError>;
    pub async fn search_gutenberg_local(&self, terms: &str, limit: u32) -> Vec<Resource>;
    pub fn config(&self) -> ScholarConfig;
    pub fn fan_out(&self, plan: RetrievalPlan, cancel: CancellationToken) -> async_channel::Receiver<SourceEvent>;
    pub fn forget_failures(&self);
    pub fn health(&self) -> Vec<SourceHealth>;
    pub fn new(cfg: ScholarConfig, cache: Arc<dyn SourceCache>, log: Arc<dyn QueryLogSink>, gutenberg: Option<Arc<dyn GutenbergIndex>>) -> Self;
    pub fn philpapers_link(query: &str) -> String;
    pub fn set_config(&self, cfg: ScholarConfig);
}
impl fmt::Debug for ScholarHub {}
pub trait Source: Send + Sync {
    fn id(&self) -> SourceId;
    fn policy(&self) -> SourcePolicy;
    fn search<'a>(&'a self, q: &'a SourceQuery, cx: &'a SourceCtx) -> BoxFuture<'a, Result<SourceResponse, SourceError>>;
}
pub trait SourceCache: Send + Sync {
    fn budget_today(&self, source: SourceId) -> BoxFuture<'static, Option<(f64, Option<f64>)>>;
    fn get(&self, source: SourceId, key: String) -> BoxFuture<'static, Option<Vec<Resource>>>;
    fn put(&self, source: SourceId, key: String, hits: Vec<Resource>, ttl: Duration) -> BoxFuture<'static, ()>;
    fn record_spend(&self, source: SourceId, cost: f64, remaining: Option<f64>) -> BoxFuture<'static, ()>;
}
#[derive(Clone, Debug)]
pub struct SourceCtx {
    pub http: reqwest::Client,
    pub endpoints: Endpoints,
    pub keys: Secrets,
    pub user_agent: String,
}
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SourceError {
    Http(u16),
    RateLimited { retry_after: Option<Duration> },
    Timeout,
    BudgetExhausted { until: Timestamp },
    CircuitOpen { until: Timestamp },
    Parse(String),
    Offline,
    Disabled,
    Private,
}
#[derive(Clone, Debug, PartialEq)]
pub enum SourceEvent {
    Results { source: SourceId, query: String, hits: Vec<Resource>, from_cache: bool },
    Failed { source: SourceId, error: SourceError },
    Skipped { source: SourceId, reason: String },
    Finished,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SourcePolicy {
    pub min_interval: Duration,
    pub max_concurrency: u32,
    pub timeout: Duration,
    pub cost_usd: Option<f64>,
    pub cache_ttl: Duration,
    pub host_group: Option<HostGroup>,
}
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SourceQuery { pub text: String, pub kind: QueryKind, pub limit: u32, pub lang: String }
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SourceResponse { pub hits: Vec<Resource>, pub remaining_budget_usd: Option<f64> }
pub mod guard {
    pub fn is_query_safe(query: &str) -> bool;
    pub fn is_result_safe(title: &str, snippet: Option<&str>) -> bool;
    pub fn redacted_tag(query: &str) -> String;
}
pub mod parse {
    pub fn arxiv(atom: &str) -> Result<Vec<Resource>, SourceError>;
    pub fn core(json: &[u8]) -> Result<Vec<Resource>, SourceError>;
    pub fn crossref(json: &[u8]) -> Result<Vec<Resource>, SourceError>;
    pub fn doaj(json: &[u8]) -> Result<Vec<Resource>, SourceError>;
    pub fn europepmc(json: &[u8]) -> Result<Vec<Resource>, SourceError>;
    pub fn iep(json_search: &[u8], json_posts: &[u8]) -> Result<Vec<Resource>, SourceError>;
    pub fn openalex(json: &[u8]) -> Result<Vec<Resource>, SourceError>;
    pub fn openlibrary(json: &[u8]) -> Result<Vec<Resource>, SourceError>;
    pub fn rebuild_abstract(inv: &serde_json::Map<String, serde_json::Value>) -> String;
    pub fn semantic_scholar(json: &[u8]) -> Result<Vec<Resource>, SourceError>;
    pub fn sep_search(html: &str) -> Result<Vec<Resource>, SourceError>;
    pub fn wikidata_search(json: &[u8]) -> Result<Vec<(String, String, Option<String>)>, SourceError>;
    pub fn wikipedia(json: &[u8], lang: &str) -> Result<Vec<Resource>, SourceError>;
    pub fn wikiquote_search(json: &[u8]) -> Result<Vec<(String, String, u32)>, SourceError>;
    pub fn wikiquote_section_of(wikitext: &str, quote: &str) -> Option<(WikiquoteSection, f32, Option<String>)>;
    #[derive(Clone, Debug, PartialEq, Eq, Hash)]
    pub enum WikiquoteSection { Sourced, Attributed, Misattributed, Disputed, Other(String) }
}
pub mod sources {
    pub fn registry(gutenberg: Option<Arc<dyn GutenbergIndex>>) -> Vec<Arc<dyn Source>>;
    pub mod arxiv {
        pub fn source() -> Arc<dyn Source>;
    }
    pub mod core {
        pub fn source() -> Arc<dyn Source>;
    }
    pub mod crossref {
        pub fn source() -> Arc<dyn Source>;
    }
    pub mod doaj {
        pub fn source() -> Arc<dyn Source>;
    }
    pub mod europepmc {
        pub fn source() -> Arc<dyn Source>;
    }
    pub mod gutenberg {
        pub fn source(index: Arc<dyn GutenbergIndex>) -> Arc<dyn Source>;
    }
    pub mod iep {
        pub fn source() -> Arc<dyn Source>;
    }
    pub mod openalex {
        pub fn semantic_source() -> Arc<dyn Source>;
        pub fn source() -> Arc<dyn Source>;
    }
    pub mod openlibrary {
        pub fn source() -> Arc<dyn Source>;
    }
    pub mod semantic_scholar {
        pub fn source() -> Arc<dyn Source>;
    }
    pub mod sep {
        pub fn source() -> Arc<dyn Source>;
    }
    pub mod wikidata {
        pub fn source() -> Arc<dyn Source>;
    }
    pub mod wikipedia {
        pub fn source() -> Arc<dyn Source>;
    }
    pub mod wikiquote {
        pub fn source() -> Arc<dyn Source>;
    }
}
```

---

## cb-semantic

```rust
pub fn dot(a: &[f32], b: &[f32]) -> f32;
pub const NEAR_DUPLICATE_MIN_SCORE: f32;
#[derive(Debug, Clone, thiserror::Error)]
pub enum SemanticError {
    Disabled,
    DimsMismatch { expected: u32, got: u32 },
    Llm(#[from] LlmError),
    Store(#[from] StoreError),
    Cancelled,
}
#[derive(Clone)]
pub struct SemanticIndex { .. }
impl SemanticIndex {
    pub async fn backfill(&self, progress: Box<dyn Fn(u32, u32) + Send + Sync>) -> Result<u32, SemanticError>;
    pub async fn embed_original(&self, entry: EntryId, version: u32, text: &str) -> Result<Vec<f32>, SemanticError>;
    pub async fn likeness(&self, passage: &str, texts: &[String]) -> Result<Vec<f32>, SemanticError>;
    pub async fn load(store: Store, sched: Scheduler, profile: Option<EmbedProfile>) -> Result<Self, SemanticError>;
    pub async fn near_duplicates(&self, entry: EntryId) -> Result<Vec<(EntryId, f32)>, SemanticError>;
    pub async fn related(&self, entry: EntryId, k: usize, min_score: f32) -> Result<Vec<(EntryId, f32)>, SemanticError>;
    pub async fn suggest_for_passage(&self, passage: &str, exclude: &[EntryId], k: usize) -> Result<Vec<(EntryId, f32, SuggestionWhy)>, SemanticError>;
    pub async fn validate_dims(&self) -> Result<u32, SemanticError>;
    pub fn enabled(&self) -> bool;
    pub fn key(&self) -> Option<(String, u32)>;
    pub fn knows(&self, entry: EntryId) -> bool;
}
pub fn top_k(q: &[f32], t: &VectorTable, k: usize, exclude: &dyn Fn(&VecOwner) -> bool) -> Vec<(usize, f32)>;
#[derive(Clone, Debug, Default)]
pub struct VectorTable { pub owners: Vec<VecOwner>, pub data: Vec<f32>, pub dims: usize }
```

---

## cb-settings

```rust
pub use cb_types::settings::*;
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AppDirs {
    pub config: PathBuf,
    pub data: PathBuf,
    pub logs: PathBuf,
    pub recovery: PathBuf,
    pub capture: PathBuf,
    pub backups: PathBuf,
    pub cache: PathBuf,
    pub default_library: PathBuf,
}
impl AppDirs {
    pub fn ensure(&self) -> Result<(), SettingsError>;
    pub fn previous() -> Result<Vec<Self>, SettingsError>;
    pub fn resolve() -> Result<Self, SettingsError>;
    pub fn under(root: &Path) -> (Self, Vec<Self>);
}
pub fn apply_edit(current: &Settings, edit: &SettingsEdit, dirs: &AppDirs) -> Result<Settings, SettingsError>;
pub const PROJECT_URL: &str;
pub fn recommended(dirs: &AppDirs) -> Settings;
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SettingsError {
    Dirs(String),
    Io(String),
    Parse(String),
    Dpapi(String),
    NewerVersion { found: u32, supported: u32 },
    Migration { from: u32, msg: String },
}
#[derive(Clone, Debug)]
pub struct SettingsStore { .. }
impl SettingsStore {
    pub fn load_or_default(&self) -> Result<Settings, SettingsError>;
    pub fn load_secrets(&self) -> Result<Secrets, SettingsError>;
    pub fn load_session(&self) -> Result<SessionState, SettingsError>;
    pub fn new(dirs: &AppDirs) -> Self;
    pub fn save(&self, s: &Settings) -> Result<(), SettingsError>;
    pub fn save_secrets(&self, s: &Secrets) -> Result<(), SettingsError>;
    pub fn save_session(&self, s: &SessionState) -> Result<(), SettingsError>;
}
pub fn user_agent() -> String;
pub mod fsx {
    pub fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()>;
    pub fn atomic_write_with(path: &Path, bytes: &[u8], retry: Retry) -> io::Result<()>;
    pub fn replace_with_retry(tmp: &Path, dst: &Path, retry: Retry) -> io::Result<()>;
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub enum Retry { Standard, None }
}
```

---

## cb-spell

```rust
pub const BUNDLED_LANGUAGE: &str;
pub const MAX_SUGGESTIONS: usize;
pub struct Speller { .. }
impl Speller {
    pub fn check_paragraph(&self, paragraph: &str) -> Arc<[Range<usize>]>;
    pub fn knows(&self, word: &str) -> bool;
    pub fn learn(&self, word: &str) -> io::Result<()>;
    pub fn load(aff: &str, dic: &str, user_dict: PathBuf) -> Result<Self, SpellError>;
    pub fn load_bundled(user_dict: PathBuf) -> Result<Self, SpellError>;
    pub fn load_paths(aff: &Path, dic: &Path, user_dict: PathBuf) -> Result<Self, SpellError>;
    pub fn suggest(&self, word: &str) -> Vec<String>;
}
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SpellError { Io(String), Dictionary(String) }
impl From<io::Error> for SpellError {}
```

---

## cb-store

```rust
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Added { pub notes: u64, pub dialogues: u64 }
#[derive(Clone, Copy, Debug)]
pub struct AppMeta<'a> { .. }
impl AppMeta<'_> {
    pub async fn get(&self, key: String) -> Result<Option<String>, StoreError>;
    pub async fn set(&self, key: String, value: String) -> Result<(), StoreError>;
}
#[derive(Clone, Copy, Debug)]
pub struct Books<'a> { .. }
impl Books<'_> {
    pub async fn all(&self) -> Result<Vec<BookFile>, StoreError>;
    pub async fn delete_mark(&self, id: BookMarkId, deleted: bool) -> Result<(), StoreError>;
    pub async fn found(&self, id: BookId, path: PathBuf) -> Result<BookFile, StoreError>;
    pub async fn keep_mark(&self, m: BookMark) -> Result<(), StoreError>;
    pub async fn leave(&self, id: BookId, page: u32, place: f32, zoom: f32) -> Result<(), StoreError>;
    pub async fn marks(&self, book: BookId) -> Result<Vec<BookMark>, StoreError>;
    pub async fn name(&self, id: BookId, title: Option<String>, author: Option<String>) -> Result<(), StoreError>;
    pub async fn one(&self, id: BookId) -> Result<BookFile, StoreError>;
    pub async fn open(&self, path: PathBuf) -> Result<BookFile, StoreError>;
}
#[derive(Debug)]
pub struct CaptureJournal { .. }
impl CaptureJournal {
    pub fn append(&mut self, c: &Capture) -> io::Result<u64>;
    pub fn compact(&mut self) -> io::Result<()>;
    pub fn mark_committed(&mut self, seq: u64) -> io::Result<()>;
    pub fn open(dir: &Path) -> io::Result<Self>;
    pub fn replayable(&self, since: Option<Timestamp>) -> io::Result<Vec<(u64, Capture)>>;
}
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CitationRef {
    pub entry: EntryId,
    pub resource: Option<ResourceId>,
    pub kind: InsertKind,
    pub cite_key: Option<String>,
}
#[derive(Clone, Copy, Debug)]
pub struct Collections<'a> { .. }
impl Collections<'_> {
    pub async fn add(&self, c: CollectionId, e: EntryId) -> Result<(), StoreError>;
    pub async fn create(&self, name: String, kind: CollectionKind) -> Result<CollectionId, StoreError>;
    pub async fn folio(&self, d: DocId) -> Result<Folio, StoreError>;
    pub async fn folio_for_doc(&self, d: DocId) -> Result<CollectionId, StoreError>;
    pub async fn list(&self) -> Result<Vec<CollectionView>, StoreError>;
    pub async fn remove(&self, c: CollectionId) -> Result<(), StoreError>;
    pub async fn remove_entry(&self, c: CollectionId, e: EntryId) -> Result<(), StoreError>;
    pub async fn rename(&self, c: CollectionId, name: String) -> Result<(), StoreError>;
    pub async fn reorder(&self, c: CollectionId, e: EntryId, after: Option<EntryId>) -> Result<(), StoreError>;
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CopiedDatabase { pub notes: u64, pub rows: u64 }
pub fn copy_database(from: &Path, to: &Path) -> Result<CopiedDatabase, StoreError>;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CourseRow {
    pub id: CourseId,
    pub key: String,
    pub at: Option<(String, Option<String>)>,
    pub has_before: bool,
    pub updated_at: Timestamp,
    pub deleted_at: Option<Timestamp>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DialogueMetaPatch {
    pub title: Option<String>,
    pub archived: Option<bool>,
    pub challenge: Option<Challenge>,
    pub use_book: Option<bool>,
    pub mode: Option<DialogueMode>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct DialogueRecord {
    pub summary: DialogueSummary,
    pub seed: Seed,
    pub seed_text: String,
    pub system_prompt: String,
    pub context_block: Option<String>,
    pub challenge: Challenge,
    pub use_book: bool,
    pub archived: bool,
    pub deleted_at: Option<Timestamp>,
    pub model: Option<String>,
    pub turns: Vec<(Turn, Option<TurnId>)>,
    pub state_json: String,
    pub ledger_json: String,
    pub ledger_through: u32,
    pub folded_through: u32,
}
#[derive(Clone, Copy, Debug)]
pub struct Dialogues<'a> { .. }
impl Dialogues<'_> {
    pub async fn append_turn(&self, d: DialogueId, t: Turn) -> Result<(), StoreError>;
    pub async fn checkpoint_turn(&self, t: TurnId, content: String, thinking: Option<String>) -> Result<(), StoreError>;
    pub async fn create(&self, d: NewDialogue) -> Result<DialogueId, StoreError>;
    pub async fn finish_turn(&self, t: TurnId, content: String, thinking: Option<String>, status: TurnStatus, metrics: Option<GenMetrics>, problem: Option<String>) -> Result<bool, StoreError>;
    pub async fn list(&self, q: DialogueQuery) -> Result<Page<DialogueSummary>, StoreError>;
    pub async fn load(&self, d: DialogueId) -> Result<Option<DialogueRecord>, StoreError>;
    pub async fn purge(&self, ids: Vec<DialogueId>) -> Result<Vec<DialogueId>, StoreError>;
    pub async fn remove_if_empty(&self, d: DialogueId) -> Result<bool, StoreError>;
    pub async fn reopen_turn(&self, t: TurnId) -> Result<(), StoreError>;
    pub async fn repair_interrupted(&self) -> Result<u32, StoreError>;
    pub async fn replace_from(&self, d: DialogueId, from_n: u32, t: Turn) -> Result<(), StoreError>;
    pub async fn restore(&self, d: DialogueId) -> Result<(), StoreError>;
    pub async fn save_state(&self, d: DialogueId, mode: DialogueMode, state_json: String) -> Result<(), StoreError>;
    pub async fn set_system_prompt(&self, d: DialogueId, system_prompt: String, context_block: Option<String>, folded_through: u32) -> Result<(), StoreError>;
    pub async fn supersede(&self, d: DialogueId, from_n: u32, by: Option<TurnId>) -> Result<u32, StoreError>;
    pub async fn trash(&self, d: DialogueId) -> Result<(), StoreError>;
    pub async fn trashed(&self) -> Result<Vec<TrashedDialogue>, StoreError>;
    pub async fn update_meta(&self, d: DialogueId, p: DialogueMetaPatch) -> Result<DialogueSummary, StoreError>;
}
#[derive(Clone, Copy, Debug)]
pub struct Docs<'a> { .. }
impl Docs<'_> {
    pub async fn all(&self) -> Result<Vec<ListedDoc>, StoreError>;
    pub async fn beside(&self, doc: DocId) -> Result<Vec<Beside>, StoreError>;
    pub async fn by_id(&self, doc: DocId) -> Result<Option<DocMeta>, StoreError>;
    pub async fn by_path(&self, path: PathBuf) -> Result<Option<DocMeta>, StoreError>;
    pub async fn cuttings(&self, doc: DocId) -> Result<Vec<Cutting>, StoreError>;
    pub async fn forget_path(&self, path: PathBuf) -> Result<Vec<DocId>, StoreError>;
    pub async fn forget_recent(&self, doc: DocId) -> Result<(), StoreError>;
    pub async fn in_the_way(&self, from: PathBuf, to: PathBuf) -> Result<Vec<DocMeta>, StoreError>;
    pub async fn index_found(&self, doc: DocId, title: String, body: String, words: u32, changed_at: Timestamp) -> Result<(), StoreError>;
    pub async fn index_text(&self, doc: DocId, title: String, body: String) -> Result<(), StoreError>;
    pub async fn keep_beside(&self, it: Beside) -> Result<(), StoreError>;
    pub async fn keep_version(&self, doc: DocId, body: String, reason: String) -> Result<Option<i64>, StoreError>;
    pub async fn last_texts(&self, docs: Vec<DocId>) -> Result<HashMap<DocId, String>, StoreError>;
    pub async fn list_found(&self, found: Vec<FoundDoc>) -> Result<usize, StoreError>;
    pub async fn mark_beside(&self, id: BesideId, deleted: bool) -> Result<DocId, StoreError>;
    pub async fn mark_cutting(&self, id: CuttingId, deleted: bool) -> Result<(), StoreError>;
    pub async fn move_path(&self, from: PathBuf, to: PathBuf) -> Result<Vec<(DocId, PathBuf, PathBuf)>, StoreError>;
    pub async fn note_texts(&self, doc: DocId) -> Result<Vec<(EntryId, String)>, StoreError>;
    pub async fn put_aside(&self, doc: DocId, text: String) -> Result<Cutting, StoreError>;
    pub async fn recent(&self, limit: u32) -> Result<Vec<(DocMeta, Timestamp)>, StoreError>;
    pub async fn reconcile_citations(&self, doc: DocId, present: Vec<CitationRef>) -> Result<(), StoreError>;
    pub async fn record_citation(&self, doc: DocId, payload: InsertPayload) -> Result<(), StoreError>;
    pub async fn retitle(&self, doc: DocId, title: String) -> Result<(), StoreError>;
    pub async fn set_where_stopped(&self, doc: DocId, note: Option<String>) -> Result<(), StoreError>;
    pub async fn snapshot(&self, doc: DocId, body: String, reason: String) -> Result<i64, StoreError>;
    pub async fn snapshot_text(&self, doc: DocId, id: i64) -> Result<Option<String>, StoreError>;
    pub async fn snapshots(&self, doc: DocId) -> Result<Vec<SnapshotMeta>, StoreError>;
    pub async fn touch_opened(&self, doc: DocId) -> Result<(), StoreError>;
    pub async fn upsert(&self, path: PathBuf, title: String, words: u32) -> Result<DocMeta, StoreError>;
    pub async fn uses(&self, doc: DocId) -> Result<Vec<(CitationRef, Option<String>)>, StoreError>;
    pub async fn where_stopped(&self, doc: DocId) -> Result<Option<String>, StoreError>;
    pub fn key(path: &Path) -> String;
    pub fn path_after(path: &Path, from: &Path, to: &Path) -> Option<PathBuf>;
}
#[derive(Clone, Debug)]
pub struct DraftStore { .. }
impl DraftStore {
    pub fn load(&self) -> io::Result<Option<DraftCapture>>;
    pub fn new(dir: &Path) -> Self;
    pub fn save(&self, d: Option<&DraftCapture>) -> io::Result<()>;
}
#[derive(Clone, Copy, Debug)]
pub struct Entries<'a> { .. }
impl Entries<'_> {
    pub async fn add_original(&self, id: EntryId, text: String, author: TextAuthor) -> Result<u32, StoreError>;
    pub async fn apply_model_metadata(&self, id: EntryId, a: &Analysis) -> Result<EntrySummary, StoreError>;
    pub async fn as_earlier(&self, id: EntryId) -> Result<Option<EarlierNote>, StoreError>;
    pub async fn blocked_tags(&self, id: EntryId) -> Result<Vec<String>, StoreError>;
    pub async fn create(&self, c: Capture, heuristic_kind: EntryKind, title: String) -> Result<EntrySummary, StoreError>;
    pub async fn create_from_capture(&self, c: Capture, journal_seq: u64, heuristic_kind: EntryKind, title: String) -> Result<EntrySummary, StoreError>;
    pub async fn create_insights(&self, all: Vec<InsightCapture>) -> Result<Vec<EntrySummary>, StoreError>;
    pub async fn delete(&self, id: EntryId, mode: DeleteMode) -> Result<(), StoreError>;
    pub async fn detail(&self, id: EntryId) -> Result<Option<EntryDetail>, StoreError>;
    pub async fn facets(&self, q: EntryQuery) -> Result<Facets, StoreError>;
    pub async fn follow_text(&self, id: EntryId, title: String, source: Option<(StatedSource, StatedSource)>) -> Result<(), StoreError>;
    pub async fn gathered(&self, question: EntryId) -> Result<Vec<EntrySummary>, StoreError>;
    pub async fn insert_refinement(&self, r: Refinement) -> Result<(), StoreError>;
    pub async fn latest_analysis(&self, id: EntryId) -> Result<Option<Analysis>, StoreError>;
    pub async fn leave_out(&self, question: EntryId, entry: EntryId, out: bool) -> Result<(), StoreError>;
    pub async fn links(&self, id: EntryId) -> Result<Vec<RelatedEntry>, StoreError>;
    pub async fn merge(&self, keep: EntryId, absorb: EntryId) -> Result<(), StoreError>;
    pub async fn not_judged(&self, question: EntryId, version: u32, near: Vec<EntryId>, limit: usize) -> Result<Vec<EntrySummary>, StoreError>;
    pub async fn originals(&self, id: EntryId) -> Result<Vec<OriginalText>, StoreError>;
    pub async fn patch(&self, id: EntryId, p: EntryPatch) -> Result<EntrySummary, StoreError>;
    pub async fn purge(&self, ids: Vec<EntryId>) -> Result<Vec<EntryId>, StoreError>;
    pub async fn purge_deleted_older_than(&self, days: u32) -> Result<u32, StoreError>;
    pub async fn put_analysis(&self, id: EntryId, a: Analysis) -> Result<(), StoreError>;
    pub async fn put_attribution(&self, id: EntryId, a: QuoteAttribution) -> Result<(), StoreError>;
    pub async fn put_judged(&self, question: EntryId, version: u32, judged: Vec<(EntryId, u8)>) -> Result<(), StoreError>;
    pub async fn put_links(&self, id: EntryId, links: Vec<(EntryId, LinkKind, f32)>) -> Result<(), StoreError>;
    pub async fn put_to(&self, question: EntryId, entry: EntryId) -> Result<(), StoreError>;
    pub async fn query(&self, q: EntryQuery) -> Result<Page<EntrySummary>, StoreError>;
    pub async fn resolve_cite_key(&self, key: String) -> Result<Option<CiteTargetView>, StoreError>;
    pub async fn set_display_refinement(&self, id: EntryId, r: Option<RefinementId>) -> Result<(), StoreError>;
    pub async fn set_headline(&self, id: EntryId, pref: HeadlinePref) -> Result<(), StoreError>;
    pub async fn set_status(&self, id: EntryId, s: EntryStatus) -> Result<(), StoreError>;
    pub async fn summary(&self, id: EntryId) -> Result<Option<EntrySummary>, StoreError>;
    pub async fn tag_vocabulary(&self, limit: u32) -> Result<Vec<String>, StoreError>;
    pub async fn texts_kept_of(&self, dialogue: DialogueId) -> Result<Vec<String>, StoreError>;
    pub async fn touch_seen(&self, id: EntryId) -> Result<(), StoreError>;
    pub async fn trashed(&self) -> Result<Vec<(EntryId, String, Timestamp)>, StoreError>;
    pub async fn unseen_longest(&self, before: Timestamp, not: Option<EntryId>, limit: u32) -> Result<Vec<EarlierNote>, StoreError>;
    pub async fn wording(&self, id: EntryId) -> Result<Option<(u32, String)>, StoreError>;
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoundDoc {
    pub id: DocId,
    pub path: PathBuf,
    pub title: String,
    pub changed_at: Timestamp,
}
#[derive(Clone, Copy, Debug)]
pub struct Lessons<'a> { .. }
impl Lessons<'_> {
    pub async fn add(&self, id: CourseId, key: String, source: String) -> Result<bool, StoreError>;
    pub async fn add_essay(&self, doc: DocId, place: LessonPlace) -> Result<(), StoreError>;
    pub async fn all(&self) -> Result<Vec<CourseRow>, StoreError>;
    pub async fn get(&self, id: CourseId) -> Result<Option<CourseRow>, StoreError>;
    pub async fn leave_off(&self, id: CourseId, chapter: String, idea: Option<String>) -> Result<(), StoreError>;
    pub async fn made_from(&self, course: CourseId) -> Result<Vec<StoredWork>, StoreError>;
    pub async fn place_of(&self, what: WorkRef) -> Result<Option<LessonPlace>, StoreError>;
    pub async fn purge(&self, ids: Vec<CourseId>) -> Result<Vec<CourseId>, StoreError>;
    pub async fn replace(&self, id: CourseId, key: String, source: String, at: Option<(String, Option<String>)>) -> Result<bool, StoreError>;
    pub async fn restore(&self, id: CourseId) -> Result<bool, StoreError>;
    pub async fn set_aside(&self, doc: DocId, notes: Vec<EntryId>) -> Result<(), StoreError>;
    pub async fn set_aside_for(&self, doc: DocId) -> Result<Vec<EntryId>, StoreError>;
    pub async fn source(&self, id: CourseId) -> Result<Option<(CourseRow, String)>, StoreError>;
    pub async fn source_before(&self, id: CourseId) -> Result<Option<String>, StoreError>;
    pub async fn trash(&self, id: CourseId) -> Result<(), StoreError>;
    pub async fn trashed(&self) -> Result<Vec<CourseRow>, StoreError>;
    pub async fn with_key(&self, key: String) -> Result<Option<CourseId>, StoreError>;
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListedDoc { pub meta: DocMeta, pub listed: bool, pub in_search: bool }
#[derive(Clone, Copy, Debug)]
pub struct Maintenance<'a> { .. }
impl Maintenance<'_> {
    pub async fn backup_to(&self, path: PathBuf) -> Result<(), StoreError>;
    pub async fn optimize(&self) -> Result<(), StoreError>;
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewDialogue {
    pub id: DialogueId,
    pub mode: DialogueMode,
    pub title: String,
    pub seed: Seed,
    pub seed_text: String,
    pub system_prompt: String,
    pub context_block: Option<String>,
    pub challenge: Challenge,
    pub use_book: bool,
    pub model: Option<String>,
    pub state_json: String,
}
pub fn prepare_import(from: &Path, work: &Path) -> Result<PathBuf, StoreError>;
#[derive(Clone, Copy, Debug)]
pub struct QueryLogRepo<'a> { .. }
impl QueryLogRepo<'_> {
    pub async fn append(&self, entry: Option<EntryId>, rec: QueryLogEntry) -> Result<(), StoreError>;
    pub async fn for_entry(&self, id: EntryId) -> Result<Vec<QueryLogEntry>, StoreError>;
}
#[derive(Clone, Copy, Debug)]
pub struct ReadingList<'a> { .. }
impl ReadingList<'_> {
    pub async fn all(&self) -> Result<Vec<ReadingItem>, StoreError>;
    pub async fn put(&self, item: ReadingItem) -> Result<ResourceId, StoreError>;
    pub async fn remove(&self, id: ResourceId) -> Result<(), StoreError>;
}
pub fn refuse_newer(path: &Path) -> Result<(), StoreError>;
#[derive(Clone, Copy, Debug)]
pub struct Resources<'a> { .. }
impl Resources<'_> {
    pub async fn cite_key(&self, entry: EntryId, res: ResourceId) -> Result<String, StoreError>;
    pub async fn for_entry(&self, entry: EntryId) -> Result<Vec<RankedResource>, StoreError>;
    pub async fn get(&self, res: ResourceId) -> Result<Option<Resource>, StoreError>;
    pub async fn set_state(&self, entry: EntryId, res: ResourceId, s: SuggestionState) -> Result<(), StoreError>;
    pub async fn upsert_ranked(&self, entry: EntryId, run: RunId, ranked: Vec<RankedResource>) -> Result<Vec<ResourceId>, StoreError>;
}
#[derive(Clone, Copy, Debug)]
pub struct Search<'a> { .. }
impl Search<'_> {
    pub async fn entries_bm25(&self, fts_query: String, limit: u32) -> Result<Vec<(EntryId, f32)>, StoreError>;
    pub async fn essays_with(&self, words: Vec<String>, not: Option<DocId>, limit: u32) -> Result<Vec<DocMeta>, StoreError>;
    pub async fn everything(&self, q: String, limit: u32) -> Result<Vec<SearchHit>, StoreError>;
    pub async fn having(&self, what: Vec<Shared>) -> Result<(u32, Vec<Vec<EntryId>>), StoreError>;
    pub async fn idf(&self, terms: Vec<String>) -> Result<Vec<(String, f32)>, StoreError>;
    pub async fn telling(&self, words: Vec<String>) -> Result<Vec<(String, f32)>, StoreError>;
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shared { Word(String), Tag(String) }
#[derive(Clone, Copy, Debug)]
pub struct SourceCacheRepo<'a> { .. }
impl SourceCacheRepo<'_> {
    pub async fn budget_today(&self, source: SourceId) -> Result<Option<(f64, Option<f64>)>, StoreError>;
    pub async fn gc(&self) -> Result<u32, StoreError>;
    pub async fn get(&self, source: SourceId, key: String) -> Result<Option<Vec<u8>>, StoreError>;
    pub async fn put(&self, source: SourceId, key: String, body: Vec<u8>, ttl: Duration) -> Result<(), StoreError>;
    pub async fn record_spend(&self, source: SourceId, cost_usd: f64, remaining_usd: Option<f64>) -> Result<(), StoreError>;
}
#[derive(Clone, Copy, Debug)]
pub struct Stages<'a> { .. }
impl Stages<'_> {
    pub async fn get(&self, entry: EntryId) -> Result<Vec<StageView>, StoreError>;
    pub async fn is_done(&self, entry: EntryId, stage: Stage, idem_key: &str) -> Result<bool, StoreError>;
    pub async fn links_are_behind(&self) -> Result<bool, StoreError>;
    pub async fn resumable(&self) -> Result<Vec<(EntryId, Stage)>, StoreError>;
    pub async fn set(&self, entry: EntryId, original_version: u32, stage: Stage, state: StageState, idem_key: String) -> Result<(), StoreError>;
    pub async fn to_link(&self, all: bool) -> Result<Vec<EntryId>, StoreError>;
}
#[derive(Clone)]
pub struct Store { .. }
impl Store {
    #[cfg(any(test, feature = "test-util"))] pub fn open_temp() -> Result<(Store, tempfile::TempDir), StoreError>;
    pub async fn add_from(&self, copy: PathBuf) -> Result<Added, StoreError>;
    pub async fn close(&self, budget: Duration) -> Result<(), StoreError>;
    pub fn books(&self) -> crate::repo::Books<'_>;
    pub fn cache(&self) -> SourceCacheRepo<'_>;
    pub fn collections(&self) -> Collections<'_>;
    pub fn dialogues(&self) -> Dialogues<'_>;
    pub fn docs(&self) -> Docs<'_>;
    pub fn entries(&self) -> Entries<'_>;
    pub fn lessons(&self) -> crate::repo::Lessons<'_>;
    pub fn maint(&self) -> Maintenance<'_>;
    pub fn meta(&self) -> AppMeta<'_>;
    pub fn open(path: &Path, opts: StoreOptions) -> Result<Store, StoreError>;
    pub fn query_log(&self) -> QueryLogRepo<'_>;
    pub fn reading_list(&self) -> crate::repo::ReadingList<'_>;
    pub fn resources(&self) -> Resources<'_>;
    pub fn search(&self) -> Search<'_>;
    pub fn stages(&self) -> Stages<'_>;
    pub fn vectors(&self) -> Vectors<'_>;
}
impl fmt::Debug for Store {}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredWork {
    pub what: WorkRef,
    pub place: LessonPlace,
    pub title: String,
    pub created_at: Timestamp,
    pub path: Option<PathBuf>,
    pub said: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StoreError {
    Sqlite(String),
    Immutable,
    NotFound,
    Migration { from: u32, to: u32, msg: String },
    NewerSchema { found: u32, supported: u32 },
    Internal(String),
    Closed,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoreOptions {
    pub readers: usize,
    pub busy_timeout: Duration,
    pub synchronous_full: bool,
}
impl Default for StoreOptions {}
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum VecOwner {
    Original { entry: EntryId, version: u32 },
    Refinement(RefinementId),
    Resource(ResourceId),
    Tag(String),
}
impl VecOwner { pub fn kind(&self) -> VecOwnerKind; }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VecOwnerKind { Original, Refinement, Resource, Tag }
impl VecOwnerKind { pub const ALL: [Self; 4]; }
#[derive(Clone, Copy, Debug)]
pub struct Vectors<'a> { .. }
impl Vectors<'_> {
    pub async fn load_all(&self, kind: VecOwnerKind, model: String, dims: u32) -> Result<Vec<(VecOwner, Vec<f32>)>, StoreError>;
    pub async fn missing(&self, kind: VecOwnerKind, model: String, dims: u32, limit: u32) -> Result<Vec<(VecOwner, String)>, StoreError>;
    pub async fn put(&self, owner: VecOwner, model: String, dims: u32, v: Vec<f32>, text_hash: u64) -> Result<(), StoreError>;
}
pub mod fts {
    pub fn sanitize(user: &str) -> Option<String>;
    pub const SNIPPET_END: char;
    pub const SNIPPET_START: char;
}
```

---

## cb-testkit

```rust
pub fn assert_no_unapproved_foreign_eviction(evictions: &[(usize, String, EvictionKind)], approved: &[String]);
pub fn assert_ollama_invariants(reqs: &[RecordedRequest]);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EvictionKind { KeepAliveZero, Reload, LruOrVram }
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FakeFootprint {
    pub model: String,
    pub num_ctx: u32,
    pub size: u64,
    pub size_vram: u64,
    pub size_vram_shared: Option<u64>,
    pub decode_tok_s: Option<f32>,
    pub decode_tok_s_busy: Option<f32>,
    pub prefill_tok_s: Option<f32>,
    pub load_ms: Option<u64>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FakeLoaded {
    pub name: String,
    pub size: u64,
    pub size_vram: u64,
    pub context_length: u32,
    pub expires_at: Option<String>,
    pub foreign: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub struct FakeModel {
    pub name: String,
    pub size: u64,
    pub capabilities: Vec<String>,
    pub thinking_values: Vec<serde_json::Value>,
}
pub struct FakeOllama { .. }
impl FakeOllama {
    pub async fn start(script: OllamaScript) -> Self;
    pub fn add_loaded(&self, model: FakeLoaded);
    pub fn base_url(&self) -> String;
    pub fn disconnects(&self) -> u32;
    pub fn foreign_evictions(&self) -> Vec<(usize, String, EvictionKind)>;
    pub fn remove_loaded(&self, name: &str);
    pub fn requests(&self) -> Vec<RecordedRequest>;
    pub fn set_available(&self, up: bool);
    pub fn set_footprints(&self, footprints: Vec<FakeFootprint>);
    pub fn set_loaded(&self, models: Vec<FakeLoaded>);
}
impl fmt::Debug for FakeOllama {}
pub struct FakeScholar { .. }
impl FakeScholar {
    pub async fn start() -> Self;
    pub fn base_urls(&self) -> BTreeMap<SourceId, String>;
    pub fn clear_faults(&self, source: SourceId);
    pub fn hits(&self) -> Vec<(SourceId, String)>;
    pub fn inject(&self, source: SourceId, fault: Fault);
    pub fn set_header(&self, source: SourceId, name: &str, value: &str);
}
impl fmt::Debug for FakeScholar {}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault { RateLimited { retry_after_s: u32 }, ServerError, Latency(Duration), Malformed }
pub fn fixture(rel: &str) -> Vec<u8>;
#[derive(Clone, Debug, PartialEq)]
pub struct OllamaScript {
    pub version: String,
    pub models: Vec<FakeModel>,
    pub replies: Vec<(String, Vec<ScriptedReply>)>,
    pub tokens_per_s: f32,
    pub prefix_cache: bool,
    pub gpu_discovery_delay: Duration,
    pub max_loaded: u32,
    pub vram_bytes: u64,
}
impl Default for OllamaScript {}
#[derive(Clone, Debug, PartialEq)]
pub struct RecordedRequest { pub path: String, pub body: serde_json::Value, pub at: Instant }
#[derive(Clone, Debug, PartialEq)]
pub enum ScriptedReply {
    Content(String),
    WithThinking { thinking: String, content: String },
    Length(String),
    MidStreamError(String),
    DisconnectAfter(usize),
    ContextOverflow,
    Delay(Duration),
}
```

---

## cb-text

```rust
pub mod capture {
    #[derive(Clone, Debug, PartialEq, Eq, Hash)]
    pub struct CaptureChip { pub label: String, pub span: Range<usize>, pub kind: ChipKind }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub enum ChipKind { Kind, Author, Work, Locator, Tag, Private }
    pub fn heuristic_kind(text: &str) -> EntryKind;
    pub fn normalize_for_dupe(text: &str) -> String;
    pub fn parse_capture(raw: &str) -> ParsedCapture;
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct ParsedCapture {
        pub text: String,
        pub kind: Option<EntryKind>,
        pub quote_span: Option<Range<usize>>,
        pub author: Option<String>,
        pub work: Option<String>,
        pub locator: Option<String>,
        pub tags: Vec<String>,
        pub private: bool,
        pub chips: Vec<CaptureChip>,
    }
}
pub mod cite {
    pub fn base_key(author: Option<&str>, work: Option<&str>, locator: Option<&str>, year: Option<i32>, title: &str) -> String;
    pub fn book_key(base: &str, n: u32) -> String;
    pub fn is_book_key(key: &str) -> bool;
    pub fn label_keys(label: &str) -> impl Iterator<Item = &str>;
}
pub mod foreign {
    pub fn foreign_parts(text: &str, lang: &str) -> Vec<Range<usize>>;
}
pub mod lessons {
    pub fn answer(q: &LessonQuestion) -> Option<String>;
    pub fn compare(old: &Course, new: &Course) -> (u32, u32, u32);
    pub fn current_question<'s>(seed: &'s LessonSeed, turns: &[Turn]) -> Option<&'s LessonQuestion>;
    pub fn decode(bytes: &[u8]) -> Result<String, LessonProblem>;
    pub fn essay_title(question: &str) -> Option<String>;
    pub fn follow(course: &Course, place: &LessonPlace) -> Option<LessonRef>;
    pub const HINT_ASKED: &str;
    pub fn hint_to_give<'s>(seed: &'s LessonSeed, turns: &[Turn]) -> Option<&'s str>;
    pub const HOW_TO: &str;
    #[derive(Clone, Copy, Debug)]
    pub struct Included { pub title: &'static str, pub text: &'static str }
    pub const INCLUDED: &[Included];
    pub fn last_question<'s>(seed: &'s LessonSeed, turns: &[Turn]) -> Option<&'s LessonQuestion>;
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct LessonsRead {
        pub course: Option<Course>,
        pub problems: Vec<LessonProblem>,
        pub work: String,
        pub author: String,
        pub chapters: u32,
    }
    pub const MOST_BYTES: usize;
    pub const NEXT_ASKED: &str;
    pub fn next_question<'s>(seed: &'s LessonSeed, turns: &[Turn]) -> Option<&'s LessonQuestion>;
    pub fn now(seed: &LessonSeed, turns: &[Turn]) -> LessonNow;
    pub fn now_at(course: &Course, place: &LessonPlace) -> LessonPlace;
    pub fn place_of(course: &Course, at: &LessonRef) -> Option<LessonPlace>;
    pub fn read(text: &str) -> LessonsRead;
    pub fn said_to_it(seed: &LessonSeed, turns: &[Turn], now: &str, most: usize) -> Vec<String>;
    pub fn same_book(a: &Course, b: &Course) -> bool;
    pub fn seed(course: &Course, at: &LessonRef) -> Option<LessonSeed>;
    pub fn stored(text: &str) -> Course;
}
pub mod md {
    pub fn cite_keys(text: &str) -> Vec<(String, Range<usize>)>;
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub struct Counts {
        pub words: u32,
        pub chars: u32,
        pub paragraphs: u32,
        pub reading_minutes: u32,
    }
    pub fn counts(text: &str) -> Counts;
    pub fn entry_links(text: &str) -> Vec<(EntryId, Range<usize>)>;
    #[derive(Clone, Debug, PartialEq, Eq, Hash)]
    pub struct Heading { pub level: u8, pub text: String, pub offset: usize }
    pub fn is_video_time(title: &str, url: &str) -> bool;
    pub fn note_labels(text: &str) -> Vec<String>;
    pub fn outline(text: &str) -> Vec<Heading>;
    pub fn paragraphs(text: &str) -> Vec<Range<usize>>;
    pub fn strip_markup(text: &str) -> String;
}
pub mod pair {
    pub fn canonical_pair(a: EntryId, b: EntryId) -> (EntryId, EntryId);
    pub fn pick_unrelated_pair(entries: &[EntrySummary], seen: &[(EntryId, EntryId)], salt: u64) -> Option<(usize, usize)>;
}
pub mod passage {
    pub fn clean_title(title: &str, window: bool) -> String;
    pub const MOST: usize;
    pub fn passage(s: &Selected) -> Option<Passage>;
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct Selected {
        pub text: String,
        pub title: Option<String>,
        pub window: String,
        pub address: Option<String>,
    }
}
pub mod premises {
    pub fn numbered<'a>(md: &'a str, after: &str) -> Cow<'a, str>;
}
pub mod query {
    #[derive(Clone, Debug, PartialEq, Eq, Hash)]
    pub struct FilterChip { pub label: String, pub span: Range<usize>, pub negated: bool }
    pub fn parse_query(raw: &str, now: Timestamp) -> (EntryQuery, Vec<FilterChip>);
    pub fn render_query(q: &EntryQuery) -> String;
}
pub mod quotation {
    pub fn is_year(s: &str) -> bool;
    pub fn marked(text: &str) -> Option<Range<usize>>;
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Quotation {
        pub words: Range<usize>,
        pub whole: bool,
        pub author: Option<String>,
        pub work: Option<String>,
        pub place: Option<String>,
        pub address: Option<String>,
    }
    impl Quotation {
        pub fn place_or_address(&self) -> Option<String>;
        pub fn source(&self) -> Option<String>;
        pub fn source_markdown(&self) -> Option<String>;
    }
    pub fn read(text: &str) -> Option<Quotation>;
    pub fn source_in_words(new: &StatedSource, old: &StatedSource, words: Option<&str>) -> Option<String>;
    pub fn split_address(source: &str) -> Option<(&str, &str)>;
    pub fn split_source(line: &str) -> Vec<String>;
    pub fn year_beside(parts: &StatedSource, words: Option<&str>) -> Option<String>;
}
pub mod tokens {
    pub fn content_words(text: &str, lang: &str) -> Vec<String>;
    pub fn expand_contractions(text: &str, lang: &str) -> String;
    pub fn stopwords(lang: &str) -> &'static [&'static str];
    pub fn words(text: &str) -> Vec<&str>;
}
pub mod written {
    #[derive(Clone, Debug)]
    pub struct About { .. }
    impl About {
        pub fn look_in<T: Clone>(&self, essays: &[(T, String)]) -> Vec<Found<T>>;
        pub fn new(passage: &str, weighted: &[(String, f32)]) -> About;
    }
    #[derive(Clone, Debug, PartialEq)]
    pub struct Found<T> { pub essay: T, pub words: String, pub likeness: f32 }
    pub fn letters(text: &str) -> String;
    pub fn one_of_each<T: PartialEq>(found: Vec<Found<T>>, most: usize) -> Vec<Found<T>>;
    pub fn own_paragraphs(essay: &str) -> Vec<String>;
    pub fn sort<T>(found: &mut [Found<T>]);
    pub fn telling_words(passage: &str) -> Vec<String>;
}
```

---

## cb-types

```rust
pub use backup::*;
pub use beside::*;
pub use books::*;
pub use brand::*;
pub use depth::*;
pub use dialogue::*;
pub use docs::*;
pub use entry::*;
pub use essays_folder::*;
pub use events::*;
pub use faith::*;
pub use ids::*;
pub use lessons::*;
pub use llm::*;
pub use opening::*;
pub use reading::*;
pub use resource::*;
pub use settings::*;
pub use shelf::*;
pub use shortcut::Shortcut;
pub use status::*;
pub use title::file_stem_for;
pub use title::title_for_file;
pub use title::title_from_line;
pub use title::UNTITLED;
pub use trash::*;
pub use unsent::*;
pub use validate::*;
pub use versions::Cutting;
pub use versions::kept;
pub use working::*;
pub use written::*;
#[macro_export]
macro_rules! app_name {}
pub mod backup {
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum BackupKind { Daily, ByHand, BeforeRestore, BeforeUpdate }
    #[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Backups {
        pub list: Vec<BackupView>,
        pub folder: PathBuf,
        pub problem: Option<String>,
        pub pending: Option<String>,
        pub restored: Option<Restored>,
    }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct BackupView {
        pub id: String,
        pub kind: BackupKind,
        pub taken_at: Timestamp,
        pub essays: bool,
    }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct BroughtIn { pub notes: u64, pub dialogues: u64 }
    pub fn moment(at: Timestamp, now: Timestamp) -> String;
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Restored {
        pub from: Timestamp,
        pub at: Timestamp,
        pub essays_back: u32,
        pub essays_beside: u32,
        pub essays_failed: u32,
    }
}
pub mod beside {
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Beside {
        pub id: BesideId,
        pub doc: DocId,
        pub kind: BesideKind,
        pub text: String,
        pub about: Option<Quoted>,
        pub standing: Standing,
        pub answer: Option<Quoted>,
        pub follows: bool,
        pub place: i64,
        pub created_at: Timestamp,
    }
    impl Beside {
        pub fn new(doc: DocId, kind: BesideKind, text: String, about: Option<Quoted>, place: i64) -> Self;
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum BesideKind { Remark, Objection, Step }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Quoted { pub words: String, pub at: usize }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum Standing { #[default] Open, Answered, Granted, SetAside }
}
pub mod books {
    pub fn book_of(source: &crate::Resource) -> Option<BookId>;
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct BookFile {
        pub id: BookId,
        pub path: PathBuf,
        pub title: Option<String>,
        pub author: Option<String>,
        pub page: u32,
        pub place: f32,
        pub zoom: f32,
        pub opened_at: Timestamp,
    }
    impl BookFile {
        pub fn as_source(&self) -> crate::Resource;
        pub fn name(&self) -> String;
    }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct BookMark {
        pub id: BookMarkId,
        pub book: BookId,
        pub page: u32,
        pub start: u32,
        pub end: u32,
        pub words: String,
        pub label: String,
        pub created_at: Timestamp,
    }
}
pub mod brand {
    pub const APP_NAME: &str;
}
pub mod depth {
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum Depth { #[default] RightAway, ThinkFirst, ThinkTwice, TakeYourTime }
    impl Depth {
        pub const ALL: [Depth; 4];
        pub const fn blurb(self) -> &'static str;
        pub const fn key(self) -> &'static str;
        pub const fn label(self) -> &'static str;
    }
}
pub mod dialogue {
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum Attention {
        #[default] Idle,
        Writing,
        Composing { dialogue: DialogueId },
        AwaitingReply { dialogue: DialogueId },
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum Challenge { Gentle, Firm, Relentless }
    #[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
    pub struct ContextReport {
        pub num_ctx: u32,
        pub system: u32,
        pub seed: u32,
        pub record: u32,
        pub history: u32,
        pub reserved: u32,
        pub folded_turns: u32,
    }
    #[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    pub struct CritiqueComment {
        pub range: (usize, usize),
        pub quote: String,
        pub issue: CritiqueIssue,
        pub comment: String,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum CritiqueIssue { Premise, Ambiguity, Inference, Counterexample, Support }
    #[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum DialogueControl {
        SwitchMode(DialogueMode),
        SetChallenge(Challenge),
        NextPhase,
        Rename(String),
        Archive(bool),
        SetUseBook(bool),
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum DialogueMode {
        Open,
        Clarify,
        Socratic,
        DevilsAdvocate,
        Steelman,
        Dialectic,
        FiveWhys,
        Feynman,
        PreMortem,
        Analogy,
        EssayCritic,
        Toulmin,
        Crux,
        Quaestio,
        Interlocutor,
    }
    impl DialogueMode {
        pub const ALL: [DialogueMode; 15];
        pub const fn opening_line(self) -> &'static str;
    }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct DialogueQuery {
        pub text: Option<String>,
        pub include_archived: bool,
        pub offset: u32,
        pub limit: u32,
    }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct DialogueSummary {
        pub id: DialogueId,
        pub mode: DialogueMode,
        pub title: String,
        pub turns: u32,
        pub updated_at: Timestamp,
    }
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct DialogueView {
        pub id: DialogueId,
        pub mode: DialogueMode,
        pub title: String,
        pub seed: Seed,
        pub seed_text: String,
        pub turns: Vec<Turn>,
        pub state: ModeStateView,
        pub context: ContextReport,
        #[serde(default)] pub writing: Option<Working>,
        #[serde(default)] pub lesson: Option<crate::LessonNow>,
    }
    #[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct HarvestResult {
        pub insights: Vec<InsightCandidate>,
        pub thesis_suggestion: Option<String>,
        pub open_questions: Vec<String>,
        pub strongest_unanswered_objection: Option<String>,
    }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct InsightCandidate {
        pub statement: String,
        pub kind: InsightKind,
        pub turns: Vec<u32>,
        pub user_words: Option<String>,
    }
    impl InsightCandidate {
        pub fn author(&self) -> TextAuthor;
        pub fn author_with(&self, model: &str) -> TextAuthor;
        pub fn is_among(&self, texts: &[String]) -> bool;
    }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct InsightCapture {
        pub dialogue: DialogueId,
        pub turns: Vec<TurnId>,
        pub kind: InsightKind,
        pub original: String,
        pub author: TextAuthor,
        pub distilled: Option<(String, ModelProvenance)>,
        pub tags: Vec<String>,
        pub seed: Option<EntryId>,
        pub private: bool,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum InsightKind {
        Claim,
        Definition,
        Distinction,
        Objection,
        Question,
        Analogy,
        Example,
        ReadingLead,
    }
    impl InsightKind {
        pub const ALL: [InsightKind; 8];
        pub fn entry_kind(self) -> EntryKind;
    }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum LengthHint { Shorter, #[default] Normal, Longer }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct ModeStateView {
        pub phase: Option<String>,
        pub phases: Vec<String>,
        pub phase_ix: usize,
        pub moves: Vec<(String, String)>,
        pub card: Vec<(String, String)>,
        pub moves_used: Vec<String>,
        pub turn: u32,
        pub challenge: Challenge,
        pub use_book: bool,
    }
    #[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum Seed {
        None,
        Entry(EntryId),
        Selection { doc: DocId, text: String, start: usize },
        Text(String),
        Lesson(Box<crate::LessonSeed>),
    }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct StartDialogue {
        pub mode: DialogueMode,
        pub seed: Seed,
        pub title: Option<String>,
        pub first_message: Option<String>,
        pub challenge: Challenge,
        pub use_book: bool,
        pub depth: Option<Depth>,
    }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct TrashedDialogue { pub dialogue: DialogueSummary, pub deleted_at: Timestamp }
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct Turn {
        pub id: TurnId,
        pub n: u32,
        pub role: TurnRole,
        pub content: String,
        pub sent_content: String,
        pub thinking: Option<String>,
        pub mode: DialogueMode,
        pub move_id: Option<String>,
        pub status: TurnStatus,
        pub model: Option<String>,
        pub metrics: Option<GenMetrics>,
        #[serde(default)] pub problem: Option<String>,
        pub created_at: Timestamp,
    }
    #[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct TurnOptions {
        pub depth: Option<Depth>,
        pub length: LengthHint,
        pub move_id: Option<String>,
        pub steer: Option<String>,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum TurnRole { User, Assistant, Note }
    impl TurnRole { pub const ALL: [TurnRole; 3]; }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum TurnStatus { Streaming, Complete, Partial, Cancelled, Failed, Superseded }
    impl TurnStatus { pub const ALL: [TurnStatus; 6]; }
}
pub mod docs {
    #[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Bibliography { pub works: Vec<WorkCited>, pub written: Vec<String> }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum CiteStyle { AuthorYear, Chicago, Apa, Mla, Pandoc }
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum CiteTargetView { Entry(EntrySummary), Resource { resource: Resource, entry: EntryId } }
    #[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    pub struct DocMeta {
        pub id: DocId,
        pub path: PathBuf,
        pub title: String,
        pub word_count: u32,
        pub updated_at: Timestamp,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum ExportFormat { Markdown, Html, Docx, Pdf }
    impl ExportFormat { pub fn extension(self) -> &'static str; }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct FileText { pub text: String, pub read_only: Option<String>, pub changed: bool }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum InsertFormat {
        BlockQuote,
        InlineQuote,
        CitationKey,
        Link,
        Footnote,
        OwnWords { force_original: bool },
    }
    impl InsertFormat {
        pub const ALL: [InsertFormat; 7];
        pub fn allowed_for_resource(self) -> bool;
        pub fn kind(self) -> InsertKind;
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum InsertKind { Quote, Citation, Link, NoteText }
    impl InsertKind { pub const ALL: [InsertKind; 4]; }
    #[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    pub struct InsertPayload {
        pub target: InsertTarget,
        pub format: InsertFormat,
        pub text: String,
        pub cite_key: Option<String>,
        pub footnote_definition: Option<String>,
        pub warning: Option<String>,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum InsertTarget { Entry(EntryId), Resource { entry: EntryId, resource: ResourceId } }
    #[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    pub struct LibraryNodeView {
        pub path: PathBuf,
        pub name: String,
        pub is_dir: bool,
        pub words: Option<u32>,
        pub cloud_only: bool,
        pub children: Vec<LibraryNodeView>,
    }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct OpenedDoc {
        pub meta: DocMeta,
        pub text: String,
        pub recovery: Option<RecoveryItem>,
        pub read_only: Option<String>,
        pub markdown: bool,
    }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct RecentDoc { pub meta: DocMeta, pub last_opened_at: Timestamp, pub exists: bool }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum RecoveryChoice { Restore, Discard }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct RecoveryItem {
        pub doc: DocId,
        pub path: PathBuf,
        pub journal_text: String,
        pub journal_time: Timestamp,
        pub file_time: Option<Timestamp>,
    }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct SavedDoc { pub meta: DocMeta, pub snapshot: bool }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum SaveReason { Explicit, Autosave, BeforeClose, KeepMine, Restored }
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct SearchHit {
        pub kind: SearchHitKind,
        pub title: String,
        pub snippet: String,
        pub score: f32,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum SearchHitKind {
        Entry(EntryId),
        Doc(DocId),
        Turn { dialogue: DialogueId, turn: TurnId },
    }
    #[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    pub struct SnapshotMeta {
        pub id: i64,
        pub created_at: Timestamp,
        pub reason: String,
        pub words: u32,
    }
    #[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    pub struct SpellConfig {
        pub language: String,
        pub dictionary: Option<(PathBuf, PathBuf)>,
        pub user_dict: PathBuf,
    }
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct Suggestion { pub entry: EntrySummary, pub score: f32, pub why: SuggestionWhy }
    #[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum SuggestionWhy { Semantic, Keyword(Vec<String>), Both }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct WorkCited { pub text: String, pub known_by: Vec<String> }
}
pub mod entry {
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct Analysis {
        pub original_version: u32,
        pub language: String,
        pub kind: EntryKind,
        pub title: String,
        pub quote: Option<QuoteParts>,
        pub entities: Vec<Entity>,
        pub tags: Vec<String>,
        pub domains: Vec<Domain>,
        pub keyword_queries: Vec<String>,
        pub semantic_query: String,
        pub degraded: bool,
        pub provenance: ModelProvenance,
    }
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct AsideNote { pub entry: EntrySummary, pub in_text: bool }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum AuthorBasis { InText, UserStated, WikiquoteVerified, WikidataVerified }
    impl AuthorBasis { pub const ALL: [AuthorBasis; 4]; }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Capture {
        pub id: EntryId,
        pub text: String,
        pub origin: EntryOrigin,
        pub kind_hint: Option<(EntryKind, Provenance)>,
        pub author: Option<String>,
        pub work: Option<String>,
        pub locator: Option<String>,
        pub user_source: Option<String>,
        pub tags: Vec<String>,
        pub private: bool,
        pub enrich: bool,
        pub context: Option<CaptureContext>,
    }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct CaptureContext { pub doc: DocId, pub paragraph: u32, pub doc_title: String }
    #[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(tag = "type", rename_all = "snake_case")]
    pub enum CollectionKind { Manual, Smart { query: String }, Folio { doc: DocId } }
    impl CollectionKind {
        pub const ALL: [CollectionKind; 3];
        pub fn tag(&self) -> &'static str;
    }
    #[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum CollectionRef { Id(CollectionId), Name(String) }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct CollectionView {
        pub id: CollectionId,
        pub name: String,
        pub kind: CollectionKind,
        pub count: u32,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum DeleteMode { Archive, SoftDelete, Restore }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum Domain {
        Philosophy,
        Literature,
        History,
        Religion,
        Psychology,
        Science,
        Technology,
        Politics,
        Economics,
        Art,
        Education,
        Personal,
        Other,
    }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct DraftCapture {
        pub text: String,
        pub kind: Option<EntryKind>,
        pub private: bool,
        pub context: Option<CaptureContext>,
        pub pending_id: Option<EntryId>,
        #[serde(default)] pub source: Option<crate::NoteSource>,
        #[serde(default)] pub passage: Option<crate::Passage>,
        #[serde(default)] pub lesson: Option<crate::LessonPlace>,
        #[serde(default)] pub video: Option<VideoPlace>,
        pub updated_at: Timestamp,
    }
    #[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    pub struct Entity { pub name: String, pub kind: EntityKind }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum EntityKind { Person, Work, Concept, Place, Organization, Event }
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct EntryDetail {
        pub summary: EntrySummary,
        pub originals: Vec<OriginalText>,
        pub refinements: Vec<Refinement>,
        pub analysis: Option<Analysis>,
        pub resources: Vec<RankedResource>,
        pub attribution: Option<QuoteAttribution>,
        pub related: Vec<RelatedEntry>,
        pub stages: Vec<StageView>,
        pub origin: EntryOrigin,
        pub user_source: Option<String>,
        #[serde(default)] pub source: StatedSource,
        pub placements: Vec<Placement>,
        pub headline: HeadlinePref,
        pub near_duplicates: Vec<NearDuplicate>,
        pub sent_to_internet: Vec<QueryLogEntry>,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum EntryKind { Thought, Quote, Excerpt, Question, Observation, Reference, Insight }
    impl EntryKind {
        pub const ALL: [EntryKind; 7];
        pub fn is_verbatim(self) -> bool;
    }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(tag = "type", rename_all = "snake_case")]
    pub enum EntryOrigin {
        QuickCapture,
        GlobalHotkey,
        Clipboard,
        EssaySelection { doc: DocId, start: usize, end: usize },
        Dialogue { dialogue: DialogueId, turns: Vec<TurnId> },
        Import { format: String },
        Lesson { place: crate::LessonPlace },
        Video { at: VideoPlace },
    }
    #[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct EntryPatch {
        pub title: Option<String>,
        pub kind: Option<EntryKind>,
        pub tags_add: Vec<String>,
        pub tags_remove: Vec<String>,
        #[serde(deserialize_with = "crate::serde_util::double_option", skip_serializing_if = "Option::is_none")] pub user_source: Option<Option<String>>,
        #[serde(skip_serializing_if = "Option::is_none")] pub source: Option<StatedSource>,
        pub pinned: Option<bool>,
        pub archived: Option<bool>,
        pub private: Option<bool>,
        pub starred: Option<bool>,
        pub reviewed: Option<bool>,
    }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct EntryQuery {
        pub text: Option<String>,
        pub kinds: Vec<EntryKind>,
        pub tags_all: Vec<String>,
        pub tags_none: Vec<String>,
        pub author: Option<String>,
        pub collection: Option<CollectionRef>,
        pub source: Option<SourceId>,
        pub statuses: Vec<EntryStatus>,
        pub placement: PlacementFilter,
        pub created: Option<(Timestamp, Timestamp)>,
        pub attribution: Option<AttributionStatus>,
        pub flagged_only: bool,
        pub starred: Option<bool>,
        pub private: Option<bool>,
        pub untagged: bool,
        pub inbox: bool,
        pub has_sources: Option<bool>,
        pub has_links: Option<bool>,
        pub archived: Visibility,
        pub trashed: Visibility,
        pub pinned_first: bool,
        pub sort: EntrySort,
        pub dir: SortDir,
        pub offset: u32,
        pub limit: u32,
    }
    impl EntryQuery { pub const DEFAULT_LIMIT: u32; }
    impl Default for EntryQuery {}
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum EntrySort {
        #[default] Created,
        Updated,
        Relevance,
        Title,
        Kind,
        Tags,
        Author,
        Sources,
        Used,
        Status,
        Stale,
    }
    impl EntrySort {
        pub const ALL: [EntrySort; 11];
        pub fn default_dir(self) -> SortDir;
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum EntryStatus { New, Enriching, Ready, Partial, Failed, Waiting }
    impl EntryStatus {
        pub const ALL: [EntryStatus; 6];
        pub fn sort_rank(self) -> u8;
    }
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct EntrySummary {
        pub id: EntryId,
        pub kind: EntryKind,
        pub title: String,
        pub display_text: String,
        pub showing_refinement: bool,
        pub tags: Vec<TagView>,
        pub created_at: Timestamp,
        pub updated_at: Timestamp,
        pub status: EntryStatus,
        pub pinned: bool,
        pub archived: bool,
        pub private: bool,
        pub placed_in_docs: u32,
        pub saved_resources: u32,
        pub resources: u32,
        pub attribution: Option<AttributionStatus>,
        pub flagged: bool,
        pub starred: bool,
        pub insight_kind: Option<crate::dialogue::InsightKind>,
        pub author: Option<String>,
        pub last_seen_at: Option<Timestamp>,
        pub cite_key: String,
        pub in_inbox: bool,
    }
    #[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Facets {
        pub kinds: Vec<(EntryKind, u32)>,
        pub tags: Vec<(String, u32)>,
        pub authors: Vec<(String, u32)>,
        pub statuses: Vec<(EntryStatus, u32)>,
        pub homeless: u32,
    }
    #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
    pub struct Folio { pub id: Option<CollectionId>, pub notes: Vec<AsideNote> }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum HeadlinePref { #[default] Auto, Original, Refinement(RefinementId) }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum LinkKind {
        Semantic,
        Lexical,
        Manual,
        Dialogue,
        Duplicate,
        DerivedFrom,
        Supports,
        Contradicts,
        Elaborates,
        Answers,
    }
    impl LinkKind { pub const ALL: [LinkKind; 10]; }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct ModelProvenance {
        pub model: String,
        pub digest: Option<String>,
        pub prompt_id: String,
        pub prompt_version: u32,
    }
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct NearDuplicate { pub other: EntryId, pub score: f32, pub exact_text: bool }
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct OriginalText {
        pub version: u32,
        pub text: String,
        pub author: TextAuthor,
        pub created_at: Timestamp,
    }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Page<T> { pub items: Vec<T>, pub total: u64, pub offset: u32 }
    impl<T> Page<T> { pub fn empty() -> Self; }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Placement { pub doc: DocId, pub doc_title: String, pub kind: InsertKind }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum PlacementFilter { #[default] Any, Homeless, Placed }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum Provenance { User, Heuristic, Model }
    impl Provenance { pub const ALL: [Provenance; 3]; }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct QueryLogEntry {
        pub source: SourceId,
        pub query: String,
        pub trigger: QueryTrigger,
        pub sent_at: Timestamp,
        pub results: Option<u32>,
        pub from_cache: bool,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum QueryTrigger { Enrichment, UserSearch, InstantWikipedia, Provenance }
    impl QueryTrigger { pub const ALL: [QueryTrigger; 4]; }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct QuoteParts {
        pub text: String,
        pub span: Option<(usize, usize)>,
        pub author: Option<String>,
        pub work: Option<String>,
        pub locator: Option<String>,
        pub author_basis: Option<AuthorBasis>,
        pub author_hint: Option<String>,
    }
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct Refinement {
        pub id: RefinementId,
        pub entry: EntryId,
        pub original_version: u32,
        pub kind: RefinementKind,
        pub text: String,
        pub provenance: Option<ModelProvenance>,
        pub faith: Option<FaithReport>,
        pub status: RefinementStatus,
        pub created_at: Timestamp,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum RefinementKind { Rephrase(RefineStyle), Gloss, UserEdit, Distilled }
    impl RefinementKind {
        pub fn style(self) -> Option<RefineStyle>;
        pub fn tag(self) -> &'static str;
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum RefinementStatus { Ok, Flagged, Rejected }
    impl RefinementStatus { pub const ALL: [RefinementStatus; 3]; }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum RefineStyle { Minimal, Clarify, Concise, Formal, Aphorism, Expand }
    impl RefineStyle {
        pub const ALL: [RefineStyle; 6];
        pub const APHORISM_MAX_WORDS: usize;
        pub fn ratio_bounds(self, original_words: usize) -> (f32, f32);
    }
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct RelatedEntry {
        pub id: EntryId,
        pub title: String,
        pub excerpt: String,
        pub score: f32,
        pub kind: LinkKind,
    }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum SortDir { Asc, #[default] Desc }
    #[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct StatedSource {
        pub author: Option<String>,
        pub work: Option<String>,
        pub place: Option<String>,
    }
    impl StatedSource {
        pub fn in_words(&self) -> Option<String>;
        pub fn tidy(self) -> StatedSource;
    }
    #[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    pub struct TagView { pub name: String, pub provenance: Provenance }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum TextAuthor { User, Model { model: String } }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct VideoPlace { pub name: String, pub address: String }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum Visibility { #[default] Exclude, Include, Only }
}
pub mod essays_folder {
    #[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct EssaysFolder {
        pub now: PathBuf,
        pub next: Option<PathBuf>,
        pub moves: bool,
        pub left: Option<LeftBehind>,
    }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct LeftBehind { pub folder: PathBuf, pub essays: u32 }
}
pub mod events {
    #[derive(Clone, Debug, PartialEq)]
    pub enum CoreEvent {
        System(SystemStatus),
        EntryCreated(EntrySummary),
        EntryUpdated(EntrySummary),
        EntryRemoved(EntryId),
        EntryRestored(EntryId),
        Stage { entry: EntryId, stage: Stage, state: StageState },
        RefinementReady { entry: EntryId, refinement: Refinement },
        Resources { entry: EntryId, resources: Vec<RankedResource>, is_final: bool },
        Related { entry: EntryId, related: Vec<RelatedEntry> },
        TransientSources { job: JobId, resources: Vec<RankedResource>, is_final: bool, reached: bool },
        NearDuplicate { entry: EntryId, dup: NearDuplicate },
        QueryLogged { entry: EntryId, rec: QueryLogEntry },
        Dialogue(DialogueEvent),
        Working { job: JobId, now: Working },
        Notice(UserNotice),
        Question(UserQuestion),
        RecoveryAvailable(Vec<RecoveryItem>),
        SettingsChanged(Arc<Settings>),
        DocMoved { doc: DocId, from: PathBuf, to: PathBuf, title: String, trashed: bool },
        FolderMoved { from: PathBuf, to: PathBuf, trashed: bool },
        BackupsChanged,
        ListsChanged,
        ReadingListChanged,
        LessonsChanged,
        BesideChanged(DocId),
        GatheredChanged(EntryId),
    }
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum DialogueEvent {
        Waiting { dialogue: DialogueId, reason: String },
        TurnStarted { dialogue: DialogueId, turn: TurnId, model: String },
        Working { dialogue: DialogueId, turn: TurnId, now: Working },
        Restarted { dialogue: DialogueId, turn: TurnId },
        Delta { dialogue: DialogueId, turn: TurnId, content: String, thinking: String },
        TurnFinished { dialogue: DialogueId, turn: TurnId, status: TurnStatus, metrics: Option<GenMetrics> },
        StateChanged { dialogue: DialogueId, state: ModeStateView },
        Context { dialogue: DialogueId, report: ContextReport },
        Renamed { dialogue: DialogueId, title: String },
        Trashed { dialogue: DialogueId, deleted: bool },
    }
    pub trait EventSink: Send + Sync {
        fn emit(&self, e: CoreEvent);
    }
}
pub mod faith {
    #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
    pub struct FaithMetrics {
        pub word_ratio: f32,
        pub retention: f32,
        pub novelty: f32,
        pub change_ratio: f32,
        pub cosine: Option<f32>,
    }
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct FaithReport {
        pub passed: bool,
        pub hard_fail: bool,
        pub violations: Vec<Violation>,
        pub metrics: FaithMetrics,
        pub verifier: Option<VerifierVerdict>,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum VerifierVerdict { Same, Minor, Changed }
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum Violation {
        MissingProtected { term: String },
        NegationChanged { before: u32, after: u32 },
        HedgeRemoved { hedges: Vec<String> },
        QuestionLost,
        LengthRatio { ratio: f32, bounds: (f32, f32) },
        LowRetention { retained: f32 },
        HighNovelty { novel: f32 },
        LowSimilarity { cosine: f32 },
        Dropped { items: Vec<String> },
        Added { items: Vec<String> },
        CertaintyChanged,
    }
}
pub mod ids {
    id!(EntryId, RefinementId, ResourceId, DialogueId, TurnId, CourseId, DocId, JobId, RunId, CollectionId, QuestionId, CuttingId, BesideId, BookId, BookMarkId);
    pub type Timestamp = jiff::Timestamp;
}
pub mod lessons {
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Chapter {
        pub id: String,
        pub title: String,
        pub place: Option<String>,
        pub read: String,
        pub argument: Vec<String>,
        pub ideas: Vec<Idea>,
        pub terms: Vec<Term>,
        pub connections: Vec<Connection>,
        pub essay_questions: Vec<String>,
    }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Connection { pub to: Option<String>, pub text: String }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Course {
        pub key: String,
        pub title: String,
        pub work: String,
        pub author: String,
        pub year: Option<String>,
        pub edition: Option<String>,
        pub link: Option<String>,
        pub lessons_by: Option<String>,
        pub about: String,
        pub chapters: Vec<Chapter>,
    }
    impl Course {
        pub fn chapter(&self, id: &str) -> Option<&Chapter>;
        pub fn find(&self, at: &LessonRef) -> Option<(&Chapter, Option<&Idea>)>;
    }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct CourseSummary {
        pub id: CourseId,
        pub title: String,
        pub work: String,
        pub author: String,
        pub year: Option<String>,
        pub at: Option<(LessonRef, String)>,
    }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct CourseView {
        pub id: CourseId,
        pub course: Course,
        pub at: Option<LessonRef>,
        pub yours: Vec<LessonWork>,
        pub can_go_back: bool,
        pub deleted: bool,
    }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Idea {
        pub id: String,
        pub title: String,
        pub text: String,
        pub passages: Vec<LessonPassage>,
        pub questions: Vec<LessonQuestion>,
        pub misreadings: Vec<String>,
        pub objections: Vec<Objection>,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct KnownLessons { pub id: CourseId, pub changed: u32, pub added: u32, pub gone: u32 }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct LessonNow {
        pub place: LessonPlace,
        pub hint: bool,
        pub missing: bool,
        pub next_question: bool,
        pub next_idea: Option<(LessonRef, String)>,
    }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct LessonPassage { pub quote: String, pub place: Option<String> }
    #[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    pub struct LessonPlace {
        pub at: LessonRef,
        pub course_title: String,
        pub chapter_title: String,
        pub idea_title: Option<String>,
    }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct LessonProblem { pub line: Option<u32>, pub text: String, pub stops: bool }
    #[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    pub struct LessonQuestion {
        pub text: String,
        pub covers: Vec<String>,
        pub hint: Option<String>,
    }
    #[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    pub struct LessonRef { pub course: CourseId, pub chapter: String, pub idea: Option<String> }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum LessonSay { Hint, NextQuestion }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct LessonsCheck {
        pub text: String,
        pub work: String,
        pub author: String,
        pub chapters: u32,
        pub problems: Vec<LessonProblem>,
        pub known: Option<KnownLessons>,
    }
    impl LessonsCheck { pub fn can_be_added(&self) -> bool; }
    #[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    pub struct LessonSeed {
        pub place: LessonPlace,
        pub text: String,
        pub questions: Vec<LessonQuestion>,
        pub next: Option<(LessonRef, String)>,
    }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub enum LessonsFrom { File(PathBuf), Text(String) }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct LessonWork {
        pub at: LessonRef,
        pub chapter_title: String,
        pub idea_title: Option<String>,
        pub what: WorkRef,
        pub title: String,
        pub created_at: Timestamp,
    }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Objection { pub text: String, pub reply: Option<String> }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Term { pub word: String, pub meaning: String }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum WorkRef { Note(EntryId), Dialogue(DialogueId), Essay(DocId) }
}
pub mod links {
    pub fn is_safe_url(raw: &str, free_copy: bool) -> bool;
    pub fn library_search(r: &Resource) -> Option<SafeLink>;
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum LinkKind { Entry, BookPage, ReadOnline, PublisherPage, FreeCopy, LibrarySearch }
    pub const MAX_URL_LEN: usize;
    pub fn own_address(raw: &str) -> Option<OwnAddress>;
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct OwnAddress { pub url: String, pub host: String, pub trusted: bool }
    pub fn recheck(link: &SafeLink) -> Option<String>;
    pub fn resolve_links(r: &Resource) -> SourceLinks;
    #[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    pub struct SafeLink { pub url: String, pub host: String, pub kind: LinkKind }
    #[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
    pub struct SourceLinks { pub primary: Option<SafeLink>, pub free_copy: Option<SafeLink> }
}
pub mod llm {
    #[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    pub struct ChatMessage { pub role: ChatRole, pub content: String }
    impl ChatMessage {
        pub fn assistant(content: impl Into<String>) -> Self;
        pub fn system(content: impl Into<String>) -> Self;
        pub fn user(content: impl Into<String>) -> Self;
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum ChatRole { System, User, Assistant }
    #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
    pub struct GenMetrics {
        pub prompt_tokens: u32,
        pub cached_tokens: u32,
        pub output_tokens: u32,
        pub load_ms: u32,
        pub total_ms: u32,
        pub tokens_per_s: f32,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum JobOwner { Entry(EntryId), Dialogue(DialogueId), Doc(DocId), Transient(JobId), System }
    #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum Lane { Gpu, Cpu, Embed }
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct LlmAuditRecord {
        pub at: Timestamp,
        pub task: TaskKind,
        pub prompt_id: Option<String>,
        pub prompt_version: Option<u32>,
        pub model: String,
        pub lane: Lane,
        pub attempt: u8,
        pub outcome: String,
        pub issues: Vec<String>,
        pub raw: String,
        pub metrics: Option<GenMetrics>,
        pub owner: Option<JobOwner>,
    }
    #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum ModelRole { Primary, Fast, Embedding, Deep }
    #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum Priority { Interactive = 0, UserVisible = 1, Background = 2, Idle = 3 }
    #[derive(Clone, Debug, PartialEq, Serialize)]
    pub struct PromptRequest {
        pub prompt_id: &'static str,
        pub version: u32,
        pub family: &'static str,
        pub task: TaskKind,
        pub messages: Vec<ChatMessage>,
        pub sampling: Sampling,
        pub think: bool,
        pub ctx: ValidationCtx,
    }
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct Sampling {
        pub temperature: f32,
        pub top_p: f32,
        pub top_k: u32,
        pub min_p: f32,
        pub presence_penalty: f32,
        pub repeat_penalty: f32,
        pub repeat_last_n: i32,
        pub num_predict: i32,
        pub seed: Option<i64>,
        pub stop: Vec<String>,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum TaskKind {
        Analyze,
        Rephrase,
        Gloss,
        Verify,
        Annotate,
        Harvest,
        Critic,
        DialogueTurn,
        DialoguePrefill,
        Prewarm,
        Embed,
        Calibrate,
    }
}
pub mod opening {
    pub fn dialogue_title(message: &str) -> String;
    pub const NEW_DIALOGUE: &str;
}
pub mod reading {
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct EarlierNote { pub id: EntryId, pub text: String, pub created_at: Timestamp }
    impl EarlierNote { pub fn when(&self, now: Timestamp) -> String; }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct NoteSource { pub author: Option<String>, pub work: String, pub year: Option<i32> }
    impl NoteSource {
        pub fn line(&self) -> String;
        pub fn of(r: &Resource) -> Self;
    }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Passage {
        pub quote: String,
        pub source: Option<String>,
        pub work: Option<String>,
        pub address: Option<String>,
    }
    impl Passage { pub fn text(&self) -> String; }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct ReadingFrom { pub note: EntryId, pub title: String }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct ReadingItem {
        pub resource: Resource,
        #[serde(default)] pub links: SourceLinks,
        pub from: Option<ReadingFrom>,
        pub added_at: Timestamp,
        pub read_at: Option<Timestamp>,
    }
    impl ReadingItem { pub fn to_read(resource: Resource, from: Option<ReadingFrom>) -> Self; }
    pub fn same_reading(a: &Resource, b: &Resource) -> bool;
}
pub mod resource {
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum AttributionStatus {
        Verified,
        AttributedOnly,
        Misattributed,
        Disputed,
        Conflict,
        NotFound,
    }
    impl AttributionStatus { pub const ALL: [AttributionStatus; 6]; }
    #[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    pub struct GutenbergRow {
        pub id: u32,
        pub title: String,
        pub authors: String,
        pub subjects: String,
        pub language: String,
        pub issued: String,
    }
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct QuoteAttribution {
        pub claimed_author: Option<String>,
        pub found_author: Option<String>,
        pub author_basis: Option<AuthorBasis>,
        pub work: Option<String>,
        pub status: AttributionStatus,
        pub similarity: f32,
        pub evidence_url: Option<String>,
        pub citation_text: Option<String>,
        pub wikidata_qid: Option<String>,
        pub checked_at: Timestamp,
    }
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct RankedResource {
        pub resource: Resource,
        pub score: f32,
        pub features: ScoreFeatures,
        pub relation: Option<Relation>,
        pub why: Option<String>,
        pub state: SuggestionState,
        #[serde(default)] pub links: crate::links::SourceLinks,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum Relation { Supports, Challenges, Context, Source, None }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Resource {
        pub id: ResourceId,
        pub kind: ResourceKind,
        pub title: String,
        pub authors: Vec<String>,
        pub year: Option<i32>,
        pub venue: Option<String>,
        pub doi: Option<String>,
        pub url: String,
        pub oa_url: Option<String>,
        pub snippet: Option<String>,
        pub citations: Option<u32>,
        pub hits: Vec<SourceHit>,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum ResourceKind { Encyclopedia, Paper, Book, PrimaryText, Reference, QuoteSource }
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct ScoreFeatures {
        pub semantic: Option<f32>,
        pub lexical: f32,
        pub rrf: f32,
        pub llm: Option<f32>,
        pub authority: f32,
        pub impact: f32,
        pub access: f32,
    }
    #[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    pub struct SourceHit {
        pub source: SourceId,
        pub native_id: String,
        pub rank: u32,
        pub query: String,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum SourceId {
        OpenAlex,
        OpenAlexSemantic,
        Wikipedia,
        Sep,
        Iep,
        Wikiquote,
        Wikidata,
        OpenLibrary,
        Gutenberg,
        Crossref,
        SemanticScholar,
        Core,
        Doaj,
        Arxiv,
        EuropePmc,
    }
    impl SourceId {
        pub const ALL: [SourceId; 15];
        pub fn is_opt_in(self) -> bool;
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum SuggestionState { Suggested, Saved, Dismissed }
}
pub mod settings {
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct CaptureSettings {
        #[serde(deserialize_with = "hotkey_or_default")] pub global_hotkey: Option<String>,
        pub restore_focus: bool,
        pub bring_selection: bool,
    }
    impl Default for CaptureSettings {}
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(default, from = "DialogueSettingsFile")]
    pub struct DialogueSettings { pub presence_penalty: f32, pub depth: Depth }
    impl Default for DialogueSettings {}
    impl From<DialogueSettingsFile> for DialogueSettings {}
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct EditorSettings {
        pub font_family: String,
        pub font_size: f32,
        pub measure_chars: u32,
        pub autosave: bool,
        pub autosave_idle_ms: u32,
        pub autosave_max_ms: u32,
        pub spellcheck: bool,
        pub language: String,
        pub cite_style: CiteStyle,
        pub smart_punctuation: bool,
        pub typewriter: bool,
        pub dim_other_paragraphs: bool,
    }
    impl Default for EditorSettings {}
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct EmbedProfile {
        pub name: String,
        pub dims: u32,
        pub num_ctx: u32,
        pub num_thread: Option<u32>,
        pub keep_alive: String,
    }
    impl EmbedProfile { pub fn recommended() -> Self; }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct EnrichSettings {
        pub auto_enrich: bool,
        pub default_style: RefineStyle,
        pub headline_refined_when_ok: bool,
        pub paused: bool,
        pub pause_when_busy: bool,
    }
    impl Default for EnrichSettings {}
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum GpuBackgroundPolicy { #[default] Auto, Always, Never }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum ModelFamily { Qwen35, Qwen36, Qwen4, Other }
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct ModelProfile {
        pub name: String,
        pub lane: Lane,
        pub num_ctx: u32,
        pub num_gpu: Option<i32>,
        pub num_thread: Option<u32>,
        pub draft_num_predict: Option<i32>,
        pub keep_alive: String,
        pub family: ModelFamily,
    }
    impl ModelProfile {
        pub fn recommended_deep() -> Self;
        pub fn recommended_fast() -> Self;
        pub fn recommended_primary() -> Self;
    }
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct ModelSettings {
        pub ollama_url: Option<String>,
        pub ollama_exe: Option<PathBuf>,
        pub allow_spawn: bool,
        pub primary: ModelProfile,
        pub fast: ModelProfile,
        pub embedding: Option<EmbedProfile>,
        pub deep: Option<ModelProfile>,
        pub gpu_for_background: GpuBackgroundPolicy,
        pub gpu_reservation_secs: u32,
        pub allow_evict_foreign: Option<bool>,
        pub force_single_gpu_lane: bool,
        pub primary_min_decode_tok_s: f32,
        pub dialogue_on_fast: bool,
        pub owned_kv_cache_q8: bool,
    }
    impl Default for ModelSettings {}
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct NetworkSettings {
        pub offline: bool,
        pub sources: BTreeMap<SourceId, SourceToggle>,
        pub semantic_query_policy: SemanticQueryPolicy,
        pub max_requests_per_entry: u32,
        pub openalex_reserve_frac: f64,
        pub polite_email: Option<String>,
    }
    impl NetworkSettings {
        pub fn default_sources() -> BTreeMap<SourceId, SourceToggle>;
        pub fn is_enabled(&self, source: SourceId) -> bool;
    }
    impl Default for NetworkSettings {}
    #[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct Secrets {
        pub openalex_key: Option<String>,
        pub semantic_scholar_key: Option<String>,
        pub core_key: Option<String>,
    }
    impl Secrets {
        pub fn apply(&mut self, patch: SecretsPatch);
        pub fn status(&self) -> SecretsStatus;
    }
    impl fmt::Debug for Secrets {}
    #[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct SecretsPatch {
        #[serde(deserialize_with = "crate::serde_util::double_option", skip_serializing_if = "Option::is_none")] pub openalex: Option<Option<String>>,
        #[serde(deserialize_with = "crate::serde_util::double_option", skip_serializing_if = "Option::is_none")] pub semantic_scholar: Option<Option<String>>,
        #[serde(deserialize_with = "crate::serde_util::double_option", skip_serializing_if = "Option::is_none")] pub core: Option<Option<String>>,
    }
    impl fmt::Debug for SecretsPatch {}
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(default)]
    pub struct SecretsStatus { pub openalex: bool, pub semantic_scholar: bool, pub core: bool }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum SemanticQueryPolicy { #[default] GeneratedOnly, OriginalIfShort, Never }
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct SessionState {
        pub tabs: Vec<TabState>,
        pub active: usize,
        pub beside: Option<usize>,
        pub left_share: f32,
        pub closed_stack: Vec<TabState>,
        pub panel_sizes: Vec<f32>,
        pub library_visible: bool,
        pub essays_open: bool,
        pub folders_open: Vec<PathBuf>,
        pub dialogues_open: bool,
        pub unsent: Vec<Unsent>,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")] pub doc_targets: BTreeMap<DocId, u32>,
    }
    impl SessionState {
        pub const MAX_CLOSED: usize;
        pub fn keep_tabs(&mut self, mut keep: impl FnMut(&mut TabState) -> bool);
    }
    impl Default for SessionState {}
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct Settings {
        pub version: u32,
        pub library_dir: PathBuf,
        pub models: ModelSettings,
        pub network: NetworkSettings,
        pub enrichment: EnrichSettings,
        #[serde(deserialize_with = "editor_or_default")] pub editor: EditorSettings,
        pub dialogue: DialogueSettings,
        pub capture: CaptureSettings,
        pub ui: UiSettings,
        pub video: VideoSettings,
    }
    impl Default for Settings {}
    pub const SETTINGS_VERSION: u32;
    #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
    pub struct SettingsEdit { pub ops: Vec<SettingsOp> }
    impl SettingsEdit {
        pub fn reset(pointer: impl Into<String>) -> Self;
        pub fn set(pointer: impl Into<String>, value: serde_json::Value) -> Self;
        pub fn sources(ids: &[SourceId], enabled: bool) -> Self;
        pub fn then(mut self, op: SettingsOp) -> Self;
    }
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(tag = "op", rename_all = "snake_case")]
    pub enum SettingsOp {
        Set { pointer: String, value: serde_json::Value },
        Reset { pointer: String },
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    pub struct SourceToggle { pub enabled: bool }
    #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
    pub struct TabState {
        pub kind: String,
        pub target: String,
        pub caret: usize,
        pub scroll_y: f32,
        #[serde(default, deserialize_with = "crate::serde_util::bool_or_false")] pub right: bool,
    }
    impl TabState {
        pub const BOOK: &'static str;
        pub const DIALOGUE: &'static str;
        pub const ESSAY: &'static str;
        pub const LESSONS: &'static str;
        pub const READING: &'static str;
        pub const SETTINGS: &'static str;
        pub const VIDEO: &'static str;
        pub const YOUTUBE: &'static str;
    }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum ThemeChoice {
        #[default] #[serde(alias = "paper", alias = "ink", alias = "sepia", alias = "contrast")] Dark,
        Light,
        System,
    }
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct UiSettings {
        pub theme: ThemeChoice,
        pub ui_scale: f32,
        pub reduce_motion: bool,
        pub caret_blink: bool,
        pub earlier_note: bool,
    }
    impl Default for UiSettings {}
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct VideoSettings {
        pub pause_on_typing: bool,
        pub auto_resume: bool,
        pub resume_delay_ms: u32,
        pub rewind_on_resume_secs: u32,
        pub pause_after_chars: u32,
        pub pause_on_capture: bool,
        pub skip_secs: u32,
        pub default_speed: f32,
        pub time_links: bool,
    }
    impl Default for VideoSettings {}
}
pub mod shelf {
    pub fn folder_name(name: &str) -> Result<String, String>;
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
    pub struct FolderContents { pub folders: u32, pub essays: u32, pub others: u32 }
    pub fn natural_cmp(a: &str, b: &str) -> Ordering;
    #[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Shelf {
        pub root: PathBuf,
        pub folders: Vec<ShelfFolder>,
        pub essays: Vec<ShelfEssay>,
    }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct ShelfEssay {
        pub id: DocId,
        pub title: String,
        pub path: PathBuf,
        pub folder: Option<u32>,
        pub exists: bool,
    }
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct ShelfFolder {
        pub path: PathBuf,
        pub name: String,
        pub parent: Option<u32>,
        pub only_other_files: bool,
    }
}
pub mod shortcut {
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub struct Shortcut { pub ctrl: bool, pub alt: bool, pub shift: bool, pub win: bool, .. }
    impl Shortcut {
        pub fn new(ctrl: bool, alt: bool, shift: bool, win: bool, key: &str) -> Option<Self>;
        pub fn parse(text: &str) -> Option<Self>;
        pub fn setting(&self) -> String;
        pub fn virtual_key(&self) -> u32;
    }
    impl fmt::Display for Shortcut {}
}
pub mod status {
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct CalibrationResult {
        pub model: String,
        pub host_mode: String,
        pub kv_cache: String,
        pub measurements: Vec<CtxMeasurement>,
        pub chosen_num_ctx: u32,
        pub vram_ratio: f32,
        pub tokens_per_s: f32,
        pub prefill_tok_s: f32,
        pub load_ms: u32,
        pub decode_with_cpu_lanes_busy: Option<f32>,
        pub co_resident: Option<bool>,
        pub measured_at: Timestamp,
    }
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct CoResidencyReport {
        pub primary_ratio_before: f32,
        pub primary_ratio_after: f32,
        pub fast_loaded: bool,
        pub embed_loaded: bool,
        pub primary_decode_alone: f32,
        pub primary_decode_cpu_busy: f32,
        pub ok: bool,
        pub pause_cpu_lane_during_dialogue: bool,
        pub measured_at: Timestamp,
    }
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct CtxMeasurement {
        pub num_ctx: u32,
        pub size: u64,
        pub size_vram: u64,
        pub vram_ratio: f32,
        pub decode_tok_s: f32,
        pub prefill_tok_s: f32,
        pub load_ms: u32,
    }
    #[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum HostState {
        Probing,
        External { version: String },
        Starting { message: String },
        Owned { version: String, pid: u32 },
        NotInstalled,
        Unreachable { error: String },
        Stopping,
    }
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct LaneStatus {
        pub lane: Lane,
        pub model: Option<String>,
        pub running: Option<TaskKind>,
        pub queued: u32,
        pub tokens_per_s: Option<f32>,
    }
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct LoadedInfo {
        pub size: u64,
        pub size_vram: u64,
        pub vram_ratio: f32,
        pub context_length: u32,
        pub ours: bool,
    }
    #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
    pub struct MachineFacts {
        pub calibration: Option<CalibrationResult>,
        pub co_residency: Option<CoResidencyReport>,
    }
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct ModelStatus {
        pub name: String,
        pub role: Option<ModelRole>,
        pub installed: bool,
        pub size: Option<u64>,
        pub capabilities: Vec<String>,
        pub loaded: Option<LoadedInfo>,
    }
    #[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum NoticeAction {
        Retry(JobId),
        OpenSettings(String),
        OpenUrl(String),
        StartOllama,
        Recalibrate,
        UseFourBForDialogue,
        RevealPath(PathBuf),
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum NoticeLevel { Info, Success, Warning, Error }
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct PullProgressView {
        pub status: String,
        pub completed: u64,
        pub total: u64,
        pub bytes_per_s: f64,
        pub eta_s: Option<u64>,
        pub done: bool,
        pub error: Option<String>,
    }
    #[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    pub struct ShutdownReport {
        pub mode: String,
        pub unloaded: Vec<String>,
        pub killed: bool,
        pub elapsed_ms: u64,
    }
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct SourceHealth {
        pub source: SourceId,
        pub enabled: bool,
        pub circuit_open: bool,
        pub budget_left_usd: Option<f64>,
        pub last_error: Option<String>,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    #[repr(u16)]
    pub enum Stage {
        Capture = 0,
        Embed = 1,
        Link = 2,
        Analyze = 3,
        Refine = 4,
        Verify = 5,
        Provenance = 6,
        Retrieve = 7,
        Rank = 8,
        Annotate = 9,
    }
    impl Stage { pub const ALL: [Stage; 10]; }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
    #[serde(transparent)]
    pub struct StageSet(pub u16);
    impl StageSet {
        pub const ALL: Self;
        pub const ANALYZE: Self;
        pub const REFINE: Self;
        pub const SOURCES: Self;
        pub const fn of(s: Stage) -> Self;
        pub const fn union(self, o: Self) -> Self;
        pub fn contains(self, s: Stage) -> bool;
        pub fn is_empty(self) -> bool;
        pub fn iter(self) -> impl Iterator<Item = Stage>;
    }
    impl BitOr for StageSet {
        type Output = Self;
    }
    impl From<Stage> for StageSet {}
    impl FromIterator<Stage> for StageSet {}
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum StageState {
        Pending,
        Waiting(WaitReason),
        Running { progress: Option<f32>, eta_s: Option<u32> },
        Done,
        Skipped(String),
        Degraded(String),
        Failed { error: String, retryable: bool },
    }
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct StageView { pub stage: Stage, pub state: StageState, pub updated_at: Timestamp }
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct SystemStatus {
        pub host: HostState,
        pub lanes: Vec<LaneStatus>,
        pub network_enabled: bool,
        pub sources: Vec<SourceHealth>,
        pub dialogue_active: bool,
        #[serde(default)] pub missing_model: Option<String>,
    }
    #[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    pub struct UserNotice {
        pub level: NoticeLevel,
        pub title: String,
        pub body: String,
        pub action: Option<NoticeAction>,
    }
    impl UserNotice {
        pub fn new(level: NoticeLevel, title: impl Into<String>, body: impl Into<String>) -> Self;
        pub fn with_action(mut self, action: NoticeAction) -> Self;
    }
    #[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    pub struct UserQuestion {
        pub id: QuestionId,
        pub title: String,
        pub body: String,
        pub choices: Vec<(String, String)>,
        pub default_choice: String,
        pub offer_remember: bool,
    }
    #[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum WaitReason {
        ModelUnavailable,
        Offline,
        Queued { position: u32 },
        Paused,
        ForeignModel { model: String },
        OnBattery,
        FullScreen,
    }
}
pub mod title {
    pub fn file_stem_for(title: &str) -> String;
    pub fn is_device_name(stem: &str) -> bool;
    pub fn is_forbidden_in_names(c: char) -> bool;
    pub fn is_untitled(title: &str) -> bool;
    pub const MAX_STEM_CHARS: usize;
    pub fn title_for_file(stem: &str, stored: Option<&str>) -> String;
    pub fn title_from_line(line: &str) -> Option<String>;
    pub const UNTITLED: &str;
}
pub mod trash {
    pub fn sort_trash(items: &mut [TrashItem]);
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct TrashItem {
        pub what: TrashRef,
        pub kind: TrashKind,
        pub title: String,
        pub deleted_at: Option<Timestamp>,
        #[serde(default)] pub holds: Option<FolderContents>,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum TrashKind { Note, Essay, Folder, Dialogue, Lessons }
    #[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum TrashRef { Note(EntryId), File(PathBuf), Dialogue(DialogueId), Lessons(CourseId) }
}
pub mod unsent {
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct RewordedPoint { pub point: InsightCandidate, pub text: String, pub ticked: bool }
    #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct Unsent {
        pub dialogue: Option<DialogueId>,
        pub text: String,
        pub points: Vec<RewordedPoint>,
    }
    impl Unsent {
        pub fn is_empty(&self) -> bool;
        pub fn leave_out(&mut self, said: &str);
    }
}
pub mod validate {
    pub trait StructuredOutput: serde::de::DeserializeOwned + Validate + Send + 'static {
        fn fallback(_ctx: &ValidationCtx) -> Option<Self>;
        fn schema(ctx: &ValidationCtx) -> serde_json::Value;
    }
    pub trait Validate {
        fn validate(&mut self, ctx: &ValidationCtx) -> Vec<ValidationIssue>;
    }
    #[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct ValidationCtx {
        pub original: Option<String>,
        pub allowed_ids: Vec<String>,
        pub user_turns: Vec<(u32, String)>,
        pub blocked_tags: Vec<String>,
        pub passage: Option<String>,
    }
    #[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
    pub struct ValidationIssue { pub path: String, pub message: String, pub fatal: bool }
    impl ValidationIssue {
        pub fn fatal(path: impl Into<String>, message: impl Into<String>) -> Self;
        pub fn non_fatal(path: impl Into<String>, message: impl Into<String>) -> Self;
    }
}
pub mod versions {
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Cutting {
        pub id: CuttingId,
        pub doc: DocId,
        pub text: String,
        pub created_at: Timestamp,
    }
    pub fn thin_out(automatic: &[(i64, Timestamp)], now: Timestamp, zone: &TimeZone) -> Vec<i64>;
    pub fn version_time(at: Timestamp, now: Timestamp) -> String;
    pub mod kept {
        pub const BEFORE_RESTORE: &str;
        pub const CLOSED: &str;
        pub const ELSEWHERE: &str;
        pub fn is_automatic(reason: &str) -> bool;
        pub const MANUAL: &str;
        pub fn note(reason: &str) -> Option<&'static str>;
        pub const OPENED: &str;
        pub const OURS: &str;
        pub const SAVED: &str;
        pub const UNSAVED: &str;
        pub const WRITING: &str;
    }
}
pub mod working {
    pub fn roughly(ms: u32) -> String;
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(default)]
    pub struct Working {
        pub step: WorkStep,
        pub elapsed_ms: u32,
        pub work_ms: u32,
        pub expected_ms: Option<u32>,
        pub signs: u32,
        pub quiet_ms: u32,
        pub can_hurry: bool,
    }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum WorkStep {
        #[default] Starting,
        WaitingForOther,
        Loading,
        Reading,
        Thinking,
        Writing,
        OtherLine,
        Testing,
        Rewriting,
        Again,
    }
    impl WorkStep {
        pub const fn is_waiting(self) -> bool;
        pub const fn words(self) -> &'static str;
    }
}
pub mod written {
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct EarlierPassage { pub doc: DocId, pub title: String, pub words: String }
}
```

---

## cb-ui-kit

```rust
pub use assets::StudioAssets;
pub use focus_mode::page_alone;
pub use focus_mode::ToggleFocusMode;
pub use fonts::Families;
pub use name_box::NameBox;
pub use name_box::NameBoxDone;
pub use palette::add_command;
pub use palette::add_page_commands;
pub use palette::CommandPalette;
pub use palette::PageCommand;
pub use scroll::around;
pub use scroll::scrolls;
pub use working::AnswerNow;
pub use working::WorkingLine;
pub use workspace::EssayRow;
pub use workspace::Screen;
pub use workspace::ScreenFactory;
pub use workspace::ScreenView;
pub use workspace::set_empty_page_extra;
pub use workspace::set_screen_factory;
pub use workspace::VideoRemote;
pub use workspace::Workspace;
pub fn core(cx: &App) -> Arc<dyn CoreApi>;
pub fn families(cx: &App) -> Families;
pub fn init(cx: &mut App, core: Arc<dyn CoreApi>);
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Place { pub draft: Option<DocId>, pub caret: usize, pub scrolled: f32 }
pub fn set_place_reader(cx: &mut App, f: impl Fn(&AnyView, &App) -> Place + 'static);
#[derive(Clone)]
pub struct UiCore(pub Arc<dyn CoreApi>);
impl Global for UiCore {}
pub mod assets {
    gpui_kit::assets::icon_assets!(pub ExtraIcons, [MessagesSquare, Feather, X, Clock, Quote, ListOrdered, ListChecks, List, Bold, Italic, Underline, Strikethrough, Link, TextQuote, Trash, Superscript, BookMarked, Film]);
    pub struct StudioAssets;
    impl AssetSource for StudioAssets {}
}
pub mod events {
    #[derive(Default)]
    pub struct CoreEvents { pub last_status: Option<SystemStatus>, pub pumped: u64 }
    impl EventEmitter<CoreEvent> for CoreEvents {}
    pub fn hub(cx: &mut App) -> Entity<CoreEvents>;
    pub fn subscribe<T: 'static>(cx: &mut Context<T>, mut f: impl FnMut(&mut T, &CoreEvent, &mut Context<T>) + 'static) -> Subscription;
}
pub mod focus_mode {
    actions!(studio, [ToggleFocusMode]);
    pub fn page_alone(cx: &App) -> bool;
}
pub mod fonts {
    #[derive(Clone, Debug)]
    pub struct Families { pub ui: SharedString, pub prose: SharedString, pub mono: SharedString }
    impl Default for Families {}
    impl Global for Families {}
    pub fn install(cx: &mut App) -> Families;
    pub const LICENSES: [(&str, &str); 2];
    pub const MONO: &str;
    pub const PROSE_FALLBACK: &str;
    pub const PROSE_SERIF: &str;
    pub const UI_FALLBACK: &str;
    pub const UI_SANS: &str;
}
pub mod move_to {
    pub struct MoveTo { .. }
    impl MoveTo {
        pub fn labels(&self, cx: &App) -> Vec<(SharedString, SharedString)>;
        pub fn problem(&self) -> Option<&SharedString>;
        pub fn typed(&self, cx: &App) -> String;
    }
    impl Focusable for MoveTo {}
    impl Render for MoveTo {}
    pub fn open(what: PathBuf, window: &mut Window, cx: &mut App);
    pub fn path_after(path: &Path, from: &Path, to: &Path) -> Option<PathBuf>;
}
pub mod name_box {
    pub const CONTEXT: &str;
    pub struct NameBox { .. }
    impl NameBox {
        pub fn for_folder(was: &str, typed: &str, window: &mut Window, cx: &mut Context<Self>) -> Self;
        pub fn input(&self) -> &Entity<InputState>;
        pub fn new(name: &str, label: impl Into<SharedString>, window: &mut Window, cx: &mut Context<Self>) -> Self;
    }
    impl EventEmitter<NameBoxDone> for NameBox {}
    impl Render for NameBox {}
    #[derive(Clone, Debug, PartialEq)]
    pub struct NameBoxDone { pub name: Option<String>, pub by_key: bool }
}
pub mod new_in {
    pub fn set(dir: Option<PathBuf>, cx: &mut App);
    pub fn take(cx: &mut App) -> Option<PathBuf>;
}
pub mod palette {
    pub fn add_command(cx: &mut App, label: &'static str, run: Run);
    pub fn add_page_commands(cx: &mut App, commands: impl IntoIterator<Item = PageCommand>);
    pub struct CommandPalette { .. }
    impl CommandPalette {
        pub fn commands_only(mut self, on: bool) -> Self;
        pub fn deleted(mut self, title: Option<SharedString>) -> Self;
        pub fn item_count(&self, cx: &App) -> usize;
        pub fn labels(&self, cx: &App) -> Vec<SharedString>;
        pub fn new(workspace: WeakEntity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self;
        pub fn page_commands(mut self, commands: Vec<PageCommand>) -> Self;
    }
    impl Focusable for CommandPalette {}
    impl Render for CommandPalette {}
    #[derive(Clone)]
    pub struct PageCommand {
        pub label: &'static str,
        pub about: fn(&Screen, &App) -> bool,
        pub action: Rc<dyn Action>,
    }
}
pub mod scroll {
    #[derive(IntoElement)]
    pub struct Around<H: ScrollbarHandle + Clone> { .. }
    pub fn around<H: ScrollbarHandle + Clone>(id: impl Into<ElementId>, handle: &H, page: Div) -> Around<H>;
    impl<H: ScrollbarHandle + Clone> Around<H> {
        pub fn free(mut self, above: Pixels) -> Self;
        pub fn shy(mut self, shy: bool) -> Self;
    }
    impl<H: ScrollbarHandle + Clone> RenderOnce for Around<H> {}
    #[derive(IntoElement)]
    pub struct Scrolls { .. }
    pub fn scrolls(area: Stateful<Div>) -> Scrolls;
    impl Scrolls { pub fn tracked(mut self, handle: &ScrollHandle) -> Self; }
    impl RenderOnce for Scrolls {}
}
pub mod shell {
    pub fn bare_icon_button(id: impl Into<ElementId>, glyph: IconName, size: f32, color: Token, name: impl Into<SharedString>) -> Stateful<Div>;
    pub fn caption_buttons() -> Div;
    pub fn card() -> Div;
    pub fn icon(name: IconName, size: f32, color: Token) -> Icon;
    pub fn icon_button(id: impl Into<ElementId>, glyph: IconName, size: f32, color: Token, name: impl Into<SharedString>) -> Stateful<Div>;
    pub fn kbd(text: impl Into<SharedString>) -> Div;
    pub fn muted(text: impl Into<SharedString>) -> Div;
    pub fn nav_row(id: impl Into<ElementId>, leading: Option<IconName>, label: impl Into<SharedString>, active: bool, sub: bool, on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Stateful<Div>;
    pub fn page_header(breadcrumb: impl IntoElement, actions: impl IntoElement) -> Div;
    pub fn pressable(el: Stateful<Div>, role: Role, name: impl Into<SharedString>) -> Stateful<Div>;
    pub fn section_title(text: impl Into<SharedString>) -> Div;
    pub fn status_bar(left: impl IntoElement, right: impl IntoElement) -> Div;
    impl<T: Sized> WhenExt for T {}
    pub fn tab(id: impl Into<ElementId>, leading: IconName, title: impl Into<SharedString>, active: bool, with_cross: bool, on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static, on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Stateful<Div>;
    pub trait WhenExt: Sized {
        fn when_some_else(self, cond: bool, f: impl FnOnce(Self) -> Self) -> Self;
    }
}
pub mod theme {
    pub fn apply(ui: &UiSettings, cx: &mut App);
    pub fn c(token: Token) -> Hsla;
    pub const DARK_JSON: &str;
    pub const DARK_NAME: &str;
    pub fn install(cx: &mut App) -> Result<(), String>;
    pub fn is_light() -> bool;
    pub const LIGHT_JSON: &str;
    pub const LIGHT_NAME: &str;
    pub fn px(v: f32) -> Pixels;
    pub fn scale() -> f32;
    pub fn scrim() -> Hsla;
    pub fn system_changed(cx: &mut App);
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Token { pub dark: u32, pub light: u32 }
    pub mod colors {
        pub const ACCENT: Token;
        pub const APP_BG: Token;
        pub const BORDER: Token;
        pub const BORDER_STRONG: Token;
        pub const BRAND: Token;
        pub const CLOSE_HOVER: Token;
        pub const ERROR: Token;
        pub const HOVER: Token;
        pub const OK: Token;
        pub const ON_BRAND: Token;
        pub const PANEL: Token;
        pub const POPOVER: Token;
        pub const PRIMARY: Token;
        pub const RIGHT_PANEL: Token;
        pub const SCROLL: Token;
        pub const SCROLL_HOVER: Token;
        pub const SEGMENT: Token;
        pub const SELECTED: Token;
        pub const SELECTED_BAR: Token;
        pub const TAG: Token;
        pub const TEXT: Token;
        pub const TEXT_BODY: Token;
        pub const TEXT_MUTED: Token;
        pub const TEXT_NAV: Token;
        pub const TEXT_STATUS: Token;
        pub const TEXT_STRONG: Token;
        pub const WARN: Token;
        pub const WELL: Token;
    }
}
pub mod unsent {
    pub fn arrived(sent: OnTheWay, lost: bool, cx: &mut App);
    pub fn forget(gone: Vec<TrashRef>, cx: &mut App);
    pub fn kept(dialogue: DialogueId, texts: &[String], cx: &mut App);
    pub fn leave(unsent: Unsent, cx: &mut App);
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct OnTheWay(_);
    pub fn send(dialogue: Option<DialogueId>, text: &str, cx: &mut App) -> OnTheWay;
    pub fn set_reader(cx: &mut App, f: impl Fn(&AnyView, &App) -> Option<Unsent> + 'static);
    pub fn take(dialogue: Option<DialogueId>, cx: &mut App) -> Unsent;
}
pub mod working {
    pub struct AnswerNow;
    pub struct WorkingLine { .. }
    impl WorkingLine {
        pub fn begin(&mut self, name: impl Into<SharedString>, cx: &mut Context<Self>);
        pub fn can_hurry(&self, cx: &App) -> bool;
        pub fn lit(&self) -> usize;
        pub fn named(name: impl Into<SharedString>, cx: &mut Context<Self>) -> Self;
        pub fn new(now: Working, cx: &mut Context<Self>) -> Self;
        pub fn tell(&mut self, now: Working, cx: &mut Context<Self>);
        pub fn text(&self, cx: &App) -> String;
    }
    impl EventEmitter<AnswerNow> for WorkingLine {}
    impl Render for WorkingLine {}
}
pub mod workspace {
    actions!(studio, [NewEssay, OpenBook, OpenSettings, Capture, OpenPalette, OpenPaletteCommands, CloseTab, NextTab, PrevTab, ToggleSidebar, CloseOverlay, NextControl, PreviousControl, RenameRow, DeleteRow, OpenPdf, OpenVideo, OpenYouTube, VideoPlayPause, VideoSkipBack, VideoSkipForward, InsertVideoTimestamp]);
    pub struct AskForYouTube { .. }
    impl AskForYouTube {
        pub fn input(&self) -> &Entity<InputState>;
        pub fn problem(&self) -> Option<&'static str>;
    }
    impl Render for AskForYouTube {}
    pub const CONTEXT: &str;
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Dropped { Book, Video, Other }
    impl Dropped { pub fn of(file: &std::path::Path) -> Dropped; }
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub enum DropTarget { Page { right: bool }, Strip { right: bool, before: Option<EntityId> } }
    #[derive(Clone, Debug, PartialEq)]
    pub struct EssayRow {
        pub id: DocId,
        pub title: SharedString,
        pub path: PathBuf,
        pub exists: bool,
        pub folder: Option<u32>,
    }
    pub fn is_typing_keystroke(key: &str, key_char: Option<&str>, ctrl: bool, alt: bool, platform: bool) -> bool;
    pub fn keymap() -> Vec<KeyBinding>;
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum NoVideo { NotYouTube, Playlist, OtherPage }
    impl NoVideo { pub fn text(self) -> &'static str; }
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct Place { pub draft: Option<DocId>, pub caret: usize, pub scrolled: f32 }
    #[derive(Clone, Debug, PartialEq)]
    pub enum Screen {
        Welcome,
        Essay { doc: Option<DocId> },
        Book,
        History { doc: DocId, title: String },
        Dialogue { id: Option<DialogueId> },
        Settings,
        Lessons { id: Option<cb_types::CourseId> },
        Reading { id: cb_types::BookId },
        Video { path: PathBuf },
        YouTube { video: String, title: SharedString },
        EssayBeside { doc: DocId },
        Trash,
        Capture,
    }
    impl Screen {
        pub const YOUTUBE_VIDEO: &'static str;
        pub fn default_title(&self) -> SharedString;
        pub fn icon(&self) -> IconName;
        pub fn is_overlay(&self) -> bool;
        pub fn is_singleton(&self) -> bool;
        pub fn is_video(&self) -> bool;
    }
    #[derive(Clone)]
    pub struct ScreenFactory(pub Rc<dyn Fn(&Screen, &mut Window, &mut App) -> ScreenView>);
    impl Global for ScreenFactory {}
    #[derive(Clone)]
    pub struct ScreenView { pub view: AnyView, pub focus: Option<FocusHandle> }
    pub fn set_empty_page_extra(cx: &mut App, view: fn(&mut App) -> AnyView);
    pub fn set_place_reader(cx: &mut App, f: impl Fn(&AnyView, &App) -> Place + 'static);
    pub fn set_screen_factory(cx: &mut App, f: impl Fn(&Screen, &mut Window, &mut App) -> ScreenView + 'static);
    #[derive(Clone)]
    pub struct Tab {
        pub screen: Screen,
        pub title: SharedString,
        pub view: ScreenView,
        pub right: bool,
        ..,
    }
    impl Tab { pub fn id(&self) -> EntityId; }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum VideoRemote { PlayPause, SkipBack, SkipForward, InsertTimestamp }
    pub struct Workspace {
        pub tabs: Vec<Tab>,
        pub active: Option<usize>,
        pub beside: Option<EntityId>,
        pub status_left: SharedString,
        pub essays: Vec<EssayRow>,
        pub recent_dialogues: Vec<(DialogueId, SharedString)>,
        pub essays_open: bool,
        pub dialogues_open: bool,
        ..,
    }
    impl Workspace {
        pub fn activate(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>);
        pub fn active_screen(&self) -> Option<&Screen>;
        pub fn ai_note(&self) -> Option<&'static str>;
        pub fn ask_for_pdf(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn ask_for_video(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn ask_for_youtube(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn both_in_sight(&self, window: &Window) -> bool;
        pub fn capture_open(&self) -> bool;
        pub fn close_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn close_tab(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>);
        pub fn delete_dialogue(&mut self, id: DialogueId, title: SharedString, window: &mut Window, cx: &mut Context<Self>);
        pub fn delete_essay(&mut self, doc: DocId, title: SharedString, path: PathBuf, window: &mut Window, cx: &mut Context<Self>);
        pub fn delete_folder(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>);
        pub fn divider_is_held(&self) -> bool;
        pub fn doc_target(&self, doc: DocId) -> Option<u32>;
        pub fn drop_target(&self) -> Option<DropTarget>;
        pub fn dropped(&mut self, files: &[PathBuf], window: &mut Window, cx: &mut Context<Self>);
        pub fn folders(&self) -> &[ShelfFolder];
        pub fn forget_deleted(&mut self, gone: &[TrashRef], cx: &mut Context<Self>);
        pub fn global(cx: &App) -> Option<Entity<Workspace>>;
        pub fn go_dialogues(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn go_essays(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn go_lessons(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn go_to_other_side(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn has_overlay(&self) -> bool;
        pub fn in_focus_mode(&self) -> bool;
        pub fn in_sight(&self, view: EntityId) -> bool;
        pub fn in_use(&self, view: EntityId) -> bool;
        pub fn is_reopening(&self) -> bool;
        pub fn last_deleted(&self) -> Option<SharedString>;
        pub fn leave_focus_mode(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn move_into(&mut self, what: PathBuf, to: PathBuf, _window: &mut Window, cx: &mut Context<Self>);
        pub fn name_box(&self) -> Option<&Entity<NameBox>>;
        pub fn new(first: Screen, window: &mut Window, cx: &mut Context<Self>) -> Self;
        pub fn new_essay_in(&mut self, folder: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>);
        pub fn new_folder_in(&mut self, parent: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>);
        pub fn open(&mut self, screen: Screen, window: &mut Window, cx: &mut Context<Self>);
        pub fn open_beside(&mut self, screen: Screen, window: &mut Window, cx: &mut Context<Self>);
        pub fn open_palette(&mut self, commands_only: bool, window: &mut Window, cx: &mut Context<Self>);
        pub fn open_to_read(&mut self, screen: Screen, window: &mut Window, cx: &mut Context<Self>);
        pub fn open_video(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>);
        pub fn open_youtube(&mut self, link: YouTubeLink, window: &mut Window, cx: &mut Context<Self>);
        pub fn overlay_view(&self) -> Option<&AnyView>;
        pub fn page_width(&self, view: EntityId, window: &Window) -> f32;
        pub fn read_pdf(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>);
        pub fn refresh_lists(&mut self, cx: &mut Context<Self>);
        pub fn remember(&mut self, cx: &mut Context<Self>);
        pub fn remember_now(&mut self, cx: &mut Context<Self>) -> Option<cb_api::Pending<()>>;
        pub fn rename_dialogue(&mut self, id: DialogueId, name: String, cx: &mut Context<Self>);
        pub fn rename_dialogue_in_sidebar(&mut self, id: DialogueId, window: &mut Window, cx: &mut Context<Self>);
        pub fn rename_essay(&mut self, path: PathBuf, title: String, cx: &mut Context<Self>);
        pub fn rename_folder_in_sidebar(&mut self, folder: &Path, window: &mut Window, cx: &mut Context<Self>);
        pub fn rename_in_sidebar(&mut self, doc: DocId, window: &mut Window, cx: &mut Context<Self>);
        pub fn reopening(window: &mut Window, cx: &mut Context<Self>) -> Self;
        pub fn rows_as_text(&self) -> Vec<String>;
        pub fn set_doc_target(&mut self, doc: DocId, target: Option<u32>, cx: &mut Context<Self>);
        pub fn set_page_status(&mut self, view: EntityId, text: impl Into<SharedString>, cx: &mut Context<Self>);
        pub fn set_screen_for(&mut self, view: &AnyView, screen: Screen, cx: &mut Context<Self>);
        pub fn set_status(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>);
        pub fn set_title_for(&mut self, view: &AnyView, title: impl Into<SharedString>, cx: &mut Context<Self>);
        pub fn show_backups(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn show_folder(&mut self, folder: &Path, cx: &mut Context<Self>);
        pub fn show_local_ai(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn show_on_side(&mut self, view: EntityId, right: bool, window: &mut Window, cx: &mut Context<Self>);
        pub fn show_one_page(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn show_overlay(&mut self, view: ScreenView, window: &mut Window, cx: &mut Context<Self>);
        pub fn show_video_settings(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn sidebar_open(&self) -> bool;
        pub fn sidebar_shown(&self) -> bool;
        pub fn take_place(&mut self, view: EntityId) -> Option<(usize, f32)>;
        pub fn tell(&mut self, text: impl Into<SharedString>, level: NoticeLevel, cx: &mut Context<Self>);
        pub fn toggle_focus_mode(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn toggle_sidebar(&mut self, cx: &mut Context<Self>);
        pub fn told(&self) -> Option<&SharedString>;
        pub fn undo_delete(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn undo_move(&mut self, cx: &mut Context<Self>);
        pub fn unfold(&mut self, folder: &Path, open: bool, cx: &mut Context<Self>);
        pub fn watch_from(&mut self, screen: Screen, secs: u32, window: &mut Window, cx: &mut Context<Self>);
    }
    impl EventEmitter<WorkspaceEvent> for Workspace {}
    impl Focusable for Workspace {}
    impl Render for Workspace {}
    #[derive(Clone, Debug, PartialEq)]
    pub enum WorkspaceEvent {
        ShowLocalAi,
        ShowBackups,
        ShowVideo,
        TypingActivity { in_capture: bool },
        CaptureOpened,
        VideoRemote(VideoRemote),
        VideoAt { screen: Screen, secs: u32, play: bool },
    }
    pub fn youtube_link(text: &str) -> Result<YouTubeLink, NoVideo>;
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct YouTubeLink { pub video: String, pub from_secs: u32 }
}
```

---

## cb-ui-richtext

```rust
pub use toolbar::FormatCommand;
pub use toolbar::formatting_toolbar;
pub use toolbar::ParagraphStyle;
pub use toolbar::ToolbarState;
actions!(richtext, [MoveLeft, MoveRight, MoveUp, MoveDown, SelectLeft, SelectRight, SelectUp, SelectDown, MoveWordLeft, MoveWordRight, MoveLineStart, MoveLineEnd, SelectAll, Backspace, Delete, Enter, LineBreak, Indent, Outdent, ToggleBold, ToggleItalic, ToggleUnderline, ToggleStrikethrough, StyleNormal, StyleTitle, StyleHeading1, StyleHeading2, StyleHeading3, BulletedList, NumberedList, Checklist, Undo, Redo, ZoomIn, ZoomOut, ZoomReset, CopySelection, CutSelection, PasteClipboard, PastePlainText, PasteAsMarkdown, ToggleQuote, EditLink, ToggleChecked, Find, FindNext, FindPrevious, Replace, ReplaceAll, CloseBar, MoveDocStart, MoveDocEnd, InsertFootnote, TogglePremise, MarkGap, NextGap, FollowWord, FollowedNext, FollowedBefore, OpenFollowed, BackFromFollowed, OpenCitedBook]);
pub const BAR_CONTEXT: &str;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarKind { Find, Link }
pub fn beside_text(text: &Entity<RichTextView>, things: Vec<(BlockId, usize, Thing)>) -> BesideText;
pub struct BesideText { .. }
impl BesideText {
    pub fn close(mut self, tall: Pixels) -> Self;
    pub fn holding(mut self, number: Option<usize>) -> Self;
    pub fn under(mut self) -> Self;
}
impl Element for BesideText {
    type PrepaintState = Vec<AnyElement>;
    type RequestLayoutState = ();
}
pub const CONTEXT: &str;
#[derive(Clone)]
pub struct Dictionary { .. }
impl Dictionary {
    pub fn knows(&self, word: &str) -> bool;
    pub fn load(files: Option<(PathBuf, PathBuf)>, own_words: PathBuf) -> Result<Self, String>;
}
pub const FOLLOW_CONTEXT: &str;
pub fn following_bar(editor: &Entity<RichTextView>, cx: &App) -> Option<AnyElement>;
pub const IDLE_AFTER: Duration;
pub fn keymap() -> Vec<KeyBinding>;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Missing { Gap, Word }
#[derive(Clone, Debug, PartialEq)]
pub struct PageLook { pub font: SharedString, pub size: f32, pub measure: f32 }
#[derive(Clone)]
pub struct Placed {
    pub id: BlockId,
    pub ix: usize,
    pub origin: Point<Pixels>,
    pub layout: Rc<BlockLayout>,
}
#[derive(Clone, Debug, PartialEq)]
pub enum RichTextEvent {
    Changed { composing: bool },
    SelectionChanged,
    Scrolled,
    Idle,
    WordLearned(String),
    WordNotLearned(String, String),
    WordIgnored(String),
    PremiseMade(usize),
    Nothing(Missing),
}
pub struct RichTextView {
    pub editor: Editor,
    pub shared: Rc<RefCell<Shared>>,
    pub typography: Typography,
    pub palette: Palette,
    pub name: SharedString,
    pub affinity: Affinity,
    pub read_only: bool,
    pub selection_commands: Vec<(gpui_kit::SharedString, Box<dyn gpui_kit::Action>)>,
    pub reading_commands: bool,
    pub is_essay: bool,
    pub smart_punctuation: bool,
    pub keep_in_middle: bool,
    pub dim_inactive: bool,
    pub set_aside: bool,
    pub watched: Option<Watched>,
    pub least_margin: f32,
    pub highlights: Vec<(BlockId, Range<usize>)>,
    pub underlined: Vec<(BlockId, Range<usize>)>,
    ..,
}
impl RichTextView {
    pub fn apply_link(&mut self, window: &mut Window, cx: &mut Context<Self>);
    pub fn back_from_followed(&mut self, window: &mut Window, cx: &mut Context<Self>);
    pub fn click_checkbox(&mut self, p: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> bool;
    pub fn close_bar(&mut self, window: &mut Window, cx: &mut Context<Self>);
    pub fn command(&mut self, cmd: FormatCommand, window: &mut Window, cx: &mut Context<Self>) -> bool;
    pub fn commit_composition(&mut self);
    pub fn copy(&mut self, cx: &mut Context<Self>) -> bool;
    pub fn cut(&mut self, window: &mut Window, cx: &mut Context<Self>);
    pub fn delete_selection(&mut self, window: &mut Window, cx: &mut Context<Self>);
    pub fn find_query(&self, cx: &gpui_kit::App) -> String;
    pub fn find_step(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>);
    pub fn focus_editor(&self, window: &mut Window, cx: &mut App);
    pub fn follow_word(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool;
    pub fn followed(&self) -> Option<&str>;
    pub fn go_to_block(&mut self, block: BlockId, window: &mut Window, cx: &mut Context<Self>);
    pub fn go_to_place(&mut self, caret: usize, scrolled: f32, window: &mut Window, cx: &mut Context<Self>);
    pub fn has_dictionary(&self) -> bool;
    pub fn has_gaps(&self) -> bool;
    pub fn ignore_words(&mut self, words: impl IntoIterator<Item = String>, cx: &mut Context<Self>);
    pub fn ignored_words(&self) -> impl Iterator<Item = &String>;
    pub fn insert_at_caret(&mut self, fragment: &str, window: &mut Window, cx: &mut Context<Self>);
    pub fn insert_blocks_at(&mut self, at: Position, blocks: Vec<(BlockKind, Vec<cb_richtext::Container>, cb_richtext::Inline)>, window: &mut Window, cx: &mut Context<Self>);
    pub fn insert_footnote(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool;
    pub fn insert_inline_at(&mut self, at: Position, inline: cb_richtext::Inline, window: &mut Window, cx: &mut Context<Self>);
    pub fn is_dirty(&self) -> bool;
    pub fn labels_before_caret(&self) -> Vec<String>;
    pub fn load_markdown(&mut self, markdown: &str, window: &mut Window, cx: &mut Context<Self>);
    pub fn locked(&self) -> bool;
    pub fn make_room_under_caret(&self, room: Pixels, cx: &mut Context<Self>);
    pub fn mark_gap(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool;
    pub fn mark_saved(&mut self);
    pub fn markdown(&self) -> String;
    pub fn marked_words(&self) -> Vec<String>;
    pub fn move_section(&mut self, heading: BlockId, before: Option<BlockId>, window: &mut Window, cx: &mut Context<Self>) -> bool;
    pub fn move_vertical(&mut self, down: bool, extend: bool, window: &mut Window, cx: &mut Context<Self>);
    pub fn new(markdown: &str, window: &mut Window, cx: &mut Context<Self>) -> Self;
    pub fn next_gap(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool;
    pub fn open_bar(&mut self, kind: BarKind, window: &mut Window, cx: &mut Context<Self>);
    pub fn open_bar_kind(&self) -> Option<BarKind>;
    pub fn open_replace(&mut self, window: &mut Window, cx: &mut Context<Self>);
    pub fn outline(&self) -> Vec<cb_richtext::OutlineItem>;
    pub fn page_width(&self) -> f32;
    pub fn paragraphs_checked(&self) -> usize;
    pub fn paste(&mut self, plain: bool, as_markdown: bool, window: &mut Window, cx: &mut Context<Self>);
    pub fn place(&self) -> (usize, f32);
    pub fn remove_time(&mut self, block: BlockId, time: &VideoTime, window: &mut Window, cx: &mut Context<Self>) -> bool;
    pub fn replace_all(&mut self, window: &mut Window, cx: &mut Context<Self>);
    pub fn replace_current(&mut self, window: &mut Window, cx: &mut Context<Self>);
    pub fn replace_text(&mut self, markdown: &str, window: &mut Window, cx: &mut Context<Self>);
    pub fn room_beside(&self, width: f32) -> f32;
    pub fn save_markdown(&self) -> String;
    pub fn scroll_by(&mut self, dy: Pixels, cx: &mut Context<Self>);
    pub fn scroll_handle(&self) -> TextScroll;
    pub fn set_bibliography(&mut self, works: Vec<(String, Vec<String>)>, written: &[String], window: &mut Window, cx: &mut Context<Self>) -> bool;
    pub fn set_dictionary(&mut self, dictionary: Option<Dictionary>, cx: &mut Context<Self>);
    pub fn set_link(&mut self, url: Option<&str>, window: &mut Window, cx: &mut Context<Self>);
    pub fn set_look(&mut self, look: PageLook, cx: &mut Context<Self>);
    pub fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>);
    pub fn shift_section(&mut self, heading: BlockId, down: bool, window: &mut Window, cx: &mut Context<Self>) -> bool;
    pub fn show_document(&mut self, doc: cb_richtext::Document, cx: &mut Context<Self>);
    pub fn show_passage(&mut self, passage: Selection, window: &mut Window, cx: &mut Context<Self>);
    pub fn toggle_premise(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool;
    pub fn toolbar_state(&self) -> ToolbarState;
    pub fn under_bar(&self) -> f32;
    pub fn use_studio_style(&mut self, prose_family: impl Into<SharedString>);
    pub fn wheel(&mut self, e: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>);
    pub fn with_editor(editor: Editor, window: &mut Window, cx: &mut Context<Self>) -> Self;
    pub fn word_count(&self) -> usize;
    pub fn zoom(&self) -> f32;
}
impl EntityInputHandler for RichTextView {}
impl EventEmitter<RichTextEvent> for RichTextView {}
impl Focusable for RichTextView {}
impl Render for RichTextView {}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollAnchor { pub block: BlockId, pub offset: Pixels }
pub struct Shared {
    pub cache: HashMap<BlockId, Rc<BlockLayout>>,
    pub visible: Vec<Placed>,
    pub bounds: Option<Bounds<Pixels>>,
    pub column_width: Option<Pixels>,
    pub scroll: Option<ScrollAnchor>,
    pub autoscroll: bool,
    pub centre: bool,
    pub shaped: usize,
    pub numbers: notes::Numbers,
    ..,
}
impl Shared {
    pub fn height(&self, b: &cb_richtext::Block, width: Pixels, t: &Typography) -> Pixels;
    pub fn hit_test(&self, p: Point<Pixels>) -> Option<(BlockId, usize, Affinity)>;
    pub fn layout(&mut self, b: &cb_richtext::Block, width: Pixels, t: &Typography, p: &Palette, window: &Window) -> Rc<BlockLayout>;
    pub fn placed(&self, id: BlockId) -> Option<&Placed>;
}
#[derive(Clone)]
pub struct TextScroll(_);
impl ScrollbarHandle for TextScroll {}
pub enum Thing { There(AnyElement), Made(Box<dyn FnOnce() -> AnyElement>) }
pub type Watched = Rc<dyn Fn(&App) -> Option<VideoTime>>;
pub mod layout {
    pub struct BlockLayout {
        pub rev: u64,
        pub width: Pixels,
        pub zoom: f32,
        pub dimmed: bool,
        pub m: Metrics,
        pub pieces: Vec<Piece>,
        pub line_starts: Vec<usize>,
        pub rows: Vec<Row>,
        pub text_height: Pixels,
        pub height: Pixels,
        pub above: Pixels,
        pub text_origin: Point<Pixels>,
        pub text: SharedString,
        pub runs: Vec<TextRun>,
        pub seg_ends: Vec<usize>,
    }
    impl BlockLayout {
        pub fn first_wrapped(&self) -> Option<&WrappedLine>;
        pub fn hit(&self, p: Point<Pixels>) -> (usize, Affinity);
        pub fn matches(&self, b: &Block, width: Pixels, zoom: f32) -> bool;
        pub fn offset_at(&self, row: usize, x: Pixels) -> (usize, Affinity);
        pub fn position(&self, offset: usize, affinity: Affinity) -> Point<Pixels>;
        pub fn row_for(&self, offset: usize, affinity: Affinity) -> usize;
        pub fn row_range(&self, row: usize) -> Range<usize>;
        pub fn x_for(&self, row: usize, offset: usize) -> Pixels;
    }
    pub const BODY_SIZE: f32;
    pub fn estimate_height(b: &Block, width: Pixels, t: &Typography) -> Pixels;
    pub fn font_size_for(kind: &BlockKind) -> f32;
    pub const ITEM_INDENT: f32;
    pub fn layout_block(b: &Block, width: Pixels, t: &Typography, p: &Palette, window: &Window) -> BlockLayout;
    pub fn layout_block_with(b: &Block, width: Pixels, t: &Typography, p: &Palette, window: &Window, prev: Option<&BlockLayout>, segmented: bool) -> BlockLayout;
    pub struct LongLine { pub start: usize, pub len: usize, pub width: f64, pub segs: Vec<LongSeg> }
    impl LongLine {
        pub fn index_at(&self, x: f64) -> usize;
        pub fn x_at(&self, off: usize) -> f64;
    }
    pub struct LongSeg {
        pub start: usize,
        pub x0: f64,
        pub layout: Arc<LineLayout>,
        pub breaks: Arc<Vec<usize>>,
    }
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Metrics {
        pub font_size: Pixels,
        pub line_height: Pixels,
        pub bold: bool,
        pub mono: bool,
        pub space_before: Pixels,
        pub space_after: Pixels,
        pub indent: Pixels,
    }
    pub fn metrics(b: &Block, t: &Typography) -> Metrics;
    pub const NOTE_INDENT: f32;
    #[derive(Clone, Debug)]
    pub struct Palette {
        pub text: Hsla,
        pub muted: Hsla,
        pub link: Hsla,
        pub selection: Hsla,
        pub caret: Hsla,
        pub quote_bar: Hsla,
        pub code_bg: Hsla,
        pub rule: Hsla,
        pub squiggle: Hsla,
        pub search: Hsla,
        pub gap: Hsla,
        pub remark: Hsla,
    }
    impl Palette {
        pub fn dimmed(&self) -> Self;
        pub fn studio(light: bool) -> Self;
    }
    impl Default for Palette {}
    pub enum Piece { Wrapped(WrappedLine), Long(LongLine) }
    pub const PREMISE_INDENT: f32;
    pub const QUOTE_INDENT: f32;
    #[derive(Clone, Debug, PartialEq)]
    pub struct Row {
        pub line: usize,
        pub start: usize,
        pub end: usize,
        pub y: Pixels,
        pub last_in_line: bool,
        pub x0: f64,
    }
    pub const SEGMENT_LEN: usize;
    pub const SEGMENT_MIN_LINE: usize;
    pub fn slice_runs(runs: &[TextRun], range: Range<usize>) -> Vec<TextRun>;
    pub fn style_tokens(kind: &BlockKind, quoted: bool) -> (f32, f32, bool, bool, f32, f32);
    pub fn text_runs(b: &Block, m: &Metrics, t: &Typography, p: &Palette) -> Vec<TextRun>;
    #[derive(Clone, Debug)]
    pub struct Typography {
        pub body: SharedString,
        pub mono: SharedString,
        pub zoom: f32,
        pub measure: f32,
    }
    impl Default for Typography {}
}
pub mod toolbar {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum FormatCommand {
        Bold,
        Italic,
        Underline,
        Strikethrough,
        Normal,
        Title,
        Heading(u8),
        Quote,
        Premise,
        BulletedList,
        NumberedList,
        Checklist,
        ToggleChecked,
        Indent,
        Outdent,
        Link,
        RemoveLink,
        Footnote,
        Gap,
        Undo,
        Redo,
        SelectAll,
        Copy,
        Cut,
        Paste,
        PastePlain,
        PasteMarkdown,
        Find,
        FindNext,
        FindPrevious,
        ZoomIn,
        ZoomOut,
        ZoomReset,
    }
    impl FormatCommand { pub fn for_style(style: ParagraphStyle) -> Option<FormatCommand>; }
    pub fn formatting_toolbar(editor: &Entity<RichTextView>, width: f32, cx: &App) -> impl IntoElement;
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum ParagraphStyle { Normal, Title, Heading(u8), Quote, Premise, Footnote, Other }
    impl ParagraphStyle { pub fn label(self) -> &'static str; }
    #[derive(Clone, Debug, PartialEq)]
    pub struct ToolbarState {
        pub marks: Marks,
        pub style: ParagraphStyle,
        pub list: Option<ListChoice>,
        pub in_quote: bool,
        pub link: Option<String>,
        pub can_undo: bool,
        pub can_redo: bool,
        pub read_only: bool,
        pub title_allowed: bool,
        pub headings_allowed: bool,
        pub zoom: f32,
        pub find_open: bool,
    }
}
```

---

## cb-ui-screens

```rust
pub use book::BookScreen;
pub use capture::CaptureOverlay;
pub use dialogue::DialogueScreen;
pub use essay::EssayScreen;
pub use history::HistoryScreen;
pub use insert::InsertPicker;
pub use lessons::LessonsScreen;
pub use reader::ReaderScreen;
pub use settings::SettingsScreen;
pub use trash::TrashScreen;
pub use video::VideoScreen;
pub use welcome::WelcomeScreen;
actions!(screens, [SaveEssay, RenameEssay, InsertFromBook, Submit, RenameDialogue, KeepWorkedOut, ExportToWord, ExportToPdf, PrintEssay, ToggleSpelling, ToggleDimParagraphs, SetTargetLength, GoThroughNew, PairNotes, AddBibliography, PutAside, WriteRemark, WriteObjection, WrittenBefore, GoToChapter, LeaveNote, ShowEssayBeside]);
gpui_kit::assets::icon_assets!(pub ScreenIcons, [Lightbulb, CircleQuestionMark, TextQuote, Gem, BookMarked, MessageCircle, CornerDownLeft, RotateCcw, RotateCw, Play, Pause, Volume2, VolumeX, PenLine, Quote, FolderOpen, Lock, LockOpen, Glasses, Bookmark, MessageSquareText, MoveHorizontal]);
pub fn keymap() -> Vec<KeyBinding>;
pub fn open_file(ws: &gpui_kit::Entity<Workspace>, path: std::path::PathBuf, window: &mut gpui_kit::Window, cx: &mut App);
pub fn register(cx: &mut App);
pub fn relative_date(ts: Timestamp, now: Timestamp) -> String;
pub fn save_open_edit(cx: &App) -> Option<cb_api::Pending<u32>>;
pub fn save_open_essays(cx: &App) -> Vec<cb_api::Pending<()>>;
pub fn save_open_note(cx: &App) -> Option<cb_api::Pending<()>>;
pub struct ScreenAssets;
impl AssetSource for ScreenAssets {}
pub mod anywhere {
    actions!(capture_window, [CloseWindow, NextControl, PreviousControl]);
    pub struct CaptureWindow { pub overlay: Entity<CaptureOverlay>, .. }
    impl CaptureWindow {
        pub fn bring_in(&mut self, selected: &cb_text::passage::Selected, window: &mut Window, cx: &mut Context<Self>);
        pub fn new(close: Rc<dyn Fn(&mut Window, &mut App)>, window: &mut Window, cx: &mut Context<Self>) -> Self;
    }
    impl Render for CaptureWindow {}
    pub fn open_over_the_page(window: &mut Window, cx: &mut App);
    pub fn set_shortcut_state(state: ShortcutState, cx: &mut App);
    pub struct ShortcutPicker { pub now: Option<Option<String>>, pub selection: Entity<Toggle>, .. }
    impl ShortcutPicker {
        pub fn listen(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn new(cx: &mut Context<Self>) -> Self;
    }
    impl Render for ShortcutPicker {}
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum ShortcutState { #[default] Quiet, Works, Taken }
    impl Global for ShortcutState {}
    pub const WINDOW_SIZE: (f32, f32);
}
pub mod backups {
    pub struct BackupsPage {
        pub shown: Option<Backups>,
        pub asking: Option<String>,
        pub bring_in_says: Option<SharedString>,
        ..,
    }
    impl BackupsPage {
        pub fn back_up_now(&mut self, cx: &mut Context<Self>);
        pub fn bring_in(&mut self, folder: PathBuf, cx: &mut Context<Self>);
        pub fn new(cx: &mut Context<Self>) -> Self;
    }
    impl Render for BackupsPage {}
    pub fn set_restart(cx: &mut App, restart: impl Fn(&mut Window, &mut App) + 'static);
}
pub mod book {
    pub struct BookScreen {
        pub view: BookView,
        pub entries: Vec<EntrySummary>,
        pub selected: Option<EntryId>,
        pub detail: Option<EntryDetail>,
        pub made_from: Option<from_lesson::MadeFrom>,
        pub bears: Option<Entity<bears::BearsOn>>,
        pub menu_open: bool,
        pub focus: FocusHandle,
        pub panel: FocusHandle,
        pub trashed: Vec<EntryId>,
        pub picked: Vec<EntrySummary>,
        pub review: Option<Entity<Review>>,
        pub pairing: Option<Entity<pair::PairView>>,
        ..,
    }
    impl BookScreen {
        pub fn bring_back_changes(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn clear_picked(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn close_note(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn delete_selected(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn edit_note(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn editing(&self) -> Option<&Entity<NoteForm>>;
        pub fn essay_from_picked(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn look_again(&mut self, id: EntryId, window: &mut Window, cx: &mut Context<Self>);
        pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self;
        pub fn open_history(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn pick(&mut self, id: EntryId, cx: &mut Context<Self>);
        pub fn pick_to(&mut self, id: EntryId, more: bool, cx: &mut Context<Self>);
        pub fn refresh_selected(&mut self, cx: &mut Context<Self>);
        pub fn reload(&mut self, cx: &mut Context<Self>);
        pub fn reword(&mut self, id: EntryId, window: &mut Window, cx: &mut Context<Self>);
        pub fn select(&mut self, id: EntryId, cx: &mut Context<Self>);
        pub fn set_view(&mut self, v: BookView, cx: &mut Context<Self>);
        pub fn show_all_readings(&mut self, all: bool, cx: &mut Context<Self>);
        pub fn start_pairing(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn start_review(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn top_note(&self) -> Option<EntryId>;
        pub fn undo_delete(&mut self, window: &mut Window, cx: &mut Context<Self>);
    }
    impl Render for BookScreen {}
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum BookView { All, Inbox, Quotes, Thoughts, Questions, ToRead, Archived }
    impl BookView {
        pub const ALL: [BookView; 7];
        pub fn query(self, text: String) -> EntryQuery;
    }
    pub const CONTEXT: &str;
    pub struct NoteForm {
        pub text: Entity<TextareaState>,
        pub title: Entity<InputState>,
        pub kind: EntryKind,
        pub tags: Vec<String>,
        pub tag: Entity<InputState>,
        pub author: Entity<InputState>,
        pub work: Entity<InputState>,
        pub place: Entity<InputState>,
        ..,
    }
    impl NoteForm {
        pub fn add_tag(&mut self, typed: &str, window: &mut Window, cx: &mut Context<Self>);
        pub fn cancel(&mut self, cx: &mut Context<Self>);
        pub fn is_changed(&self, cx: &App) -> bool;
        pub fn new(d: &EntryDetail, window: &mut Window, cx: &mut Context<Self>) -> Self;
        pub fn remove_tag(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>);
        pub fn save(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn set_kind(&mut self, kind: EntryKind, window: &mut Window, cx: &mut Context<Self>);
    }
    impl EventEmitter<FormDone> for NoteForm {}
    impl Render for NoteForm {}
    pub mod bears {
        pub struct BearsOn { .. }
        impl BearsOn {
            pub fn leave_out(&mut self, note: EntryId, out: bool, window: &mut Window, cx: &mut Context<Self>);
            pub fn notes(&self) -> Vec<EntrySummary>;
            pub fn open_picker(&mut self, window: &mut Window, cx: &mut Context<Self>);
        }
        impl Render for BearsOn {}
    }
}
pub mod capture {
    pub struct CaptureOverlay {
        pub kind: Option<EntryKind>,
        pub private: bool,
        pub kept: bool,
        pub context: Option<CaptureContext>,
        pub source: Option<NoteSource>,
        pub lesson: Option<LessonPlace>,
        pub video: Option<VideoTime>,
        pub offered: Option<Passage>,
        ..,
    }
    impl CaptureOverlay {
        pub fn add_offered(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn bring_in(&mut self, selected: &Selected, window: &mut Window, cx: &mut Context<Self>);
        pub fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn focus(&self, cx: &App) -> FocusHandle;
        pub fn input(&self) -> &Entity<TextareaState>;
        pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self;
        pub fn set_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>);
        pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn text(&self, cx: &App) -> String;
    }
    impl Render for CaptureOverlay {}
    pub const CONTEXT: &str;
    pub fn load_unkept(cx: &mut App);
}
pub mod citing {
    pub struct CitationStyle { .. }
    impl CitationStyle { pub fn new(cx: &mut Context<Self>) -> Self; }
    impl Render for CitationStyle {}
}
pub mod dialogue {
    pub const CONTEXT: &str;
    pub struct DialogueScreen {
        pub view: Option<DialogueView>,
        pub mode: DialogueMode,
        pub notes: Option<Vec<String>>,
        pub composer: Entity<TextareaState>,
        pub transcript: ScrollHandle,
        pub error: Option<String>,
        ..,
    }
    impl DialogueScreen {
        pub fn answer_again(&mut self, depth: Depth, window: &mut Window, cx: &mut Context<Self>);
        pub fn begin_essay(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn cancel_change(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn change_last(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn choose_depth(&mut self, depth: Depth, window: &mut Window, cx: &mut Context<Self>);
        pub fn choose_mode(&mut self, mode: DialogueMode, window: &mut Window, cx: &mut Context<Self>);
        pub fn composer_focus(&self, cx: &App) -> FocusHandle;
        pub fn copy_dialogue(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn depth(&self) -> Depth;
        pub fn go_to_chapter(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn is_busy(&self) -> bool;
        pub fn is_changing(&self) -> bool;
        pub fn keep_objection(&self, words: String, window: &mut Window, cx: &mut App);
        pub fn keep_worked_out(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn lesson_say(&mut self, say: LessonSay, window: &mut Window, cx: &mut Context<Self>);
        pub fn name_box(&self) -> Option<&Entity<NameBox>>;
        pub fn new(id: Option<DialogueId>, window: &mut Window, cx: &mut Context<Self>) -> Self;
        pub fn rename(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn say(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>);
        pub fn send(&mut self, move_id: Option<String>, window: &mut Window, cx: &mut Context<Self>);
        pub fn set_draft(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>);
        pub fn start_again(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn stays(&self) -> Option<&'static str>;
        pub fn working(&self) -> Option<&Entity<WorkingLine>>;
        pub fn write_note(&mut self, window: &mut Window, cx: &mut Context<Self>);
    }
    impl Render for DialogueScreen {}
    pub mod keep {
        pub struct Keep { pub points: Vec<Point>, pub nothing: Option<String>, .. }
        impl Keep {
            pub fn keep(&mut self, window: &mut Window, cx: &mut Context<Self>);
            pub fn tick(&mut self, ix: usize, on: bool, cx: &mut Context<Self>);
            pub fn working(&self) -> Option<&Entity<WorkingLine>>;
        }
        impl Render for Keep {}
        pub struct Point { pub text: Entity<TextareaState>, pub ticked: bool, .. }
        impl Point { pub fn is_own(&self, cx: &App) -> bool; }
    }
}
pub mod earlier {
    pub struct Earlier { pub note: Option<EarlierNote>, .. }
    impl Earlier {
        pub fn hide(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn shared(cx: &mut App) -> Entity<Self>;
    }
    impl Render for Earlier {}
}
pub mod essay {
    pub const ASK: &str;
    pub const CONTEXT: &str;
    pub struct EssayScreen {
        pub editor: Entity<RichTextView>,
        pub doc: Option<DocMeta>,
        pub target: Option<u32>,
        pub pane: Pane,
        pub side_open: bool,
        pub suggestions: Vec<Suggestion>,
        pub written: written::Written,
        pub sources: Vec<RankedResource>,
        pub cuttings: Entity<cuttings::Cuttings>,
        pub stands: Entity<stands::Stands>,
        pub argument: Entity<argument::Argument>,
        pub margin: Entity<margin::Margin>,
        pub stopped: stopped::Stopped,
        pub critic: Entity<critic::Critic>,
        pub discuss: Entity<TextareaState>,
        ..,
    }
    impl EssayScreen {
        pub fn add_bibliography(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn aside(&self) -> &gpui_kit::Entity<Aside>;
        pub fn bring_back_unsaved(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn cite_reading(&mut self, reading: Resource, window: &mut Window, cx: &mut Context<Self>);
        pub fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn discard_unsaved(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn edit_target(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn export_to_pdf(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn export_to_word(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn folders(&self) -> Vec<String>;
        pub fn go_to_chapter(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn go_to_words(&mut self, words: String, window: &mut Window, cx: &mut Context<Self>);
        pub fn insert_note(&mut self, id: cb_types::EntryId, kind: EntryKind, window: &mut Window, cx: &mut Context<Self>);
        pub fn is_asking(&self) -> bool;
        pub fn is_saved(&self) -> bool;
        pub fn keep_mine(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn leave_note(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn look_outside(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn move_to(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn name_box(&self) -> Option<&Entity<NameBox>>;
        pub fn new(doc: Option<DocId>, window: &mut Window, cx: &mut Context<Self>) -> Self;
        pub fn open_cited_book(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn open_insert_picker(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn print(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn put_aside(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn put_back(&mut self, cutting: Cutting, window: &mut Window, cx: &mut Context<Self>);
        pub fn rename(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn restore_version(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>);
        pub fn save(&mut self, reason: SaveReason, window: &mut Window, cx: &mut Context<Self>);
        pub fn set_aside(&mut self, notes: Vec<EntryId>, window: &mut Window, cx: &mut Context<Self>);
        pub fn set_pane(&mut self, pane: Pane, cx: &mut Context<Self>);
        pub fn set_target(&mut self, target: Option<u32>, window: &mut Window, cx: &mut Context<Self>);
        pub fn show_beside(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn title(&self) -> SharedString;
        pub fn toggle_side(&mut self, cx: &mut Context<Self>);
        pub fn use_that_version(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn write_objection(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn write_remark(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn written_before(&mut self, window: &mut Window, cx: &mut Context<Self>);
    }
    impl Render for EssayScreen {}
    impl gpui_kit::Focusable for EssayScreen {}
    pub fn last_essay(cx: &App) -> Option<Entity<EssayScreen>>;
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Pane { Outline, Argument, Related, Sources, Discuss }
    pub fn parse_target_words(raw: &str) -> Result<Option<u32>, &'static str>;
    pub fn source_actions(r: &RankedResource) -> (Option<SafeLink>, Option<SafeLink>);
    pub mod critic {
        pub struct Critic { pub points: Vec<Point>, pub said: Option<SharedString>, .. }
        impl Critic {
            pub fn discuss(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>);
            pub fn dismiss(&mut self, ix: usize, cx: &mut Context<Self>);
            pub fn is_reading(&self) -> bool;
            pub fn keep(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>);
            pub fn read(&mut self, whole: bool, cx: &mut Context<Self>);
            pub fn show(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>);
            pub fn stop(&mut self, cx: &mut Context<Self>);
            pub fn working(&self) -> Option<&Entity<WorkingLine>>;
        }
        impl Render for Critic {}
        pub struct Point { pub quote: String, pub question: String, pub stands: bool, .. }
    }
    pub mod second {
        pub struct SecondView {
            pub editor: Entity<RichTextView>,
            pub essay: Option<WeakEntity<EssayScreen>>,
            ..,
        }
        impl Render for SecondView {}
        impl gpui_kit::Focusable for SecondView {}
    }
    pub mod stopped {
        #[derive(Default)]
        pub struct Stopped { pub shown: Option<String>, .. }
        impl Stopped { pub fn is_writing(&self) -> bool; }
    }
}
pub mod essay_look {
    pub struct EssayLookPage {
        pub marks: Entity<Toggle>,
        pub middle: Entity<Toggle>,
        pub dim_other: Entity<Toggle>,
        ..,
    }
    impl EssayLookPage {
        pub fn new(cx: &mut Context<Self>) -> Self;
        pub fn set(&mut self, edit: SettingsEdit, window: &mut Window, cx: &mut Context<Self>);
    }
    impl Render for EssayLookPage {}
}
pub mod essays_folder {
    pub struct EssaysFolderPicker {
        pub shown: Option<EssaysFolder>,
        pub asking: Option<PathBuf>,
        ..,
    }
    impl EssaysFolderPicker {
        pub fn ask_about(&mut self, folder: PathBuf, cx: &mut Context<Self>);
        pub fn keep_in(&mut self, folder: PathBuf, move_them: bool, cx: &mut Context<Self>);
        pub fn new(cx: &mut Context<Self>) -> Self;
    }
    impl Render for EssaysFolderPicker {}
}
pub mod from_lesson {
    pub fn begin_essay(at: LessonRef, question: String, window: &mut Window, cx: &mut App);
    pub fn discuss(at: LessonRef, again: bool, window: &mut Window, cx: &mut App);
    #[derive(Clone, Debug)]
    pub struct MadeFrom { pub place: LessonPlace, pub course: Option<Course> }
    pub fn write_note(place: LessonPlace, source: NoteSource, question: Option<String>, window: &mut Window, cx: &mut App);
}
pub mod history {
    pub struct HistoryScreen {
        pub snapshots: Vec<SnapshotMeta>,
        pub selected: Option<i64>,
        pub shown: Option<(i64, String)>,
        ..,
    }
    impl HistoryScreen {
        pub fn new(doc: DocId, title: String, window: &mut Window, cx: &mut Context<Self>) -> Self;
        pub fn restore(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn select(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>);
    }
    impl Render for HistoryScreen {}
    pub struct NoteHistory {
        pub versions: Vec<NoteVersion>,
        pub current: usize,
        pub selected: usize,
        pub focus: FocusHandle,
        ..,
    }
    impl NoteHistory {
        pub fn new(detail: EntryDetail, book: WeakEntity<BookScreen>, _window: &mut Window, cx: &mut Context<Self>) -> Self;
    }
    impl Render for NoteHistory {}
    #[derive(Clone, Debug)]
    pub enum NoteVersion { Original(OriginalText), Rewrite(Refinement) }
}
pub mod insert {
    pub fn insert_entry(essay: Entity<EssayScreen>, target: InsertTarget, format: InsertFormat, window: &mut Window, cx: &mut App);
    pub struct InsertPicker { .. }
    impl InsertPicker {
        pub fn focus(&self, cx: &App) -> FocusHandle;
        pub fn for_question(bears: Entity<BearsOn>, question: EntryId, window: &mut Window, cx: &mut Context<Self>) -> Self;
        pub fn found(&self) -> Vec<EntryId>;
        pub fn new(essay: Entity<EssayScreen>, window: &mut Window, cx: &mut Context<Self>) -> Self;
    }
    impl Render for InsertPicker {}
}
pub mod lessons {
    actions!(lessons, [NextChapter, PreviousChapter]);
    pub fn add(from: LessonsFrom, window: &mut Window, cx: &mut App);
    pub fn add_from_clipboard(window: &mut Window, cx: &mut App);
    pub fn add_from_file(window: &mut Window, cx: &mut App);
    pub struct Adding { pub says: Says, pub copied: bool, .. }
    impl Adding {
        pub fn copy(&mut self, cx: &mut Context<Self>);
        pub fn update(&mut self, window: &mut Window, cx: &mut Context<Self>);
    }
    impl Render for Adding {}
    pub struct BookPage {
        pub id: CourseId,
        pub view: Option<CourseView>,
        pub page: Option<Page>,
        pub scroll: ScrollHandle,
        pub focus: FocusHandle,
        pub problem: Option<SharedString>,
        ..,
    }
    impl BookPage {
        pub fn back_to_before(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn bring_back(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn fold(&mut self, key: &str, cx: &mut Context<Self>);
        pub fn go(&mut self, at: LessonRef, window: &mut Window, cx: &mut Context<Self>);
        pub fn is_unfolded(&self, key: &str) -> bool;
        pub fn open(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>);
        pub fn pages(&self) -> Vec<Page>;
        pub fn place(&self, idea: &str) -> Option<LessonPlace>;
        pub fn remove(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn save_copy(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn source(&self) -> Option<NoteSource>;
        pub fn title(&self) -> Option<SharedString>;
    }
    impl Render for BookPage {}
    pub fn how_to_write(window: &mut Window, cx: &mut App);
    pub struct HowTo { pub copied: bool, .. }
    impl HowTo { pub fn copy(&mut self, cx: &mut Context<Self>); }
    impl Render for HowTo {}
    pub struct LessonsScreen { pub course: Option<CourseId>, pub focus: FocusHandle, .. }
    impl LessonsScreen {
        pub fn book(&self) -> Option<&Entity<BookPage>>;
        pub fn list(&self) -> Option<&Entity<ListPage>>;
        pub fn new(course: Option<CourseId>, window: &mut Window, cx: &mut Context<Self>) -> Self;
    }
    impl Render for LessonsScreen {}
    pub struct ListPage { pub books: Option<Vec<CourseSummary>>, pub focus: FocusHandle, .. }
    impl Render for ListPage {}
    #[derive(Clone, Debug, PartialEq)]
    pub enum Page { Front, Chapter(String), Gone }
    #[derive(Clone, Debug, PartialEq)]
    pub enum Says { Mistakes(Vec<String>), LeftOut(Vec<String>), Known(KnownLessons, LessonsCheck) }
    pub fn show(at: LessonRef, window: &mut Window, cx: &mut App);
}
pub mod meaning {
    pub struct Meaning { pub state: State, .. }
    impl Meaning {
        pub fn get(&mut self, cx: &mut Context<Self>);
        pub fn look(&mut self, cx: &mut Context<Self>);
        pub fn shared(cx: &mut App) -> Entity<Self>;
        pub fn stop(&mut self, cx: &mut Context<Self>);
    }
    impl Render for Meaning {}
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub enum State {
        Quiet,
        Missing { name: String, why: Option<String> },
        Getting { name: String, percent: Option<u64> },
        Got,
    }
}
pub mod online {
    pub fn is_known(cx: &App) -> bool;
    pub fn is_offline(cx: &App) -> bool;
    pub struct Online { .. }
    impl Online { pub fn new(sites: bool, cx: &mut Context<Self>) -> Self; }
    impl Render for Online {}
}
pub mod reader {
    actions!(reader, [FindInBook, QuoteInEssay, MarkWords, KeepInBook, DiscussWords, CopyWords, LeaveBar, ZoomIn, ZoomOut, FitWidth, GoToPage, NameTheBook]);
    pub fn keep_read_pages_in(folder: PathBuf);
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Problem { Gone, Locked, Damaged, Protected }
    impl Problem { pub fn says(self) -> &'static str; }
    pub struct ReaderScreen {
        pub id: BookId,
        pub focus: FocusHandle,
        pub row: Option<BookFile>,
        pub problem: Option<Problem>,
        pub scroll: ScrollHandle,
        pub selected: Option<(Spot, Spot)>,
        pub marks: Vec<BookMark>,
        pub chosen: Option<BookMarkId>,
        ..,
    }
    impl ReaderScreen {
        pub fn ask_for_names(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn ask_for_page(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn copy_words(&mut self, cx: &mut Context<Self>);
        pub fn discuss_epub(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn epub_chapter(&self, cx: &App) -> Option<usize>;
        pub fn epub_contents(&self) -> Vec<String>;
        pub fn epub_is_open(&self) -> bool;
        pub fn epub_text(&self) -> Option<Entity<RichTextView>>;
        pub fn find(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn found_on(&self, page: usize) -> bool;
        pub fn go_to(&mut self, page: usize, cx: &mut Context<Self>);
        pub fn go_to_label(&mut self, wanted: &str, window: &mut Window, cx: &mut Context<Self>);
        pub fn go_to_part(&mut self, line: usize, window: &mut Window, cx: &mut Context<Self>);
        pub fn has_words(&self, page: usize) -> bool;
        pub fn is_open(&self) -> bool;
        pub fn keep_epub_as_note(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn mark_selected(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn name(&mut self, title: Option<String>, author: Option<String>, window: &mut Window, cx: &mut Context<Self>);
        pub fn new(id: BookId, window: &mut Window, cx: &mut Context<Self>) -> Self;
        pub fn page_read(&self) -> usize;
        pub fn place(&self) -> (usize, f32);
        pub fn quote_in_essay(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn remove_epub_mark(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn remove_mark(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn show_quoted(&mut self, words: String, label: Option<String>, cx: &mut Context<Self>);
        pub fn undo_remove(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn where_is(&self, page: usize) -> (f32, f32, f32);
    }
    impl Render for ReaderScreen {}
}
pub mod reading {
    pub struct ReadingList {
        pub items: Option<Vec<ReadingItem>>,
        pub read_open: bool,
        pub undo: Option<(ReadingItem, &'static str)>,
        ..,
    }
    impl ReadingList {
        pub fn mark_read(&mut self, item: &ReadingItem, window: &mut Window, cx: &mut Context<Self>);
        pub fn put_back(&mut self, item: &ReadingItem, window: &mut Window, cx: &mut Context<Self>);
        pub fn remove(&mut self, item: &ReadingItem, window: &mut Window, cx: &mut Context<Self>);
        pub fn shared(cx: &mut App) -> Entity<Self>;
        pub fn toggle(&mut self, reading: &Resource, from: Option<ReadingFrom>, window: &mut Window, cx: &mut Context<Self>);
        pub fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn waiting(&self, reading: &Resource) -> Option<&ReadingItem>;
    }
}
pub mod review {
    pub struct Review {
        pub notes: Option<Vec<EntryId>>,
        pub at: usize,
        pub detail: Option<EntryDetail>,
        ..,
    }
    impl Review {
        pub fn archive(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn back(&mut self, cx: &mut Context<Self>);
        pub fn editing(&self) -> Option<&Entity<TextareaState>>;
        pub fn keep(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn new(page: EntityId, focus: FocusHandle, close: Close, cx: &mut Context<Self>) -> Self;
        pub fn save_edit(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn start_edit(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn use_it(&mut self, window: &mut Window, cx: &mut Context<Self>);
    }
    impl Render for Review {}
}
pub mod settings {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Page { Appearance, Writing, Video, LocalAi, Backups, About }
    pub struct SettingsScreen {
        pub page: Page,
        pub ui: Option<UiSettings>,
        pub models: Vec<ModelStatus>,
        pub status: Option<SystemStatus>,
        pub calibration: Option<CalibrationResult>,
        pub backups: Entity<BackupsPage>,
        pub pause: Entity<Toggle>,
        pub meaning: Entity<Meaning>,
        pub shortcut: Entity<ShortcutPicker>,
        pub essays_folder: Entity<EssaysFolderPicker>,
        pub essay_look: Entity<EssayLookPage>,
        pub downloading: Option<u64>,
        pub citations: Entity<CitationStyle>,
        pub earlier: Entity<Toggle>,
        pub video: Entity<VideoSettingsPage>,
        ..,
    }
    impl SettingsScreen {
        pub fn download(&mut self, model: String, cx: &mut Context<Self>);
        pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self;
        pub fn recalibrate(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn set_text_size(&mut self, scale: f32, window: &mut Window, cx: &mut Context<Self>);
        pub fn set_theme(&mut self, theme: ThemeChoice, window: &mut Window, cx: &mut Context<Self>);
    }
    impl Render for SettingsScreen {}
}
pub mod spelling;
pub mod toggle {
    pub struct Toggle { pub on: Option<bool>, .. }
    impl Toggle {
        pub fn new(label: &'static str, about: &'static str, field: &'static str, read: fn(&Settings) -> bool, cx: &mut Context<Self>) -> Self;
        pub fn set(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>);
    }
    impl Render for Toggle {}
}
pub mod trash {
    #[derive(Clone, Debug, PartialEq)]
    pub enum Asking { One(TrashRef), All }
    pub struct TrashScreen { pub items: Option<Vec<TrashItem>>, pub asking: Option<Asking>, .. }
    impl TrashScreen {
        pub fn delete_for_good(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self;
        pub fn restore(&mut self, item: &TrashItem, window: &mut Window, cx: &mut Context<Self>);
    }
    impl Render for TrashScreen {}
}
pub mod video {
    pub use self::youtube::keep_youtube_in;
    actions!(video, [VideoPlayPause, SpaceInVideo, VideoSkipBack, VideoSkipForward, InsertVideoTimestamp, VideoToggleMute, VideoSlower, VideoFaster, VideoToggleAutoPause, VideoToggleTimeLinks]);
    pub fn active_video(cx: &App) -> Option<Entity<VideoScreen>>;
    pub const CONTEXT: &str;
    pub fn init(cx: &mut App);
    pub fn keymap() -> Vec<KeyBinding>;
    #[derive(Clone, Debug, PartialEq)]
    pub struct LectureMark { pub secs: f64, pub label: SharedString }
    pub fn pause_all(cx: &mut App);
    pub struct VideoScreen {
        pub title: SharedString,
        pub focus: FocusHandle,
        pub snapshot: PlayerSnapshot,
        pub bookmarks: Vec<LectureMark>,
        ..,
    }
    impl VideoScreen {
        pub fn hear(&mut self, message: &str, cx: &mut Context<Self>);
        pub fn insert_timestamp(&mut self, window: &mut Window, cx: &mut Context<Self>);
        pub fn is_auto_paused(&self) -> bool;
        pub fn is_connected(&self) -> bool;
        pub fn is_playing(&self) -> bool;
        pub fn is_told_to_play(&self) -> bool;
        pub fn is_too_small(&self) -> bool;
        pub fn keep_paused(&mut self, cx: &mut Context<Self>);
        pub fn new(path: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self;
        pub fn on_typing(&mut self, in_capture: bool, cx: &mut Context<Self>);
        pub fn place(&self) -> Place;
        pub fn seek_to(&mut self, secs: f64, cx: &mut Context<Self>);
        pub fn set_rate(&mut self, rate: f64, cx: &mut Context<Self>);
        pub fn skip(&mut self, forward: bool, cx: &mut Context<Self>);
        pub fn toggle_mute(&mut self, cx: &mut Context<Self>);
        pub fn toggle_play_pause(&mut self, cx: &mut Context<Self>);
        pub fn was_connected(&self) -> bool;
        pub fn youtube(video: &str, title: SharedString, window: &mut Window, cx: &mut Context<Self>) -> Self;
        pub fn youtube_id(&self) -> Option<&str>;
    }
    impl Focusable for VideoScreen {}
    impl Render for VideoScreen {}
    pub fn watch(time: &VideoTime, window: &mut Window, cx: &mut App);
    pub fn watched_now(cx: &App) -> Option<VideoTime>;
    pub mod auto_pause {
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub enum AutoPauseAction { None, Play, Pause, Resume { seek_to: Option<f64> } }
        #[derive(Clone, Debug)]
        pub struct AutoPauseMachine { .. }
        impl AutoPauseMachine {
            pub fn hold(&mut self, now_ms: u64);
            pub fn intent(&self) -> PlaybackIntent;
            pub fn is_auto_paused(&self) -> bool;
            pub fn is_playing(&self) -> bool;
            pub fn new() -> Self;
            pub fn on_capture_opened(&mut self, now_ms: u64, current_pos_secs: f64, settings: &VideoSettings) -> AutoPauseAction;
            pub fn on_media_ended(&mut self);
            pub fn on_tick(&mut self, now_ms: u64, settings: &VideoSettings) -> AutoPauseAction;
            pub fn on_typing(&mut self, now_ms: u64, current_pos_secs: f64, in_capture: bool, settings: &VideoSettings) -> AutoPauseAction;
            pub fn on_user_pause(&mut self) -> AutoPauseAction;
            pub fn on_user_play(&mut self) -> AutoPauseAction;
            pub fn on_user_seek(&mut self, pos_secs: f64);
            pub fn on_user_toggle(&mut self) -> AutoPauseAction;
            pub fn resume_countdown_ms(&self, now_ms: u64, settings: &VideoSettings) -> Option<u64>;
        }
        impl Default for AutoPauseMachine {}
        pub fn format_timestamp(secs: f64) -> String;
        pub fn format_timestamp_tag(secs: f64) -> String;
        pub fn parse_timestamp(input: &str) -> Option<f64>;
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub enum PlaybackIntent {
            ManuallyPaused,
            Playing,
            AutoPaused { paused_at_secs: f64, last_typed_ms: u64 },
        }
    }
    pub mod player {
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub enum EngineState { #[default] Opening, Playing, Paused, Ended, Failed }
        pub fn path_to_file_uri(path: &Path) -> String;
        pub fn plain_path(path: &Path) -> String;
        #[derive(Clone, Copy, Debug)]
        pub enum PlayerCommand {
            Play,
            Pause,
            Seek(f64),
            SetRate(f64),
            SetVolume(f64),
            SetMuted(bool),
            Frame,
            Close,
        }
        #[derive(Clone, Debug)]
        pub struct PlayerSnapshot {
            pub state: EngineState,
            pub position_secs: f64,
            pub duration_secs: f64,
            pub width: u32,
            pub height: u32,
            pub rate: f64,
            pub volume: f64,
            pub muted: bool,
            pub error: Option<String>,
        }
        impl Default for PlayerSnapshot {}
        pub fn scaled_dimensions(width: u32, height: u32) -> (u32, u32);
        pub struct VideoFrame { pub width: u32, pub height: u32, pub bgra: Vec<u8> }
        pub struct VideoPlayer { .. }
        impl VideoPlayer {
            pub fn open(path: PathBuf, start_pos_secs: f64, initial_rate: f64) -> Self;
            pub fn pause(&self);
            pub fn play(&self);
            pub fn seek(&self, secs: f64);
            pub fn set_muted(&self, muted: bool);
            pub fn set_rate(&self, rate: f64);
            pub fn set_seen(&self, seen: bool);
            pub fn set_volume(&self, volume: f64);
            pub fn snapshot(&self) -> PlayerSnapshot;
            pub fn take_frame_if_newer(&self, last_seq: &mut u64) -> Option<VideoFrame>;
        }
        impl Drop for VideoPlayer {}
    }
    pub mod settings_view {
        pub fn current(cx: &App) -> VideoSettings;
        pub fn init(cx: &mut App);
        pub fn observe<T: 'static>(cx: &mut Context<T>) -> Option<Subscription>;
        pub fn toggle_pause_on_typing(window: &mut Window, cx: &mut App);
        pub fn toggle_time_links(window: &mut Window, cx: &mut App);
        pub struct VideoSettingsPage {
            pub pause_on_typing: Entity<Toggle>,
            pub pause_on_capture: Entity<Toggle>,
            pub time_links: Entity<Toggle>,
            ..,
        }
        impl VideoSettingsPage { pub fn new(cx: &mut Context<Self>) -> Self; }
        impl Render for VideoSettingsPage {}
    }
    pub mod youtube {
        pub fn keep_youtube_in(folder: PathBuf);
        #[derive(Clone, Debug, PartialEq)]
        pub enum News {
            PlayedThere,
            PausedThere,
            WentTo(f64),
            Named(String),
            OtherVideo { video: String, title: String },
        }
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub struct Page { .. }
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Trouble { NotHere, Gone, Offline, Slow, NoWebView, Stopped, Other(i64) }
        impl Trouble { pub fn text(self) -> String; }
        pub struct YouTubePlayer { .. }
        impl YouTubePlayer {
            pub fn fail(&mut self, trouble: Trouble);
            pub fn hear(&mut self, message: &str) -> Vec<News>;
            pub fn is_asked_for(&self) -> bool;
            pub fn is_told_to_play(&self) -> bool;
            pub fn news(&mut self, at_once: bool) -> Option<News>;
            pub fn on_youtube(&self) -> String;
            pub fn open(video: &str, start_secs: f64, rate: f64) -> Self;
            pub fn page(&mut self) -> Page;
            pub fn pause(&mut self);
            pub fn play(&mut self);
            pub fn seek(&mut self, secs: f64);
            pub fn set_muted(&mut self, muted: bool);
            pub fn set_rate(&mut self, rate: f64);
            pub fn set_volume(&mut self, volume: f64);
            pub fn snapshot(&self) -> PlayerSnapshot;
            pub fn trouble(&self) -> Option<Trouble>;
            pub fn try_again(&mut self);
            pub fn video(&self) -> &str;
            pub fn was_asked_for(&self) -> bool;
        }
    }
}
pub mod welcome {
    pub struct WelcomeScreen { .. }
    impl WelcomeScreen { pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self; }
    impl Render for WelcomeScreen {}
}
```

---

## xtask

```rust
pub fn run_cli<I: IntoIterator<Item = String>>(args: I) -> anyhow::Result<ExitCode>;
pub fn workspace_root() -> PathBuf;
pub mod ci {
    pub fn run(root: &Path) -> anyhow::Result<bool>;
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub enum Step { Fmt, Clippy, Test, CheckDag, CheckContracts }
    impl Step {
        pub fn cargo_args(self) -> Option<&'static [&'static str]>;
        pub fn label(self) -> String;
        pub fn run(self, root: &Path) -> anyhow::Result<bool>;
    }
    pub const STEPS: [Step; 5];
}
pub mod cli {
    pub fn parse<I: IntoIterator<Item = String>>(args: I) -> anyhow::Result<Task>;
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub enum Task {
        Ci,
        CheckDag,
        CheckContracts,
        Contracts { write: bool },
        Dist,
        Install { uninstall: bool },
        Help,
    }
    pub const USAGE: &str;
}
pub mod cmd {
    pub fn cargo(root: &Path, args: &[&str]) -> anyhow::Result<()>;
    pub fn cargo_program() -> OsString;
    pub fn cargo_status(root: &Path, args: &[&str]) -> anyhow::Result<bool>;
    pub fn cargo_stdout(root: &Path, args: &[&str]) -> anyhow::Result<String>;
    pub fn run(root: &Path, program: &str, args: &[&str]) -> anyhow::Result<()>;
    pub fn run_env(root: &Path, program: &str, args: &[&str], envs: &[(&str, &OsStr)]) -> anyhow::Result<()>;
}
pub mod contracts {
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct ApiDiff { pub krate: String, pub added: Vec<String>, pub removed: Vec<String> }
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct ApiListing { pub krate: String, pub items: Vec<String> }
    pub fn check(root: &Path) -> anyhow::Result<bool>;
    pub const CONTRACTS_FILE: &str;
    pub fn diff(documented: &[ApiListing], actual: &[ApiListing]) -> Vec<ApiDiff>;
    pub fn extract(crate_dir: &Path) -> anyhow::Result<ApiListing>;
    pub fn extract_lib(krate: &str, lib_rs: &Path) -> anyhow::Result<ApiListing>;
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Finding { pub path: PathBuf, pub line: usize, pub message: String }
    impl fmt::Display for Finding {}
    pub fn generate(root: &Path, write: bool) -> anyhow::Result<()>;
    pub const LIFECYCLE_GATE_FILE: &str;
    pub fn lifecycle_guard(root: &Path) -> anyhow::Result<Vec<Finding>>;
    pub fn parse_contracts(markdown: &str) -> Vec<ApiListing>;
    pub fn render(markdown: &str, actual: &[ApiListing]) -> String;
    pub fn workspace_listings(root: &Path) -> anyhow::Result<Vec<ApiListing>>;
}
pub mod dag {
    pub const ALLOWED_INTERNAL: &[(&str, &[&str])];
    pub const API_FORBIDDEN: &[&str];
    pub fn check(meta: &Metadata) -> Vec<Violation>;
    pub const DEV_ONLY: &[&str];
    pub const GUI_CRATES: &[&str];
    pub fn is_gui_crate(name: &str) -> bool;
    pub const NO_ROW: &str;
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub enum Rule {
        NotInDag,
        GuiOutsideUi,
        UiOnBackend,
        RuntimeInApi,
        DevOnlyAsNormal,
        TestFeatureOutsideDev,
    }
    impl Rule { pub fn explain(self) -> &'static str; }
    pub fn run(root: &Path) -> anyhow::Result<bool>;
    pub const RUNTIME_CRATES: &[&str];
    pub const TEST_FEATURES: &[&str];
    pub const UI_ALLOWED_INTERNAL: &[&str];
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Violation { pub package: String, pub dependency: String, pub rule: Rule }
    impl fmt::Display for Violation {}
}
pub mod dist {
    pub const APP_PACKAGE: &str;
    pub const DIST_DIR: &str;
    pub const EXE_NAME: &str;
    pub fn run(root: &Path) -> anyhow::Result<Option<PathBuf>>;
    pub fn staged_exe(root: &Path) -> PathBuf;
}
pub mod install {
    pub fn install(root: &Path) -> anyhow::Result<()>;
    pub fn install_dir() -> anyhow::Result<PathBuf>;
    pub const SHORTCUT_NAME: &str;
    pub fn shortcut_path() -> anyhow::Result<PathBuf>;
    pub fn uninstall() -> anyhow::Result<()>;
}
pub mod linker {
    pub fn first_link_on_path(path_var: &OsStr) -> Option<PathBuf>;
    pub fn is_msvc_link(link: &Path) -> bool;
    pub fn warning() -> Option<String>;
}
pub mod metadata {
    #[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
    pub struct Dependency {
        pub name: String,
        pub kind: Option<DepKind>,
        pub optional: bool,
        pub features: Vec<String>,
        #[serde(default)] pub path: Option<PathBuf>,
        #[serde(default)] pub rename: Option<String>,
    }
    impl Dependency {
        pub fn is_internal(&self) -> bool;
        pub fn is_normal(&self) -> bool;
        pub fn manifest_name(&self) -> &str;
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum DepKind { Dev, Build }
    pub fn load(root: &Path) -> anyhow::Result<Metadata>;
    #[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
    pub struct Metadata {
        pub packages: Vec<Package>,
        pub workspace_members: Vec<String>,
        pub workspace_root: PathBuf,
        #[serde(default)] pub target_directory: Option<PathBuf>,
    }
    impl Metadata {
        pub fn package(&self, name: &str) -> Option<&Package>;
        pub fn top_dir(&self, pkg: &Package) -> Option<String>;
    }
    #[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
    pub struct Package {
        pub name: String,
        pub id: String,
        pub manifest_path: PathBuf,
        pub dependencies: Vec<Dependency>,
        #[serde(default)] pub features: BTreeMap<String, Vec<String>>,
        #[serde(default)] pub targets: Vec<Target>,
    }
    impl Package {
        pub fn bin_targets(&self) -> impl Iterator<Item = &Target>;
        pub fn dir(&self) -> &Path;
        pub fn lib_target(&self) -> Option<&Target>;
    }
    pub fn parse(json: &str) -> anyhow::Result<Metadata>;
    #[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
    pub struct Target { pub name: String, pub kind: Vec<String>, pub src_path: PathBuf }
}
```
