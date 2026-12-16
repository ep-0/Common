//! `FakeCore`: the `CoreApi` implementation. Each request locks the state, runs, applies its effects (events to the
//! hub, delayed tasks to the scheduler) before unlocking, and answers with a `Pending` that resolves after the
//! script's latency.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use cb_types::{
    Attention, CalibrationResult, Capture, CiteStyle, CiteTargetView, CollectionId, CollectionKind,
    CollectionView, CoreEvent, CritiqueComment, CritiqueIssue, DeleteMode, DialogueControl,
    DialogueId, DialogueQuery, DialogueSummary, DialogueView, DocId, DraftCapture, EntryDetail,
    EntryId, EntryPatch, EntryQuery, EntrySummary, ExportFormat, Facets, HarvestResult,
    HeadlinePref, HostState, InsertFormat, InsertPayload, InsertTarget, InsightCandidate, JobId,
    LibraryNodeView, MachineFacts, ModelRole, ModelStatus, OpenedDoc, Page, PullProgressView,
    QuestionId, RankedResource, RecentDoc, RecoveryChoice, RecoveryItem, RefineStyle, ResourceId,
    SaveReason, SavedDoc, SearchHit, SecretsPatch, SecretsStatus, Settings, SettingsEdit,
    ShutdownReport, SnapshotMeta, SpellConfig, StageSet, StartDialogue, Suggestion,
    SuggestionState, SystemStatus, TurnId, TurnOptions,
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
        self.call(move |st, _| Ok(st.entries.get(&id).map(|e| e.detail.clone())))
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
        self.call(move |st, _| st.remove_from_collection(c, e))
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
        self.call(move |st, _| st.open_doc(&path))
    }

    fn new_doc(&self, dir: Option<PathBuf>, title: String) -> Pending<OpenedDoc> {
        self.call(move |st, _| {
            let path = st.library.new_doc(dir, &title)?;
            st.open_doc(&path)
        })
    }

    fn create_folder(&self, parent: PathBuf, name: String) -> Pending<PathBuf> {
        self.call(move |st, _| st.library.create_folder(&parent, &name))
    }

    fn rename_path(&self, from: PathBuf, to_name: String) -> Pending<PathBuf> {
        self.call(move |st, fx| {
            let (to, moves) = st.library.rename(&from, &to_name)?;
            st.apply_moves(moves, false, fx);
            Ok(to)
        })
    }

    fn move_path(&self, from: PathBuf, to_dir: PathBuf) -> Pending<PathBuf> {
        self.call(move |st, fx| {
            let (to, moves) = st.library.move_to(&from, &to_dir)?;
            st.apply_moves(moves, false, fx);
            Ok(to)
        })
    }

    fn trash_path(&self, path: PathBuf) -> Pending<PathBuf> {
        self.call(move |st, fx| {
            let (to, moves) = st.library.trash(&path)?;
            st.apply_moves(moves, true, fx);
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
        self.call(move |st, _| {
            let saved = st.library.save(doc, text, reason)?;
            st.recovery.discard(doc);
            Ok(saved)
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
                    trashed: false,
                });
            }
            Ok(saved)
        })
    }

    fn check_external_change(&self, doc: DocId) -> Pending<Option<String>> {
        self.call(move |st, _| st.library.external_change(doc))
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
    ) -> Pending<()> {
        self.call(move |st, _| {
            let meta = st.library.meta(doc).ok_or_else(|| not_found("document"))?;
            let body = match fmt {
                ExportFormat::Markdown => text,
                ExportFormat::Html => html_page(&meta.title, &text),
                ExportFormat::Docx => {
                    format!("[fake .docx export of \"{}\"]\n\n{text}", meta.title)
                }
            };
            st.library.write_file(&dest, body)
        })
    }

    /// The returned path (under `%TEMP%`) is written only to FakeCore's in-memory file map, like every other
    /// FakeCore write: nothing touches the disk, so a browser asked to open it finds no file.
    fn print_doc(&self, doc: DocId, text: String) -> Pending<PathBuf> {
        self.call(move |st, _| {
            let meta = st.library.meta(doc).ok_or_else(|| not_found("document"))?;
            let path = std::env::temp_dir().join(format!("common-book-print-{doc}.html"));
            st.library
                .write_file(&path, html_page(&meta.title, &text))?;
            Ok(path)
        })
    }

    fn snapshots(&self, doc: DocId) -> Pending<Vec<SnapshotMeta>> {
        self.call(move |st, _| st.library.snapshots(doc))
    }

    fn snapshot_now(&self, doc: DocId, text: String) -> Pending<SnapshotMeta> {
        self.call(move |st, _| st.library.snapshot(doc, text, "manual"))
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
                st.recovery.discard(doc);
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

    // ---- dialogue ----

    fn start_dialogue(&self, s: StartDialogue) -> Pending<DialogueView> {
        self.call(move |st, fx| st.start_dialogue(s, fx))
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

    fn dialogue_control(&self, id: DialogueId, c: DialogueControl) -> Pending<()> {
        self.call(move |st, fx| st.dialogue_control(id, c, fx))
    }

    fn harvest(&self, id: DialogueId) -> Pending<HarvestResult> {
        self.call(move |st, _| st.harvest(id))
    }

    fn save_insights(&self, id: DialogueId, picks: Vec<InsightCandidate>) -> Pending<Vec<EntryId>> {
        self.call(move |st, fx| st.save_insights(id, picks, fx))
    }

    fn critique_passage(
        &self,
        passage: String,
        base_offset: usize,
        focus: Option<CritiqueIssue>,
    ) -> Pending<Vec<CritiqueComment>> {
        // Pure text work: runs without the state lock (a panic here cannot poison it).
        if self.inner.is_stopped() {
            return Pending::ready(Err(CoreError::core_stopped()));
        }
        let r = crate::guard::guarded_call(|| dialogue::critique(&passage, base_offset, focus))
            .unwrap_or_else(|panic| Err(CoreError::internal(panic)));
        self.respond(r)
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

    fn benchmark(&self, model: String) -> Pending<CalibrationResult> {
        self.call(move |st, _| st.benchmark(&model))
    }

    fn machine_facts(&self) -> Pending<MachineFacts> {
        self.call(|st, _| Ok(st.machine.clone()))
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

    fn secrets_status(&self) -> Pending<SecretsStatus> {
        self.call(|st, _| Ok(st.secrets.status()))
    }

    fn update_secrets(&self, p: SecretsPatch) -> Pending<SecretsStatus> {
        self.call(move |st, _| {
            st.secrets.apply(p);
            Ok(st.secrets.status())
        })
    }

    fn download_gutenberg_catalog(&self) -> StreamHandle<PullProgressView> {
        self.stream(|st, tx, fx| st.download_catalog(tx, fx))
    }

    fn retry_ollama(&self) -> Pending<()> {
        self.call(|st, fx| st.retry_ollama(fx))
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
/// `<data>\dict\user.dic`).
fn fake_user_dict() -> PathBuf {
    std::env::temp_dir()
        .join(format!("common-book-fake-{}", std::process::id()))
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
