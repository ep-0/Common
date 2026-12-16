//! `CoreApi`: everything the UI can ask of the backend.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use cb_types::{
    Attention, CalibrationResult, Capture, CiteStyle, CiteTargetView, CollectionId, CollectionKind,
    CollectionView, CoreEvent, CritiqueComment, CritiqueIssue, DeleteMode, DialogueControl,
    DialogueId, DialogueQuery, DialogueSummary, DialogueView, DocId, DraftCapture, EntryDetail,
    EntryId, EntryPatch, EntryQuery, EntrySummary, ExportFormat, Facets, HarvestResult,
    HeadlinePref, InsertFormat, InsertPayload, InsertTarget, InsightCandidate, JobId,
    LibraryNodeView, MachineFacts, ModelRole, ModelStatus, OpenedDoc, Page, PullProgressView,
    QuestionId, RankedResource, RecentDoc, RecoveryChoice, RecoveryItem, RefineStyle, ResourceId,
    SaveReason, SavedDoc, SearchHit, SecretsPatch, SecretsStatus, Settings, SettingsEdit,
    ShutdownReport, SnapshotMeta, SpellConfig, StageSet, StartDialogue, Suggestion,
    SuggestionState, SystemStatus, TurnId, TurnOptions,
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
    /// User-initiated source search; uses the OpenAlex reserve. Dropping the handle cancels it.
    fn find_sources_for_text(&self, text: String) -> StreamHandle<Vec<RankedResource>>;
    /// Quotes: original verbatim. The key in the payload is the stored cite key (entry, or the source's, assigned on
    /// its first citation). Resource targets accept CitationKey, Footnote and Link only.
    fn format_insert(
        &self,
        target: InsertTarget,
        format: InsertFormat,
        style: CiteStyle,
    ) -> Pending<InsertPayload>;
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

    // ---- documents and the library (UI crates have no file-system access; every path operation keeps the DocId) ----

    fn library_tree(&self) -> Pending<Vec<LibraryNodeView>>;
    /// Also sets `documents.last_opened_at`.
    fn open_doc(&self, path: PathBuf) -> Pending<OpenedDoc>;
    fn new_doc(&self, dir: Option<PathBuf>, title: String) -> Pending<OpenedDoc>;
    fn create_folder(&self, parent: PathBuf, name: String) -> Pending<PathBuf>;
    /// File or folder; emits `DocMoved` per affected document.
    fn rename_path(&self, from: PathBuf, to_name: String) -> Pending<PathBuf>;
    /// File or folder; emits `DocMoved`.
    fn move_path(&self, from: PathBuf, to_dir: PathBuf) -> Pending<PathBuf>;
    /// Into `.trash`; emits `DocMoved { trashed: true }`.
    fn trash_path(&self, path: PathBuf) -> Pending<PathBuf>;
    fn recent_docs(&self, limit: u32) -> Pending<Vec<RecentDoc>>;
    fn forget_recent(&self, doc: DocId) -> Pending<()>;
    /// Clears the recovery journal on success.
    fn save_doc(&self, doc: DocId, text: String, reason: SaveReason) -> Pending<SavedDoc>;
    /// Writes `text` to `dest` (any folder) and moves this DocId to `dest` (citations, folio and recovery follow the
    /// working copy); the old file keeps its last saved content and gets a new DocId if opened later. Emits DocMoved.
    fn save_doc_as(&self, doc: DocId, text: String, dest: PathBuf) -> Pending<SavedDoc>;
    /// `Some(disk text)` when the file changed on disk since it was loaded or saved.
    fn check_external_change(&self, doc: DocId) -> Pending<Option<String>>;
    /// The payload `format_insert` returned, after the editor inserted it: houses the entry at once (the save-time
    /// reconcile of §4.4 then keeps the text as the truth). Also sets the entry's `reviewed_at`.
    fn record_insertion(&self, doc: DocId, payload: InsertPayload) -> Pending<()>;
    fn export_doc(&self, doc: DocId, text: String, fmt: ExportFormat, dest: PathBuf)
    -> Pending<()>;
    /// Resolves with an HTML file to open in the browser's print dialog.
    fn print_doc(&self, doc: DocId, text: String) -> Pending<PathBuf>;
    fn snapshots(&self, doc: DocId) -> Pending<Vec<SnapshotMeta>>;
    fn snapshot_now(&self, doc: DocId, text: String) -> Pending<SnapshotMeta>;
    /// Diff view and restore (restore = one undoable replace).
    fn snapshot_text(&self, doc: DocId, id: i64) -> Pending<String>;
    fn recovery_items(&self) -> Pending<Vec<RecoveryItem>>;
    /// Restore -> `Some(journal text)` (kept until the next successful save); Discard -> deletes `recovery\<doc>.md`,
    /// `None`.
    fn resolve_recovery(&self, doc: DocId, choice: RecoveryChoice) -> Pending<Option<String>>;
    /// Which dictionary the editor's Speller loads (`None` = the embedded en_US) and the user dictionary path. The
    /// Speller reads and learns words itself inside cb-spell, on gpui's background executor.
    fn spell_config(&self) -> Pending<SpellConfig>;

    // ---- dialogue (every call carries the DialogueId; send/regenerate/edit/continue fail with a Busy CoreError
    // ---- while streaming) ----

    fn start_dialogue(&self, s: StartDialogue) -> Pending<DialogueView>;
    fn dialogue(&self, id: DialogueId) -> Pending<DialogueView>;
    fn list_dialogues(&self, q: DialogueQuery) -> Pending<Page<DialogueSummary>>;
    fn send_turn(&self, id: DialogueId, text: String, o: TurnOptions) -> Pending<TurnId>;
    fn regenerate(&self, id: DialogueId, o: TurnOptions) -> Pending<TurnId>;
    fn edit_and_resend(
        &self,
        id: DialogueId,
        turn: TurnId,
        text: String,
        o: TurnOptions,
    ) -> Pending<TurnId>;
    fn continue_reply(&self, id: DialogueId) -> Pending<TurnId>;
    fn stop_turn(&self, id: DialogueId) -> Pending<()>;
    fn dialogue_control(&self, id: DialogueId, c: DialogueControl) -> Pending<()>;
    fn harvest(&self, id: DialogueId) -> Pending<HarvestResult>;
    fn save_insights(&self, id: DialogueId, picks: Vec<InsightCandidate>) -> Pending<Vec<EntryId>>;
    fn critique_passage(
        &self,
        passage: String,
        base_offset: usize,
        focus: Option<CritiqueIssue>,
    ) -> Pending<Vec<CritiqueComment>>;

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
    /// Includes the co-residency probe; stores `MachineFacts` in `app_meta`.
    fn calibrate(&self) -> Pending<CalibrationResult>;
    /// The model advisor.
    fn benchmark(&self, model: String) -> Pending<CalibrationResult>;
    /// Calibration and co-residency results (local, never roamed).
    fn machine_facts(&self) -> Pending<MachineFacts>;
    /// Preload on intent; fire and forget.
    fn prewarm(&self, role: ModelRole);
    fn set_attention(&self, a: Attention);
    fn settings(&self) -> Pending<Settings>;
    /// Applied by core's settings actor to the LATEST settings (never a stale whole-struct overwrite), saved, then
    /// `CoreEvent::SettingsChanged`. Resolves with the new settings; fails (nothing changed) if the result does not
    /// validate.
    fn update_settings(&self, edit: SettingsEdit) -> Pending<Arc<Settings>>;
    /// Which keys are set; never the values.
    fn secrets_status(&self) -> Pending<SecretsStatus>;
    /// DPAPI save, then `ScholarHub::set_config`.
    fn update_secrets(&self, p: SecretsPatch) -> Pending<SecretsStatus>;
    /// Opt-in; refused in Offline mode.
    fn download_gutenberg_catalog(&self) -> StreamHandle<PullProgressView>;
    /// = `NoticeAction::StartOllama` and the banner's [Start]: `HostHandle::retry_now` (never launches the tray app).
    fn retry_ollama(&self) -> Pending<()>;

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
