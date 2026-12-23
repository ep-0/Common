//! `CoreApi`: everything the UI can ask of the backend.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use cb_types::{
    Attention, Backups, Bibliography, BroughtIn, CalibrationResult, Capture, CiteStyle, CiteTargetView, CollectionId, CollectionKind,
    CollectionView, CoreEvent, CourseId, CourseSummary, CourseView, CritiqueComment, CritiqueIssue, DeleteMode, Depth, DialogueControl,
    DialogueId, DialogueMode, DialogueQuery, DialogueSummary, DialogueView, DocId, DraftCapture, EntryDetail,
    EntryId, EntryPatch, EntryQuery, EntrySummary, ExportFormat, Facets, FolderContents, Folio, HarvestResult,
    HeadlinePref, InsertFormat, InsertPayload, InsertTarget, InsightCandidate, JobId,
    LessonDone, LessonPlace, LessonRef, LessonSay, LessonsCheck, LessonsFrom, LibraryNodeView, ModelRole, ModelStatus, OpenedDoc, Page, PullProgressView,
    QuestionId, RankedResource, RecentDoc, RecoveryChoice, RecoveryItem, RefineStyle, Resource, ResourceId,
    SaveReason, SavedDoc, SearchHit, SecretsPatch, SecretsStatus, SessionState, Settings, SettingsEdit, Shelf,
    ShutdownReport, SnapshotMeta, SpellConfig, StageSet, StartDialogue, Suggestion,
    SuggestionState, SystemStatus, TrashItem, TrashRef, TrashedDialogue, TurnId, TurnOptions, WorkRef,
};

use crate::{Pending, RecoveryRegistry, StreamHandle};

