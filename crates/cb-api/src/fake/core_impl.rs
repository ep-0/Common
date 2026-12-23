//! `FakeCore`: the `CoreApi` implementation. Each request locks the state, runs, applies its effects (events to the
//! hub, delayed tasks to the scheduler) before unlocking, and answers with a `Pending` that resolves after the
//! script's latency.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use cb_types::{
    Attention, Bibliography, CalibrationResult, Capture, CiteStyle, CiteTargetView, CollectionId, CollectionKind,
    CollectionView, CoreEvent, CourseId, CourseSummary, CourseView, CritiqueComment, CritiqueIssue, DeleteMode, Depth, DialogueControl,
    DialogueId, DialogueMode, DialogueQuery, DialogueSummary, DialogueView, DocId, DraftCapture, EntryDetail,
    EntryId, EntryPatch, EntryQuery, EntrySummary, ExportFormat, Facets, FolderContents, Folio, HarvestResult,
    HeadlinePref, HostState, InsertFormat, InsertPayload, InsertTarget, InsightCandidate, JobId,
    LessonDone, LessonPlace, LessonRef, LessonSay, LessonsCheck, LessonsFrom, LibraryNodeView, ModelRole, ModelStatus, OpenedDoc, Page, PullProgressView,
    QuestionId, RankedResource, RecentDoc, RecoveryChoice, RecoveryItem, RefineStyle, Resource, ResourceId,
    SaveReason, SavedDoc, SearchHit, SecretsPatch, SecretsStatus, SessionState, Settings, SettingsEdit, Shelf,
    ShutdownReport, SnapshotMeta, SpellConfig, StageSet, StartDialogue, Suggestion,
    SuggestionState, SystemStatus, TrashItem, TrashRef, TrashedDialogue, TurnId, TurnOptions, WorkRef,
};

use super::FakeScript;
use super::hub::Hub;
use super::recovery::FakeRecovery;
use super::sched::Scheduler;
use super::state::{Fx, State, not_found};
use super::system::{QUESTION_FIRST, QUESTION_GAP};
use super::{dialogue, enrich, settings_edit};
use crate::{CoreApi, CoreError, Pending, RecoveryRegistry, StreamHandle};

/// Time between the two batches `find_sources_for_text` streams.
const SOURCES_STEP: Duration = Duration::from_millis(120);

pub(super) struct Inner {
    state: Mutex<State>,
    hub: Hub,
    sched: Scheduler,
    recovery: Arc<FakeRecovery>,
    stopped: AtomicBool,
    latency: Duration,
    /// Fraction of enrichment stages that fail (clamped to 0..=1).
    pub(super) fail_rate: f32,
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs `f` on the state and applies its effects while the lock is held, so subscribers see events in the order
    /// the state changed. Emitting (unbounded channels) and scheduling never block, and neither takes the state lock.
    pub(super) fn with<R>(&self, f: impl FnOnce(&mut State, &mut Fx) -> R) -> R {
        let mut fx = Fx::default();
        let mut state = self.lock();
        let r = f(&mut state, &mut fx);
        for event in &fx.events {
            self.hub.emit(event);
        }
        for (delay, task) in fx.tasks {
            self.sched.schedule(delay, task);
        }
        drop(state);
        r
    }

    fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }
}

pub(super) struct FakeCore {
    inner: Arc<Inner>,
}

impl Drop for FakeCore {
    fn drop(&mut self) {
        self.inner.sched.stop();
    }
}

/// Clamps the script's failure rate into 0..=1 (NaN = never fail).
fn clamp_rate(rate: f32) -> f32 {
    if rate.is_nan() {
        0.0
    } else {
        rate.clamp(0.0, 1.0)
    }
}

pub(super) fn start(script: FakeScript) -> Arc<dyn CoreApi> {
    let FakeScript {
        entries,
        dialogues,
        tokens_per_s,
        fail_rate,
        host,
        latency,
        library,
        questions,
        fail_captures,
        on_battery,
        no_models,
    } = script;
    let recovery = Arc::new(FakeRecovery::default());
    let mut state = State::new(
        entries,
        dialogues,
        host,
        &library,
        fail_captures,
        Arc::clone(&recovery),
    );
    state.tokens_per_s = tokens_per_s;
    state.on_battery = on_battery;
    if no_models {
        state.installed.clear();
    }
    let inner = Arc::new_cyclic(|weak| Inner {
        state: Mutex::new(state),
        hub: Hub::default(),
        sched: Scheduler::start(weak.clone()),
        recovery,
        stopped: AtomicBool::new(false),
        latency,
        fail_rate: clamp_rate(fail_rate),
    });
    inner.with(|_, fx| {
        for (i, q) in questions.into_iter().enumerate() {
            let delay = QUESTION_FIRST
                .saturating_add(QUESTION_GAP.saturating_mul(u32::try_from(i).unwrap_or(u32::MAX)));
            fx.later(delay, move |inner| {
                inner.with(|st, fx| st.raise_question(q, fx))
            });
        }
    });
    Arc::new(FakeCore { inner })
}

/// A stream that has already ended (a stopped core).
fn ended<T>() -> StreamHandle<T> {
    let (tx, rx) = async_channel::unbounded();
    drop(tx);
    StreamHandle::new(rx, Arc::new(|| {}))
}

impl FakeCore {
    /// Runs `f` (a panic in it becomes an internal error) and answers after the script's latency.
    fn call<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut State, &mut Fx) -> Result<T, CoreError>,
    ) -> Pending<T> {
        if self.inner.is_stopped() {
            return Pending::ready(Err(CoreError::core_stopped()));
        }
        let r = crate::guard::guarded_call(|| self.inner.with(f))
            .unwrap_or_else(|panic| Err(CoreError::internal(panic)));
        self.respond(r)
    }

    fn respond<T: Send + 'static>(&self, r: Result<T, CoreError>) -> Pending<T> {
        if self.inner.latency.is_zero() {
            return Pending::ready(r);
        }
        let (resolver, pending) = Pending::channel();
        self.inner
            .sched
            .schedule(self.inner.latency, Box::new(move |_| resolver.resolve(r)));
        pending
    }

    /// Fire-and-forget calls: ignored once stopped; a panic is contained.
    fn fire(&self, f: impl FnOnce(&mut State, &mut Fx)) {
        if !self.inner.is_stopped() {
            let _ = crate::guard::guarded_call(|| self.inner.with(f));
        }
    }

    /// A stream fed by `start` (which gets the sender); ended at once when the core is stopped.
    fn stream<T: Send + 'static>(
        &self,
        start: impl FnOnce(&mut State, async_channel::Sender<T>, &mut Fx),
    ) -> StreamHandle<T> {
        if self.inner.is_stopped() {
            return ended();
        }
        let (tx, rx) = async_channel::unbounded();
        let _ = crate::guard::guarded_call(|| self.inner.with(|st, fx| start(st, tx, fx)));
        StreamHandle::new(rx, Arc::new(|| {}))
    }
}

impl CoreApi for FakeCore {
    fn subscribe(&self) -> StreamHandle<CoreEvent> {
        if self.inner.is_stopped() {
            return ended();
        }
        self.inner.hub.subscribe()
    }

    fn recovery(&self) -> Arc<dyn RecoveryRegistry> {
        self.inner.recovery.clone()
    }

    // ---- capture and entries ----

    fn capture(&self, c: Capture) -> Pending<EntrySummary> {
        self.call(move |st, fx| st.capture(c, fx))
    }

    fn save_draft(&self, d: Option<DraftCapture>) -> Pending<()> {
        self.call(move |st, _| {
            st.draft = d;
            Ok(())
        })
    }

    fn load_draft(&self) -> Pending<Option<DraftCapture>> {
        self.call(|st, _| Ok(st.draft.clone()))
    }

    fn query_entries(&self, q: EntryQuery) -> Pending<Page<EntrySummary>> {
        self.call(move |st, _| Ok(st.query(&q)))
    }

    fn facets(&self, q: EntryQuery) -> Pending<Facets> {
        self.call(move |st, _| Ok(st.facets(&q)))
    }

    fn entry_detail(&self, id: EntryId) -> Pending<Option<EntryDetail>> {
        self.call(move |st, _| {
            Ok(st.entries.get(&id).map(|e| EntryDetail { source: super::entries::source_of(e), ..e.detail.clone() }))
        })
    }

    fn mark_seen(&self, id: EntryId) {
        self.fire(move |st, _| st.mark_seen(id));
    }

    fn edit_original(&self, id: EntryId, text: String) -> Pending<u32> {
        self.call(move |st, fx| st.edit_original(id, text, fx))
    }

    fn set_headline(&self, id: EntryId, pref: HeadlinePref) -> Pending<()> {
        self.call(move |st, fx| st.set_headline(id, pref, fx))
    }

    fn refine(&self, id: EntryId, style: RefineStyle) -> Pending<()> {
        self.call(move |st, fx| st.refine(id, style, fx))
    }

    fn patch_entry(&self, id: EntryId, p: EntryPatch) -> Pending<EntrySummary> {
        self.call(move |st, fx| st.patch_entry(id, p, fx))
    }

    fn set_resource_state(
        &self,
        entry: EntryId,
        res: ResourceId,
        s: SuggestionState,
    ) -> Pending<()> {
        self.call(move |st, fx| st.set_resource_state(entry, res, s, fx))
    }

    fn delete_entry(&self, id: EntryId, mode: DeleteMode) -> Pending<()> {
        self.call(move |st, fx| st.delete_entry(id, mode, fx))
    }

    fn resolve_duplicate(&self, id: EntryId, other: EntryId, merge: bool) -> Pending<()> {
        self.call(move |st, fx| st.resolve_duplicate(id, other, merge, fx))
    }

    fn enrich(&self, id: EntryId, stages: StageSet, force: bool) -> Pending<()> {
        self.call(move |st, fx| st.enrich(id, stages, force, fx))
    }

    fn cancel_enrich(&self, id: EntryId) -> Pending<()> {
        self.call(move |st, fx| st.cancel_enrich(id, fx))
    }

    fn suggest_for_passage(&self, doc: Option<DocId>, passage: String) -> Pending<Vec<Suggestion>> {
        let _ = doc;
        self.call(move |st, _| Ok(st.suggest_for_passage(&passage)))
    }