/// The runtime-neutral contract between the UI and the backend (DESIGN §4.16).
///
/// Implemented by cb-core (on its dedicated tokio runtime) and by FakeCore (`cb_api::fake`). Every request returns a
/// [`Pending`] or a [`StreamHandle`] at once; no method blocks the calling (UI) thread. The UI crates have no
/// file-system access: every path operation goes through this trait and keeps the document's `DocId`.
pub trait CoreApi: Send + Sync + 'static {
    /// The event stream. One consumer: the UI event pump.
    fn subscribe(&self) -> StreamHandle<CoreEvent>;
    /// The registry the editor reports dirty text to (the same one the panic hook flushes).
    fn recovery(&self) -> Arc<dyn RecoveryRegistry>;

    // ---- capture and entries ----

    /// Journal (fsync), then DB insert, then enrichment. Idempotent by `c.id`: a retry with the same id yields one entry.
    fn capture(&self, c: Capture) -> Pending<EntrySummary>;
    /// Saves the CaptureBar draft; `None` clears it. Drafts never expire.
    fn save_draft(&self, d: Option<DraftCapture>) -> Pending<()>;
    fn load_draft(&self) -> Pending<Option<DraftCapture>>;
    fn query_entries(&self, q: EntryQuery) -> Pending<Page<EntrySummary>>;
    fn facets(&self, q: EntryQuery) -> Pending<Facets>;
    fn entry_detail(&self, id: EntryId) -> Pending<Option<EntryDetail>>;
    /// `Entries::touch_seen`, debounced 5 s per entry; fire and forget.
    fn mark_seen(&self, id: EntryId);
    /// A new original version authored by the user; resolves with the new version number.
    fn edit_original(&self, id: EntryId, text: String) -> Pending<u32>;
    fn set_headline(&self, id: EntryId, pref: HeadlinePref) -> Pending<()>;
    /// On-demand refinement styles; also "Try again".
    fn refine(&self, id: EntryId, style: RefineStyle) -> Pending<()>;
    fn patch_entry(&self, id: EntryId, p: EntryPatch) -> Pending<EntrySummary>;
    fn set_resource_state(
        &self,
        entry: EntryId,
        res: ResourceId,
        s: SuggestionState,
    ) -> Pending<()>;
    fn delete_entry(&self, id: EntryId, mode: DeleteMode) -> Pending<()>;
    /// Link (`merge` false) or Merge (`merge` true) a near-duplicate pair.
    fn resolve_duplicate(&self, id: EntryId, other: EntryId, merge: bool) -> Pending<()>;
    fn enrich(&self, id: EntryId, stages: StageSet, force: bool) -> Pending<()>;
    fn cancel_enrich(&self, id: EntryId) -> Pending<()>;
    fn suggest_for_passage(&self, doc: Option<DocId>, passage: String) -> Pending<Vec<Suggestion>>;
    /// What the person wrote about the same in other essays than `doc`: paragraphs of theirs, at most three, the best first
    /// and each from another essay. Nothing when there is only a word or two in common.
    fn written_before(&self, doc: Option<DocId>, passage: String) -> Pending<Vec<cb_types::EarlierPassage>>;
    /// The notes that are known to bear on a question: those the person put there first, then the best. None from the
    /// trash or the archive.
    fn gathered(&self, question: EntryId) -> Pending<Vec<EntrySummary>>;
    /// Looks for more of them and gives the same list. Takes a while; dropping it ends the search. Without a model to ask
    /// it is what is known already, and no error.
    fn gather_for(&self, question: EntryId) -> Pending<Vec<EntrySummary>>;
    /// The note has nothing to do with the question, for good; `out` false takes that back. Emits `GatheredChanged`, like
    /// the next one.
    fn leave_out(&self, question: EntryId, entry: EntryId, out: bool) -> Pending<()>;
    /// Puts a note to the question by hand. It stays, whatever the question says later.
    fn put_to(&self, question: EntryId, entry: EntryId) -> Pending<()>;
    /// User-initiated source search; uses the OpenAlex reserve. Dropping the handle cancels it. A search that finds
    /// nothing sends an empty list; one that could not reach any source (or offline) ends without sending one.
    fn find_sources_for_text(&self, text: String) -> StreamHandle<Vec<RankedResource>>;
    /// Quotes: original verbatim. The key in the payload is the stored cite key (entry, or the source's, assigned on
    /// its first citation). Resource targets accept CitationKey, Footnote and Link only.
    fn format_insert(
        &self,
        target: InsertTarget,
        format: InsertFormat,
        style: CiteStyle,
    ) -> Pending<InsertPayload>;
    /// A quotation or a reading with its source in a footnote: `text` has the mark and `footnote_definition` the note,
    /// in full the first time a work is cited and short after that. `before` are the labels of the footnotes before the
    /// caret. `InsertFormat::Footnote` gives the footnote alone. A quotation whose source is not known, and any other
    /// format, is what `format_insert` gives.
    fn insert_cited(&self, target: InsertTarget, format: InsertFormat, before: Vec<String>) -> Pending<InsertPayload>;
    /// The footnote for a reading that was found for a passage, in Markdown: its mark and its note.
    fn cite_reading(&self, reading: Resource, before: Vec<String>) -> Pending<String>;
    /// The works the essay `text` cites.
    fn bibliography(&self, doc: DocId, text: String) -> Pending<Bibliography>;
    /// `[[` completion (accept = `format_insert(Link)`).
    fn complete_titles(&self, prefix: String, limit: u32) -> Pending<Vec<(EntryId, String)>>;
    /// `[@key]` -> the entry (also via a merge alias) or the cited source; `None` for an unknown key. CitationHover
    /// uses it.
    fn resolve_cite_key(&self, key: String) -> Pending<Option<CiteTargetView>>;
    fn search_everything(&self, q: String, limit: u32) -> Pending<Vec<SearchHit>>;

    // ---- collections and folios (the C verb: pick a collection or "New folio...", then add) ----

    fn collections(&self) -> Pending<Vec<CollectionView>>;
    fn create_collection(&self, name: String, kind: CollectionKind) -> Pending<CollectionView>;
    fn rename_collection(&self, c: CollectionId, name: String) -> Pending<()>;
    fn remove_collection(&self, c: CollectionId) -> Pending<()>;
    fn add_to_collection(&self, c: CollectionId, e: EntryId) -> Pending<()>;
    fn remove_from_collection(&self, c: CollectionId, e: EntryId) -> Pending<()>;
    fn reorder_collection(
        &self,
        c: CollectionId,
        e: EntryId,
        after: Option<EntryId>,
    ) -> Pending<()>;
    /// The notes set aside for an essay. `create_collection` of kind `Folio` gives the collection they are in, the one
    /// there is or a new one. A note in the trash is left out, and is in its old place when it comes back.
    fn folio(&self, doc: DocId) -> Pending<Folio>;

    // ---- documents and the library (UI crates have no file-system access; every path operation keeps the DocId) ----

    fn library_tree(&self) -> Pending<Vec<LibraryNodeView>>;
    /// The essays and their folders for the sidebar. Reads the essays folder: an essay that was moved or renamed outside
    /// the app keeps its id where its text shows that it is the same one, and one that was put there becomes a new essay.
    /// Nothing is taken off the list because its file is missing.
    fn shelf(&self) -> Pending<Shelf>;
    /// The essay of this draft (`save_new_doc`) is to be made in `dir`. If that folder is gone by then, it is made at the
    /// top level.
    fn draft_in(&self, draft: DocId, dir: PathBuf) -> Pending<()>;
    /// What a folder holds, also one in the trash.
    fn folder_contents(&self, dir: PathBuf) -> Pending<FolderContents>;
    /// Also sets `documents.last_opened_at`.
    fn open_doc(&self, path: PathBuf) -> Pending<OpenedDoc>;
    /// The same for an essay the app knows, wherever its file is now.
    fn open_essay(&self, doc: DocId) -> Pending<OpenedDoc>;
    fn new_doc(&self, dir: Option<PathBuf>, title: String) -> Pending<OpenedDoc>;
    /// Fails with `CoreError::name_taken` if there is one of that name. Emits `ListsChanged`.
    fn create_folder(&self, parent: PathBuf, name: String) -> Pending<PathBuf>;
    /// File or folder; emits `FolderMoved` for a folder, then `DocMoved` per affected document. `to_name` is what the
    /// person calls it: a document keeps it as its title, whatever Windows allows in the file's name, and gets a number
    /// if that name is taken. A folder's name that is taken is refused (`CoreError::name_taken`).
    fn rename_path(&self, from: PathBuf, to_name: String) -> Pending<PathBuf>;
    /// The same for moving. Folders are never merged, and a folder can't go into itself.
    fn move_path(&self, from: PathBuf, to_dir: PathBuf) -> Pending<PathBuf>;
    /// Into `.trash`; emits `DocMoved { trashed: true }`.
    fn trash_path(&self, path: PathBuf) -> Pending<PathBuf>;
    fn recent_docs(&self, limit: u32) -> Pending<Vec<RecentDoc>>;
    fn forget_recent(&self, doc: DocId) -> Pending<()>;
    /// Clears the recovery journal on success; text that could not be written goes there. A file that another program
    /// changed is never replaced: that fails with `CoreError::changed_elsewhere`.
    fn save_doc(&self, doc: DocId, text: String, reason: SaveReason) -> Pending<SavedDoc>;
    /// Saves an essay that has no file yet. The first call makes the file; `draft` is an id the caller made up, and every
    /// later call with it writes to that same file, so it can be called again before the first call has answered. The
    /// essay's own id is in what comes back.
    fn save_new_doc(&self, draft: DocId, text: String, reason: SaveReason) -> Pending<SavedDoc>;
    /// Names an essay after its first line. Nothing happens once a person has named it. Emits `DocMoved`.
    fn name_after_text(&self, doc: DocId, title: String) -> Pending<()>;
    /// An essay is being closed. `unsaved` is the text that is not in its file yet, `title` what its first line makes of
    /// it. One that is blank and that nobody named goes to the trash folder. `doc` may be the draft of `save_new_doc`,
    /// whose file this makes if there is something to write.
    fn close_doc(&self, doc: DocId, unsaved: Option<String>, title: Option<String>) -> Pending<()>;
    /// Writes `text` to `dest` (any folder) and moves this DocId to `dest` (citations, folio and recovery follow the
    /// working copy); the old file keeps its last saved content and gets a new DocId if opened later. Emits DocMoved.
    fn save_doc_as(&self, doc: DocId, text: String, dest: PathBuf) -> Pending<SavedDoc>;
    /// What the essay's file holds now, and whether another program changed it since it was loaded or saved.
    fn text_in_file(&self, doc: DocId) -> Pending<cb_types::FileText>;
    /// The editor has `text`, which another program wrote in the file, instead of `before`. That is kept as a version,
    /// and saving goes on from here.
    fn took_text(&self, doc: DocId, text: String, before: String) -> Pending<()>;
    /// The payload `format_insert` returned, after the editor inserted it: houses the entry at once (the save-time
    /// reconcile of §4.4 then keeps the text as the truth). Also sets the entry's `reviewed_at`.
    fn record_insertion(&self, doc: DocId, payload: InsertPayload) -> Pending<()>;
    /// Resolves with the file written: `dest`, with the format's extension when it had another one. Nothing is replaced
    /// except `dest` itself, about which the save dialog has asked.
    fn export_doc(&self, doc: DocId, text: String, fmt: ExportFormat, dest: PathBuf)
    -> Pending<PathBuf>;
    /// Resolves with an HTML file to open in the browser's print dialog.
    fn print_doc(&self, doc: DocId, text: String) -> Pending<PathBuf>;
    /// The versions of an essay, the last one first. The app keeps them by itself (`cb_types::kept` says when).
    fn snapshots(&self, doc: DocId) -> Pending<Vec<SnapshotMeta>>;
    fn snapshot_now(&self, doc: DocId, text: String) -> Pending<SnapshotMeta>;
    /// Diff view and restore (restore = one undoable replace).
    fn snapshot_text(&self, doc: DocId, id: i64) -> Pending<String>;
    fn recovery_items(&self) -> Pending<Vec<RecoveryItem>>;
    /// Restore -> `Some(journal text)` (kept until the next successful save); Discard -> deletes `recovery\<doc>.md`,
    /// `None`. The text stays among the essay's versions.
    fn resolve_recovery(&self, doc: DocId, choice: RecoveryChoice) -> Pending<Option<String>>;
    /// Keeps a passage with the essay, outside its text. It goes where the essay goes.
    fn put_aside(&self, doc: DocId, text: String) -> Pending<cb_types::Cutting>;
    /// The passages put aside with the essay, the last one first.
    fn cuttings(&self, doc: DocId) -> Pending<Vec<cb_types::Cutting>>;
    /// Takes it off the list; `restore_cutting` puts it back.
    fn delete_cutting(&self, id: cb_types::CuttingId) -> Pending<()>;
    fn restore_cutting(&self, id: cb_types::CuttingId) -> Pending<()>;
    /// The remarks, objections and steps of the argument that stand beside the essay, in the person's order.
    fn beside(&self, doc: DocId) -> Pending<Vec<cb_types::Beside>>;
    /// Keeps one as it is now, whether it was there before or not. Emits `BesideChanged`, like the next two.
    fn keep_beside(&self, it: cb_types::Beside) -> Pending<()>;
    /// Takes it away; `restore_beside` puts it back.
    fn delete_beside(&self, id: cb_types::BesideId) -> Pending<()>;
    fn restore_beside(&self, id: cb_types::BesideId) -> Pending<()>;
    /// The line the writer left with the essay for the next time it is opened ("Next: answer Lewis's objection"), if
    /// there is one. It is never in the file and never in what is exported.
    fn where_stopped(&self, doc: DocId) -> Pending<Option<String>>;
    /// Leaves this line with the essay in place of any other. An empty one, or `None`, takes it away.
    fn set_where_stopped(&self, doc: DocId, note: Option<String>) -> Pending<()>;
    /// Which dictionary the editor's Speller loads (`None` = the embedded en_US) and the user dictionary path. The
    /// Speller reads and learns words itself inside cb-spell, on gpui's background executor.
    fn spell_config(&self) -> Pending<SpellConfig>;
    /// Words the spell check leaves alone in this essay ("Ignore here").
    fn ignored_words(&self, doc: DocId) -> Pending<Vec<String>>;
    fn ignore_word(&self, doc: DocId, word: String) -> Pending<()>;
    /// What was open when the app was last used, without what is gone or in the trash.
    fn session(&self) -> Pending<SessionState>;
    /// Remembers what is open. Of two calls, the later one counts.
    fn save_session(&self, session: SessionState) -> Pending<()>;

    // ---- dialogue (every call carries the DialogueId; send/regenerate/edit/continue fail with a Busy CoreError
    // ---- while streaming) ----

    fn start_dialogue(&self, s: StartDialogue) -> Pending<DialogueView>;
    /// Starts a dialogue that begins with `point`, something the AI has said elsewhere about the seed (a critical
    /// reader's question). The model is not asked until the author answers; there is no `first_message`.
    fn discuss_point(&self, s: StartDialogue, point: String) -> Pending<DialogueView>;
    fn dialogue(&self, id: DialogueId) -> Pending<DialogueView>;
    fn list_dialogues(&self, q: DialogueQuery) -> Pending<Page<DialogueSummary>>;
    fn send_turn(&self, id: DialogueId, text: String, o: TurnOptions) -> Pending<TurnId>;
    fn regenerate(&self, id: DialogueId, o: TurnOptions) -> Pending<TurnId>;
    /// Sends `text` in place of one of the author's messages; that one and everything after it are kept as superseded.
    /// A call that fails changes nothing.
    fn edit_and_resend(
        &self,
        id: DialogueId,
        turn: TurnId,
        text: String,
        o: TurnOptions,
    ) -> Pending<TurnId>;
    fn continue_reply(&self, id: DialogueId) -> Pending<TurnId>;
    fn stop_turn(&self, id: DialogueId) -> Pending<()>;
    /// Ends the thinking for the reply being written, or gives the draft there is. Nothing to hurry is no error.
    fn hurry_turn(&self, id: DialogueId) -> Pending<()>;
    /// How long an answer takes on this PC at each depth, in milliseconds: a guess until a few have been timed.
    fn expected_times(&self) -> Pending<Vec<(Depth, u32)>>;
    fn dialogue_control(&self, id: DialogueId, c: DialogueControl) -> Pending<()>;
    /// Goes over to `mode` and lets the AI speak first in it, about the point where the dialogue stands. With nothing to
    /// go on (no seed, nothing said) its ready-made line stands there at once; plain discussion says nothing. A Busy
    /// CoreError while a reply is being written (`DialogueControl::SwitchMode` then changes the mode for the next one).
    fn open_in_mode(&self, id: DialogueId, mode: DialogueMode, o: TurnOptions) -> Pending<DialogueView>;
    /// Puts a dialogue in the trash: it leaves every list and search, a reply being written stops, and nothing of it is
    /// lost. Essays and notes made from it stay.
    fn delete_dialogue(&self, id: DialogueId) -> Pending<()>;
    /// Brings a dialogue back from the trash, as it was.
    fn restore_dialogue(&self, id: DialogueId) -> Pending<()>;
    /// The dialogues in the trash, the last deleted first.
    fn deleted_dialogues(&self) -> Pending<Vec<TrashedDialogue>>;
    /// What the dialogue worked out, the open questions last. Dropping the `Pending` stops the AI.
    /// `job` is made up by the caller and comes back in `CoreEvent::Working`.
    fn harvest(&self, id: DialogueId, job: JobId) -> Pending<HarvestResult>;
    /// Keeps these as notes linked to the dialogue, all of them or none.
    fn save_insights(&self, id: DialogueId, picks: Vec<InsightCandidate>) -> Pending<Vec<EntryId>>;
    /// Questions and objections about the reasoning of a passage, the weightiest first; often none. `base_offset` is
    /// added to their byte ranges. Dropping the `Pending` stops the AI.
    fn critique_passage(
        &self,
        passage: String,
        base_offset: usize,
        focus: Option<CritiqueIssue>,
        job: JobId,
    ) -> Pending<Vec<CritiqueComment>>;

    // ---- books: PDF files read beside an essay ----

    /// The book in this file, which is new if it was never opened. Only where it is is kept: the file is read by the
    /// screen, and never changed or copied.
    fn open_book(&self, path: PathBuf) -> Pending<cb_types::BookFile>;
    /// The one opened last first.
    fn books(&self) -> Pending<Vec<cb_types::BookFile>>;
    fn book(&self, id: cb_types::BookId) -> Pending<cb_types::BookFile>;
    /// Its file was moved to `path`. If that is another book already, that one comes back.
    fn find_book(&self, id: cb_types::BookId, path: PathBuf) -> Pending<cb_types::BookFile>;
    fn name_book(&self, id: cb_types::BookId, title: Option<String>, author: Option<String>) -> Pending<()>;
    /// Keeps where it is left: the page (from 0), how much of it was scrolled away (0 to 1), and the zoom (0 = as wide as
    /// the window).
    fn leave_book(&self, id: cb_types::BookId, page: u32, place: f32, zoom: f32) -> Pending<()>;
    /// The passages marked in it, as they come in the book.
    fn book_marks(&self, id: cb_types::BookId) -> Pending<Vec<cb_types::BookMark>>;
    fn keep_book_mark(&self, mark: cb_types::BookMark) -> Pending<()>;
    /// Takes it away; `restore_book_mark` puts it back.
    fn delete_book_mark(&self, id: cb_types::BookMarkId) -> Pending<()>;
    fn restore_book_mark(&self, id: cb_types::BookMarkId) -> Pending<()>;
    /// The footnote that cites the book at `place` ("p. 214", or a reference such as "514a"), in Markdown: the mark,
    /// an empty line, the note. The book becomes a work like a reading, so the bibliography lists it.
    fn cite_book(&self, id: cb_types::BookId, place: String, before: Vec<String>) -> Pending<String>;
    /// The book a footnote's key stands for, if it is one.
    fn cited_book(&self, key: String) -> Pending<Option<cb_types::BookId>>;

    // ---- lessons: a book read chapter by chapter ----

    fn courses(&self) -> Pending<Vec<CourseSummary>>;
    /// Also for lessons in the trash (`CourseView::deleted`).
    fn course(&self, id: CourseId) -> Pending<CourseView>;
    /// Reads and checks a lesson file. Nothing is stored.
    fn check_lessons(&self, from: LessonsFrom) -> Pending<LessonsCheck>;
    /// Adds the lessons in `text`, or puts them in place of older ones for the same book: of `update`, or of the ones in
    /// the trash, which come back with everything made from them. The older ones are kept, and `lessons_before` brings
    /// them back. Emits `LessonsChanged`, as everything below that changes something.
    fn add_lessons(&self, text: String, update: Option<CourseId>) -> Pending<CourseId>;
    /// Swaps the lessons with the ones before the last update; doing it twice changes nothing.
    fn lessons_before(&self, id: CourseId) -> Pending<()>;
    /// Writes the lesson file to `dest`, about which the save dialog has asked.
    fn save_lessons_copy(&self, id: CourseId, dest: PathBuf) -> Pending<()>;
    /// Into the trash. Notes, dialogues and essays made from them stay.
    fn remove_lessons(&self, id: CourseId) -> Pending<()>;
    /// Where the person is, for the next time.
    fn leave_off(&self, at: LessonRef) -> Pending<()>;
    /// The last dialogue about an idea, or a new one if there is none or with `again`. It begins with the lesson's first
    /// question; the AI is not asked before the person has answered.
    fn discuss_idea(&self, at: LessonRef, again: bool) -> Pending<DialogueView>;
    /// The lesson's own hint or next question, put there without the AI. A Busy CoreError while a reply is written.
    fn lesson_say(&self, id: DialogueId, say: LessonSay) -> Pending<DialogueView>;
    /// A blank essay that belongs to the chapter, with the notes of the chapter set aside for it.
    fn begin_lesson_essay(&self, at: LessonRef, title: String) -> Pending<DocId>;
    /// The notes on a chapter: the ones that were begun, or else new ones with its title, where it is from and a heading
    /// for each of its topics. Closed without a word added they go, like a blank essay.
    fn begin_lesson_notes(&self, at: LessonRef) -> Pending<DocId>;
    /// Marks a step of a chapter as done, or no longer.
    fn mark_lesson_step(&self, id: CourseId, what: LessonDone, done: bool) -> Pending<()>;
    /// The chapter or idea that a note, a dialogue or an essay was made from.
    fn lesson_of(&self, what: WorkRef) -> Pending<Option<LessonPlace>>;

    // ---- trash ----

    /// Everything deleted that can still be brought back, the last deleted first: notes, essays, folders, dialogues.
    fn trash(&self) -> Pending<Vec<TrashItem>>;
    /// Takes it out of the trash, back to where it was. An essay whose place is taken gets a number; nothing is
    /// overwritten.
    fn restore_from_trash(&self, what: TrashRef) -> Pending<()>;
    /// Deletes these for good; it cannot be undone. What is not in the trash is left alone. Resolves with how many are
    /// gone.
    fn delete_for_good(&self, what: Vec<TrashRef>) -> Pending<u32>;

    // ---- what to come back to ----

    /// The readings kept for later and those read, the last added first.
    fn reading_list(&self) -> Pending<Vec<cb_types::ReadingItem>>;
    /// Puts a reading on the list, or changes what the list says about it: read, or to be read after all. Resolves with
    /// the id it has on the list; a reading that was stored already keeps the one it has. Emits `ReadingListChanged`.
    fn put_on_reading_list(&self, item: cb_types::ReadingItem) -> Pending<ResourceId>;
    /// Takes it off the list. Emits `ReadingListChanged`.
    fn remove_from_reading_list(&self, id: ResourceId) -> Pending<()>;
    /// A note from some time ago, the same one all day. `None` when there is none, or it was hidden for today.
    /// `another`: a different one, also when today's was hidden.
    fn earlier_note(&self, another: bool) -> Pending<Option<cb_types::EarlierNote>>;
    /// No earlier note any more today.
    fn hide_earlier_note(&self) -> Pending<()>;

    // ---- questions, notices and retries ----

    /// Answers a `CoreEvent::Question`; resumes the waiting job.
    fn answer_question(&self, id: QuestionId, choice: String, remember: bool) -> Pending<()>;
    /// `NoticeAction::Retry`; `Err` if the job was forgotten.
    fn retry(&self, job: JobId) -> Pending<()>;

    // ---- models and system ----

    fn system_status(&self) -> Pending<SystemStatus>;
    fn model_inventory(&self) -> Pending<Vec<ModelStatus>>;
    /// Checks Offline mode and free disk first; dropping the handle cancels the pull.
    fn pull_model(&self, name: String) -> StreamHandle<PullProgressView>;
    /// Measures how fast the main model answers on this PC.
    fn calibrate(&self) -> Pending<CalibrationResult>;
    /// Preload on intent; fire and forget.
    fn prewarm(&self, role: ModelRole);
    fn set_attention(&self, a: Attention);
    fn settings(&self) -> Pending<Settings>;
    /// Applied by core's settings actor to the LATEST settings (never a stale whole-struct overwrite), saved, then
    /// `CoreEvent::SettingsChanged`. Resolves with the new settings; fails (nothing changed) if the result does not
    /// validate.
    fn update_settings(&self, edit: SettingsEdit) -> Pending<Arc<Settings>>;
    /// Where essays are kept now and after the next start.
    fn essays_folder(&self) -> Pending<cb_types::EssaysFolder>;
    /// Keeps essays in `folder` from the next start on, and then moves the ones there are if `move_them`; nothing is
    /// ever replaced. The present folder takes that back. Fails if essays can't be kept there.
    fn keep_essays_in(&self, folder: PathBuf, move_them: bool) -> Pending<cb_types::EssaysFolder>;
    /// Which keys are set; never the values.
    fn secrets_status(&self) -> Pending<SecretsStatus>;
    /// DPAPI save, then `ScholarHub::set_config`.
    fn update_secrets(&self, p: SecretsPatch) -> Pending<SecretsStatus>;
    /// = `NoticeAction::StartOllama` and the banner's [Start]: `HostHandle::retry_now` (never launches the tray app).
    fn retry_ollama(&self) -> Pending<()>;

    // ---- backups ----

    /// The backups there are, and what the last one and the last restore came to.
    fn backups(&self) -> Pending<Backups>;
    /// Makes one now. The app makes one a day by itself.
    fn back_up_now(&self) -> Pending<()>;
    /// Restores that backup (its id) when the app starts next, after backing up what is there then; `None` takes it back.
    fn restore_at_next_start(&self, backup: Option<String>) -> Pending<()>;
    /// Adds the notes and dialogues of an older copy of the data, found in `folder` or below it. The copy is only read,
    /// and what is here already stays as it is.
    fn bring_in_notes(&self, folder: PathBuf) -> Pending<BroughtIn>;

    // ---- lifecycle ----

    /// Graceful, awaited while the window is still open (§6.4 Tier 0).
    fn shutdown(&self, budget: Duration) -> Pending<ShutdownReport>;
    /// Synchronous, idempotent, lock-free, < 50 ms: `HostHandle::begin_shutdown()`, fire the KillSwitch, THEN flush
    /// recovery slots (`fsx::Retry::None`). Killing first means a slow or failing flush can never keep the owned
    /// server alive.
    fn emergency_stop(&self);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn core_api_is_dyn_compatible() {
        fn takes(_: Option<Arc<dyn CoreApi>>) {}
        takes(None);
    }
}