    fn written_before(&self, doc: Option<DocId>, passage: String) -> Pending<Vec<cb_types::EarlierPassage>> {
        self.call(move |st, _| Ok(st.written_before(doc, &passage)))
    }

    fn gathered(&self, question: EntryId) -> Pending<Vec<EntrySummary>> {
        self.call(move |st, _| Ok(st.bears_on(question)))
    }

    fn gather_for(&self, question: EntryId) -> Pending<Vec<EntrySummary>> {
        self.call(move |st, fx| Ok(st.gather_for(question, fx)))
    }

    fn leave_out(&self, question: EntryId, entry: EntryId, out: bool) -> Pending<()> {
        self.call(move |st, fx| st.leave_out(question, entry, out, fx))
    }

    fn put_to(&self, question: EntryId, entry: EntryId) -> Pending<()> {
        self.call(move |st, fx| st.put_to(question, entry, fx))
    }

    fn find_sources_for_text(&self, text: String) -> StreamHandle<Vec<RankedResource>> {
        self.stream(move |st, tx, fx| {
            if st.settings.network.offline || text.trim().is_empty() {
                return;
            }
            let seeds = super::text::content_terms(&text);
            let found =
                enrich::fake_resources(&seeds, super::text::seed_of(uuid::Uuid::now_v7(), 7), true);
            let first: Vec<RankedResource> = found.iter().take(1).cloned().collect();
            let early = tx.clone();
            fx.later(SOURCES_STEP, move |_| {
                let _ = early.try_send(first);
            });
            fx.later(SOURCES_STEP.saturating_mul(2), move |_| {
                let _ = tx.try_send(found);
            });
        })
    }

    fn format_insert(
        &self,
        target: InsertTarget,
        format: InsertFormat,
        style: CiteStyle,
    ) -> Pending<InsertPayload> {
        self.call(move |st, fx| st.format_insert(target, format, style, fx))
    }

    fn insert_cited(&self, target: InsertTarget, format: InsertFormat, before: Vec<String>) -> Pending<InsertPayload> {
        self.call(move |st, fx| st.insert_cited(target, format, &before, fx))
    }

    fn cite_reading(&self, reading: Resource, before: Vec<String>) -> Pending<String> {
        self.call(move |st, _| Ok(st.cite_reading(reading, &before)))
    }

    fn bibliography(&self, doc: DocId, text: String) -> Pending<Bibliography> {
        self.call(move |st, _| Ok(st.bibliography(doc, &text)))
    }

    fn complete_titles(&self, prefix: String, limit: u32) -> Pending<Vec<(EntryId, String)>> {
        self.call(move |st, _| Ok(st.complete_titles(&prefix, limit)))
    }

    fn resolve_cite_key(&self, key: String) -> Pending<Option<CiteTargetView>> {
        self.call(move |st, _| Ok(st.resolve_cite_key(&key)))
    }

    fn search_everything(&self, q: String, limit: u32) -> Pending<Vec<SearchHit>> {
        self.call(move |st, _| Ok(st.search_everything(&q, limit)))
    }

    // ---- collections and folios ----

    fn collections(&self) -> Pending<Vec<CollectionView>> {
        self.call(|st, _| Ok(st.collections_view()))
    }

    fn create_collection(&self, name: String, kind: CollectionKind) -> Pending<CollectionView> {
        self.call(move |st, _| st.create_collection(&name, kind))
    }

    fn rename_collection(&self, c: CollectionId, name: String) -> Pending<()> {
        self.call(move |st, _| st.rename_collection(c, &name))
    }

    fn remove_collection(&self, c: CollectionId) -> Pending<()> {
        self.call(move |st, _| st.remove_collection(c))
    }

    fn add_to_collection(&self, c: CollectionId, e: EntryId) -> Pending<()> {
        self.call(move |st, fx| st.add_to_collection(c, e, fx))
    }

    fn remove_from_collection(&self, c: CollectionId, e: EntryId) -> Pending<()> {
        self.call(move |st, fx| st.remove_from_collection(c, e, fx))
    }

    fn folio(&self, doc: DocId) -> Pending<Folio> {
        self.call(move |st, _| Ok(st.folio(doc)))
    }

    fn reorder_collection(
        &self,
        c: CollectionId,
        e: EntryId,
        after: Option<EntryId>,
    ) -> Pending<()> {
        self.call(move |st, _| st.reorder_collection(c, e, after))
    }

    // ---- documents and the library ----

    fn library_tree(&self) -> Pending<Vec<LibraryNodeView>> {
        self.call(|st, _| Ok(st.library.tree()))
    }

    fn open_doc(&self, path: PathBuf) -> Pending<OpenedDoc> {
        self.call(move |st, _| st.open_file(&path))
    }

    fn open_essay(&self, doc: DocId) -> Pending<OpenedDoc> {
        self.call(move |st, _| {
            let path = st.library.path_of(doc)?;
            st.library.start_editing(doc);
            st.open_doc(&path)
        })
    }

    fn new_doc(&self, dir: Option<PathBuf>, title: String) -> Pending<OpenedDoc> {
        self.call(move |st, _| {
            let path = st.library.new_doc(dir, &title)?;
            st.open_doc(&path)
        })
    }

    fn shelf(&self) -> Pending<Shelf> {
        self.call(|st, fx| Ok(st.shelf(fx)))
    }

    fn draft_in(&self, draft: DocId, dir: PathBuf) -> Pending<()> {
        self.call(move |st, _| {
            st.library.draft_in(draft, dir);
            Ok(())
        })
    }

    fn folder_contents(&self, dir: PathBuf) -> Pending<FolderContents> {
        self.call(move |st, _| st.library.contents(&dir))
    }

    fn create_folder(&self, parent: PathBuf, name: String) -> Pending<PathBuf> {
        self.call(move |st, fx| {
            let made = st.library.create_folder(&parent, &name)?;
            fx.emit(CoreEvent::ListsChanged);
            Ok(made)
        })
    }

    fn rename_path(&self, from: PathBuf, to_name: String) -> Pending<PathBuf> {
        self.call(move |st, fx| {
            let (to, moves) = st.library.rename(&from, &to_name)?;
            st.library.named_by_a_person(&to);
            st.path_moved(&from, &to, moves, false, fx);
            Ok(to)
        })
    }

    fn move_path(&self, from: PathBuf, to_dir: PathBuf) -> Pending<PathBuf> {
        self.call(move |st, fx| {
            let (to, moves) = st.library.move_to(&from, &to_dir)?;
            st.path_moved(&from, &to, moves, false, fx);
            Ok(to)
        })
    }

    fn trash_path(&self, path: PathBuf) -> Pending<PathBuf> {
        self.call(move |st, fx| {
            let (to, moves) = st.library.trash(&path)?;
            st.path_moved(&path, &to, moves, true, fx);
            Ok(to)
        })
    }

    fn recent_docs(&self, limit: u32) -> Pending<Vec<RecentDoc>> {
        self.call(move |st, _| Ok(st.library.recent(limit)))
    }

    fn forget_recent(&self, doc: DocId) -> Pending<()> {
        self.call(move |st, _| st.library.forget_recent(doc))
    }

    fn save_doc(&self, doc: DocId, text: String, reason: SaveReason) -> Pending<SavedDoc> {
        self.call(move |st, _| st.saving(doc, text, |library, text| library.save(doc, text, reason)))
    }

    fn save_new_doc(&self, draft: DocId, text: String, reason: SaveReason) -> Pending<SavedDoc> {
        self.call(move |st, _| st.saving(draft, text, |library, text| library.save_new(draft, text, reason)))
    }

    fn name_after_text(&self, doc: DocId, title: String) -> Pending<()> {
        self.call(move |st, fx| {
            let moves = st.library.name_after_text(doc, &title)?;
            st.apply_moves(moves, false, fx);
            Ok(())
        })
    }

    fn close_doc(&self, doc: DocId, unsaved: Option<String>, title: Option<String>) -> Pending<()> {
        self.call(move |st, fx| {
            // Notes set aside for it, passages put aside with it, or text from before a crash that waits for it keep a
            // blank essay out of the trash.
            let known = st.library.known(doc).unwrap_or(doc);
            let gathered = st.gathered(known) || st.has_unsaved(known);
            let begun = st.begun_with(known).map(str::to_owned);
            let (title, begun) = (title.as_deref(), begun.as_deref());
            let (named, trashed) = match unsaved {
                Some(text) => {
                    st.saving(doc, text, |library, text| library.close(doc, Some(text), title, gathered, begun))?
                }
                None => st.library.close(doc, None, title, gathered, begun)?,
            };
            st.apply_moves(named, false, fx);
            st.apply_moves(trashed, true, fx);
            Ok(())
        })
    }

    fn save_doc_as(&self, doc: DocId, text: String, dest: PathBuf) -> Pending<SavedDoc> {
        self.call(move |st, fx| {
            let (saved, from) = st.library.save_as(doc, text, &dest)?;
            let to = saved.meta.path.clone();
            st.recovery.moved(doc, to.clone());
            st.recovery.discard(doc);
            if from != to {
                fx.emit(CoreEvent::DocMoved {
                    doc,
                    from,
                    to,
                    title: saved.meta.title.clone(),
                    trashed: false,
                });
            }
            Ok(saved)
        })
    }

    fn text_in_file(&self, doc: DocId) -> Pending<cb_types::FileText> {
        self.call(move |st, _| st.library.text_in_file(doc))
    }

    fn took_text(&self, doc: DocId, text: String, before: String) -> Pending<()> {
        self.call(move |st, _| {
            st.library.took_text(doc, text, &before)?;
            st.recovery.discard(doc);
            Ok(())
        })
    }

    fn put_aside(&self, doc: DocId, text: String) -> Pending<cb_types::Cutting> {
        self.call(move |st, _| st.library.put_aside(doc, text))
    }

    fn cuttings(&self, doc: DocId) -> Pending<Vec<cb_types::Cutting>> {
        self.call(move |st, _| Ok(st.library.cuttings(doc)))
    }

    fn delete_cutting(&self, id: cb_types::CuttingId) -> Pending<()> {
        self.call(move |st, _| st.library.mark_cutting(id, true))
    }

    fn restore_cutting(&self, id: cb_types::CuttingId) -> Pending<()> {
        self.call(move |st, _| st.library.mark_cutting(id, false))
    }

    fn beside(&self, doc: DocId) -> Pending<Vec<cb_types::Beside>> {
        self.call(move |st, _| Ok(st.library.beside(doc)))
    }

    fn keep_beside(&self, it: cb_types::Beside) -> Pending<()> {
        self.call(move |st, fx| {
            let doc = it.doc;
            st.library.keep_beside(it)?;
            fx.emit(CoreEvent::BesideChanged(doc));
            Ok(())
        })
    }

    fn delete_beside(&self, id: cb_types::BesideId) -> Pending<()> {
        self.call(move |st, fx| {
            fx.emit(CoreEvent::BesideChanged(st.library.mark_beside(id, true)?));
            Ok(())
        })
    }

    fn restore_beside(&self, id: cb_types::BesideId) -> Pending<()> {
        self.call(move |st, fx| {
            fx.emit(CoreEvent::BesideChanged(st.library.mark_beside(id, false)?));
            Ok(())
        })
    }

    fn where_stopped(&self, doc: DocId) -> Pending<Option<String>> {
        self.call(move |st, _| Ok(st.library.where_stopped(doc)))
    }

    fn set_where_stopped(&self, doc: DocId, note: Option<String>) -> Pending<()> {
        self.call(move |st, _| st.library.set_where_stopped(doc, note))
    }

    fn record_insertion(&self, doc: DocId, payload: InsertPayload) -> Pending<()> {
        self.call(move |st, fx| st.record_insertion(doc, &payload, fx))
    }

    fn export_doc(
        &self,
        doc: DocId,
        text: String,
        fmt: ExportFormat,
        dest: PathBuf,
    ) -> Pending<PathBuf> {
        self.call(move |st, _| {
            let meta = st.library.meta(doc).ok_or_else(|| not_found("document"))?;
            let body = match fmt {
                ExportFormat::Markdown => text,
                ExportFormat::Html => html_page(&meta.title, &text),
                ExportFormat::Docx => {
                    format!("[fake .docx export of \"{}\"]\n\n{text}", meta.title)
                }
                ExportFormat::Pdf => format!("[fake .pdf export of \"{}\"]\n\n{text}", meta.title),
            };
            st.library.write_file(&dest, body)?;
            Ok(dest)
        })
    }

    /// The returned path (under `%TEMP%`) is written only to FakeCore's in-memory file map, like every other
    /// FakeCore write: nothing touches the disk, so a browser asked to open it finds no file.
    fn print_doc(&self, doc: DocId, text: String) -> Pending<PathBuf> {
        self.call(move |st, _| {
            let meta = st.library.meta(doc).ok_or_else(|| not_found("document"))?;
            let path = std::env::temp_dir().join(format!("common-print-{doc}.html"));
            st.library
                .write_file(&path, html_page(&meta.title, &text))?;
            Ok(path)
        })
    }

    fn snapshots(&self, doc: DocId) -> Pending<Vec<SnapshotMeta>> {
        self.call(move |st, _| st.library.snapshots(doc))
    }

    fn snapshot_now(&self, doc: DocId, text: String) -> Pending<SnapshotMeta> {
        self.call(move |st, _| {
            st.library.keep(doc, &text, cb_types::kept::MANUAL)?;
            st.library.snapshots(doc)?.into_iter().next().ok_or_else(|| not_found("version"))
        })
    }

    fn snapshot_text(&self, doc: DocId, id: i64) -> Pending<String> {
        self.call(move |st, _| st.library.snapshot_text(doc, id))
    }

    fn recovery_items(&self) -> Pending<Vec<RecoveryItem>> {
        self.call(|st, _| Ok(st.recovery.items()))
    }

    fn resolve_recovery(&self, doc: DocId, choice: RecoveryChoice) -> Pending<Option<String>> {
        self.call(move |st, _| match choice {
            RecoveryChoice::Restore => st
                .recovery
                .item(doc)
                .map(|item| Some(item.journal_text))
                .ok_or_else(|| not_found("recovered text")),
            RecoveryChoice::Discard => {
                if let Some(item) = st.recovery.item(doc).filter(|_| !st.library.is_asked(doc)) {
                    st.library.keep(doc, &item.journal_text, cb_types::kept::UNSAVED)?;
                    st.recovery.discard(doc);
                }
                Ok(None)
            }
        })
    }

    fn spell_config(&self) -> Pending<SpellConfig> {
        self.call(|st, _| {
            Ok(SpellConfig {
                language: st.settings.editor.language.clone(),
                dictionary: None,
                user_dict: fake_user_dict(),
            })
        })
    }

    fn ignored_words(&self, doc: DocId) -> Pending<Vec<String>> {
        self.call(move |st, _| Ok(st.ignored_words.get(&doc).cloned().unwrap_or_default()))
    }

    fn session(&self) -> Pending<SessionState> {
        self.call(|st, _| Ok(st.session_now()))
    }

    fn save_session(&self, session: SessionState) -> Pending<()> {
        self.call(move |st, _| {
            st.session = session;
            Ok(())
        })
    }

    fn ignore_word(&self, doc: DocId, word: String) -> Pending<()> {
        self.call(move |st, _| {
            st.ignored_words.entry(doc).or_default().push(word);
            Ok(())
        })
    }

    // ---- dialogue ----

    fn start_dialogue(&self, s: StartDialogue) -> Pending<DialogueView> {
        self.call(move |st, fx| st.start_dialogue(s, None, fx))
    }

    fn discuss_point(&self, s: StartDialogue, point: String) -> Pending<DialogueView> {
        self.call(move |st, fx| st.start_dialogue(s, Some(point), fx))
    }

    fn dialogue(&self, id: DialogueId) -> Pending<DialogueView> {
        self.call(move |st, _| st.dialogue_view(id))
    }

    fn list_dialogues(&self, q: DialogueQuery) -> Pending<Page<DialogueSummary>> {
        self.call(move |st, _| Ok(st.list_dialogues(&q)))
    }

    fn send_turn(&self, id: DialogueId, text: String, o: TurnOptions) -> Pending<TurnId> {
        self.call(move |st, fx| st.send_turn(id, text, &o, fx))
    }

    fn regenerate(&self, id: DialogueId, o: TurnOptions) -> Pending<TurnId> {
        self.call(move |st, fx| st.regenerate(id, &o, fx))
    }

    fn edit_and_resend(
        &self,
        id: DialogueId,
        turn: TurnId,
        text: String,
        o: TurnOptions,
    ) -> Pending<TurnId> {
        self.call(move |st, fx| st.edit_and_resend(id, turn, text, &o, fx))
    }

    fn continue_reply(&self, id: DialogueId) -> Pending<TurnId> {
        self.call(move |st, fx| st.continue_reply(id, fx))
    }

    fn stop_turn(&self, id: DialogueId) -> Pending<()> {
        self.call(move |st, fx| st.stop_turn(id, fx))
    }

    fn hurry_turn(&self, id: DialogueId) -> Pending<()> {
        self.call(move |st, fx| st.hurry_turn(id, fx))
    }

    fn expected_times(&self) -> Pending<Vec<(Depth, u32)>> {
        self.respond(Ok(dialogue::expected_times()))
    }

    fn dialogue_control(&self, id: DialogueId, c: DialogueControl) -> Pending<()> {
        self.call(move |st, fx| st.dialogue_control(id, c, fx))
    }

    fn open_in_mode(&self, id: DialogueId, mode: DialogueMode, o: TurnOptions) -> Pending<DialogueView> {
        self.call(move |st, fx| st.open_in_mode(id, mode, &o, fx))
    }

    fn delete_dialogue(&self, id: DialogueId) -> Pending<()> {
        self.call(move |st, fx| st.delete_dialogue(id, fx))
    }

    fn restore_dialogue(&self, id: DialogueId) -> Pending<()> {
        self.call(move |st, fx| st.restore_dialogue(id, fx))
    }

    fn deleted_dialogues(&self) -> Pending<Vec<TrashedDialogue>> {
        self.call(move |st, _| Ok(st.deleted_dialogues()))
    }

    fn trash(&self) -> Pending<Vec<TrashItem>> {
        self.call(move |st, _| Ok(st.trash()))
    }

    fn restore_from_trash(&self, what: TrashRef) -> Pending<()> {
        self.call(move |st, fx| st.restore_from_trash(what, fx))
    }

    fn delete_for_good(&self, what: Vec<TrashRef>) -> Pending<u32> {
        self.call(move |st, fx| Ok(st.delete_for_good(what, fx)))
    }

    fn reading_list(&self) -> Pending<Vec<cb_types::ReadingItem>> {
        self.call(move |st, _| Ok(st.reading_list()))
    }

    fn put_on_reading_list(&self, item: cb_types::ReadingItem) -> Pending<ResourceId> {
        self.call(move |st, fx| Ok(st.put_on_reading_list(item, fx)))
    }

    fn remove_from_reading_list(&self, id: ResourceId) -> Pending<()> {
        self.call(move |st, fx| {
            st.remove_from_reading_list(id, fx);
            Ok(())
        })
    }

    fn earlier_note(&self, another: bool) -> Pending<Option<cb_types::EarlierNote>> {
        self.call(move |st, _| Ok(st.earlier_note(another)))
    }

    fn hide_earlier_note(&self) -> Pending<()> {
        self.call(move |st, _| {
            st.hide_earlier_note();
            Ok(())
        })
    }

    fn harvest(&self, id: DialogueId, job: JobId) -> Pending<HarvestResult> {
        let latency = self.inner.latency;
        self.call(move |st, fx| {
            dialogue::signs_of_life(job, latency, fx);
            st.harvest(id)
        })
    }

    fn save_insights(&self, id: DialogueId, picks: Vec<InsightCandidate>) -> Pending<Vec<EntryId>> {
        self.call(move |st, fx| st.save_insights(id, picks, fx))
    }

    fn critique_passage(
        &self,
        passage: String,
        base_offset: usize,
        focus: Option<CritiqueIssue>,
        job: JobId,
    ) -> Pending<Vec<CritiqueComment>> {
        // Pure text work: runs without the state lock (a panic here cannot poison it).
        if self.inner.is_stopped() {
            return Pending::ready(Err(CoreError::core_stopped()));
        }
        let latency = self.inner.latency;
        self.fire(move |_, fx| dialogue::signs_of_life(job, latency, fx));
        let r = crate::guard::guarded_call(|| dialogue::critique(&passage, base_offset, focus))
            .unwrap_or_else(|panic| Err(CoreError::internal(panic)));
        self.respond(r)
    }

    // ---- books ----

    fn open_book(&self, path: PathBuf) -> Pending<cb_types::BookFile> {
        self.call(move |st, _| Ok(st.books.open(path)))
    }

    fn books(&self) -> Pending<Vec<cb_types::BookFile>> {
        self.call(|st, _| Ok(st.books.all()))
    }

    fn book(&self, id: cb_types::BookId) -> Pending<cb_types::BookFile> {
        self.call(move |st, _| st.books.one(id).cloned())
    }

    fn find_book(&self, id: cb_types::BookId, path: PathBuf) -> Pending<cb_types::BookFile> {
        self.call(move |st, _| st.books.found(id, path))
    }

    fn name_book(&self, id: cb_types::BookId, title: Option<String>, author: Option<String>) -> Pending<()> {
        self.call(move |st, _| {
            st.books.name(id, title, author)?;
            st.book_named(id)
        })
    }

    fn leave_book(&self, id: cb_types::BookId, page: u32, place: f32, zoom: f32) -> Pending<()> {
        self.call(move |st, _| st.books.leave(id, page, place, zoom))
    }

    fn book_marks(&self, id: cb_types::BookId) -> Pending<Vec<cb_types::BookMark>> {
        self.call(move |st, _| Ok(st.books.marks(id)))
    }

    fn keep_book_mark(&self, mark: cb_types::BookMark) -> Pending<()> {
        self.call(move |st, _| st.books.keep_mark(mark))
    }

    fn delete_book_mark(&self, id: cb_types::BookMarkId) -> Pending<()> {
        self.call(move |st, _| st.books.delete_mark(id, true))
    }

    fn restore_book_mark(&self, id: cb_types::BookMarkId) -> Pending<()> {
        self.call(move |st, _| st.books.delete_mark(id, false))
    }

    fn cite_book(&self, id: cb_types::BookId, place: String, before: Vec<String>) -> Pending<String> {
        self.call(move |st, _| {
            let book = st.books.one(id).cloned()?;
            Ok(st.cite_book(&book, &place, &before))
        })
    }

    fn cited_book(&self, key: String) -> Pending<Option<cb_types::BookId>> {
        self.call(move |st, _| Ok(st.readings.get(&key).and_then(cb_types::book_of)))
    }

    // ---- lessons ----

    fn courses(&self) -> Pending<Vec<CourseSummary>> {
        self.call(|st, _| Ok(st.courses()))
    }

    fn course(&self, id: CourseId) -> Pending<CourseView> {
        self.call(move |st, _| st.course(id))
    }

    fn check_lessons(&self, from: LessonsFrom) -> Pending<LessonsCheck> {
        self.call(move |st, _| st.check_lessons(from))
    }

    fn add_lessons(&self, text: String, update: Option<CourseId>) -> Pending<CourseId> {
        self.call(move |st, fx| st.add_lessons(text, update, fx))
    }

    fn lessons_before(&self, id: CourseId) -> Pending<()> {
        self.call(move |st, fx| st.lessons_before(id, fx))
    }

    fn save_lessons_copy(&self, id: CourseId, dest: PathBuf) -> Pending<()> {
        self.call(move |st, _| st.save_lessons_copy(id, &dest))
    }

    fn remove_lessons(&self, id: CourseId) -> Pending<()> {
        self.call(move |st, fx| st.remove_lessons(id, fx))
    }

    fn leave_off(&self, at: LessonRef) -> Pending<()> {
        self.call(move |st, fx| st.leave_off(at, fx))
    }

    fn discuss_idea(&self, at: LessonRef, again: bool) -> Pending<DialogueView> {
        self.call(move |st, fx| st.discuss_idea(at, again, fx))
    }

    fn lesson_say(&self, id: DialogueId, say: LessonSay) -> Pending<DialogueView> {
        self.call(move |st, _| st.lesson_say(id, say))
    }

    fn begin_lesson_essay(&self, at: LessonRef, title: String) -> Pending<DocId> {
        self.call(move |st, fx| st.begin_lesson_essay(&at, &title, fx))
    }

    fn begin_lesson_notes(&self, at: LessonRef) -> Pending<DocId> {
        self.call(move |st, fx| st.begin_lesson_notes(at, fx))
    }

    fn mark_lesson_step(&self, id: CourseId, what: LessonDone, done: bool) -> Pending<()> {
        self.call(move |st, fx| st.mark_lesson_step(id, what, done, fx))
    }

    fn lesson_of(&self, what: WorkRef) -> Pending<Option<LessonPlace>> {
        self.call(move |st, _| Ok(st.lesson_of(what)))
    }

    // ---- questions, notices and retries ----

    fn answer_question(&self, id: QuestionId, choice: String, remember: bool) -> Pending<()> {
        self.call(move |st, fx| st.answer_question(id, &choice, remember, fx))
    }

    fn retry(&self, job: JobId) -> Pending<()> {
        self.call(move |st, fx| st.retry_job(job, fx))
    }

    // ---- models and system ----

    fn system_status(&self) -> Pending<SystemStatus> {
        self.call(|st, _| Ok(st.system_status()))
    }

    fn model_inventory(&self) -> Pending<Vec<ModelStatus>> {
        self.call(|st, _| Ok(st.model_inventory()))
    }

    fn pull_model(&self, name: String) -> StreamHandle<PullProgressView> {
        self.stream(move |st, tx, fx| st.pull_model(name, tx, fx))
    }

    fn calibrate(&self) -> Pending<CalibrationResult> {
        self.call(|st, _| st.calibrate())
    }

    fn prewarm(&self, role: ModelRole) {
        let _ = role;
    }

    fn set_attention(&self, a: Attention) {
        self.fire(move |st, _| st.attention = a);
    }

    fn settings(&self) -> Pending<Settings> {
        self.call(|st, _| Ok(Settings::clone(&st.settings)))
    }

    fn update_settings(&self, edit: SettingsEdit) -> Pending<Arc<Settings>> {
        self.call(move |st, fx| {
            let next = settings_edit::apply_edit(&st.settings, &st.defaults, &edit)?;
            Ok(st.set_settings(next, fx))
        })
    }

    fn essays_folder(&self) -> Pending<cb_types::EssaysFolder> {
        self.call(|st, _| Ok(st.essays_folder()))
    }

    fn keep_essays_in(&self, folder: PathBuf, move_them: bool) -> Pending<cb_types::EssaysFolder> {
        self.call(move |st, fx| {
            let edit = SettingsEdit::set("/library_dir", serde_json::json!(folder));
            let next = settings_edit::apply_edit(&st.settings, &st.defaults, &edit)?;
            st.set_settings(next, fx);
            st.essays_move = move_them;
            Ok(st.essays_folder())
        })
    }

    fn secrets_status(&self) -> Pending<SecretsStatus> {
        self.call(|st, _| Ok(st.secrets.status()))
    }

    fn update_secrets(&self, p: SecretsPatch) -> Pending<SecretsStatus> {
        self.call(move |st, _| {
            st.secrets.apply(p);
            Ok(st.secrets.status())
        })
    }

    fn retry_ollama(&self) -> Pending<()> {
        self.call(|st, fx| st.retry_ollama(fx))
    }

    // ---- backups ----

    fn backups(&self) -> Pending<cb_types::Backups> {
        self.call(|st, _| Ok(st.backups.shown.clone()))
    }

    fn back_up_now(&self) -> Pending<()> {
        self.call(|st, fx| {
            st.back_up_now(fx);
            Ok(())
        })
    }

    fn restore_at_next_start(&self, backup: Option<String>) -> Pending<()> {
        self.call(move |st, fx| {
            st.backups.shown.pending = backup;
            fx.emit(CoreEvent::BackupsChanged);
            Ok(())
        })
    }

    fn bring_in_notes(&self, folder: PathBuf) -> Pending<cb_types::BroughtIn> {
        self.call(move |st, fx| st.bring_in_notes(&folder, fx))
    }

    // ---- lifecycle ----

    fn shutdown(&self, budget: Duration) -> Pending<ShutdownReport> {
        let started = Instant::now();
        let _ = budget;
        let was_stopped = self.inner.stopped.swap(true, Ordering::AcqRel);
        let host = self.inner.lock().host.clone();
        if !was_stopped {
            self.inner.recovery.flush_all_sync();
        }
        // Always (both are idempotent): after an `emergency_stop` these release whatever it could not without
        // taking a lock, so every outstanding Pending resolves and every event stream ends.
        self.inner.sched.stop();
        self.inner.hub.close_all();
        let owned = matches!(host, HostState::Owned { .. });
        Pending::ready(Ok(ShutdownReport {
            mode: if owned {
                "owned".to_owned()
            } else {
                "external".to_owned()
            },
            unloaded: Vec::new(),
            killed: owned && !was_stopped,
            elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        }))
    }

    fn emergency_stop(&self) {
        // Never waits on a lock: stop first (nothing new runs; the scheduler drops its queue, resolving every
        // outstanding Pending with "core stopped"), flush the recovery slots, then end the event streams unless
        // another thread holds the subscriber list right now (`shutdown` or dropping the core ends them then).
        self.inner.stopped.store(true, Ordering::Release);
        self.inner.sched.halt();
        self.inner.recovery.flush_all_sync();
        self.inner.hub.try_close_all();
    }
}

/// Where FakeCore tells the editor's Speller to keep learned words: a per-process folder under `%TEMP%`, never the
/// library (cb-spell creates the file and its folder when a word is learned; §5.2 keeps the real one at
/// `<config>\user.dic`).
fn fake_user_dict() -> PathBuf {
    std::env::temp_dir()
        .join(format!("common-fake-{}", std::process::id()))
        .join("dict")
        .join("user.dic")
}

/// A minimal printable page (the text as preformatted Markdown).
fn html_page(title: &str, body: &str) -> String {
    let escape = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    };
    format!(
        "<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\"><title>{}</title></head>\n<body><pre>{}</pre></body></html>\n",
        escape(title),
        escape(body)
    )
}
