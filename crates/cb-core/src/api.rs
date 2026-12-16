//! The real `CoreApi` (prototype level): every request runs on the "cb-core" runtime inside `guarded` and resolves a
//! `Pending`. Methods that are not needed for the prototype answer with a clear "not available in prototype" error.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use cb_api::{CoreApi, CoreError, Pending, RecoveryRegistry, StreamHandle};
use cb_dialogue::{DialogueEngine, DialogueError};
use cb_docs::{Library, LibraryNode, RecoveryJournal};
use cb_enrich::Enricher;
use cb_llm::Scheduler;
use cb_ollama::OllamaClient;
use cb_ollama_host::{HostHandle, KillSwitch};
use cb_scholar::ScholarHub;
use cb_semantic::SemanticIndex;
use cb_settings::{AppDirs, SettingsStore};
use cb_store::{CaptureJournal, DraftStore, Store};
use cb_types::{
    Attention, CalibrationResult, Capture, CiteStyle, CiteTargetView, CollectionId, CollectionKind,
    CollectionView, CoreEvent, CritiqueComment, CritiqueIssue, DeleteMode, DialogueControl,
    DialogueId, DialogueQuery, DialogueSummary, DialogueView, DocId, DraftCapture, EntryDetail,
    EntryId, EntryPatch, EntryQuery, EntrySummary, EventSink, ExportFormat, Facets, HarvestResult,
    HeadlinePref, InsertFormat, InsertPayload, InsertTarget, InsightCandidate, JobId,
    LibraryNodeView, LoadedInfo, MachineFacts, ModelRole, ModelStatus, OpenedDoc, Page, Priority,
    PullProgressView, QuestionId, RankedResource, RecentDoc, RecoveryChoice, RecoveryItem,
    RefineStyle, ResourceId, SaveReason, SavedDoc, SearchHit, SearchHitKind, Secrets,
    SecretsPatch, SecretsStatus, Settings, SettingsEdit, ShutdownReport, SnapshotMeta,
    SpellConfig, Stage, StageSet, StartDialogue, Suggestion, SuggestionState, SystemStatus,
    TextAuthor, TurnId, TurnOptions,
};

use crate::adapters::{Hub, Questions};

/// Error title for features the prototype does not offer yet.
const NOT_IN_PROTOTYPE: &str = "Not available in this prototype";

/// Maps any backend error to a user-facing `CoreError` with `title`.
pub(crate) trait Ce<T> {
    fn ce(self, title: &str) -> Result<T, CoreError>;
}

impl<T, E: std::fmt::Display> Ce<T> for Result<T, E> {
    fn ce(self, title: &str) -> Result<T, CoreError> {
        self.map_err(|e| CoreError::new(title, e.to_string(), true))
    }
}

fn dlg<T>(r: Result<T, DialogueError>) -> Result<T, CoreError> {
    r.map_err(|e| match e {
        DialogueError::Busy { .. } => CoreError::busy(),
        other => CoreError::new("Dialogue", other.to_string(), true),
    })
}

fn not_found(what: &str) -> CoreError {
    CoreError::new(format!("{what} not found"), "", false)
}

fn unavailable(what: &str) -> CoreError {
    CoreError::new(NOT_IN_PROTOTYPE, what, false)
}

/// Everything the running core holds.
pub(crate) struct Core {
    pub(crate) rt: tokio::runtime::Handle,
    pub(crate) dirs: AppDirs,
    pub(crate) store: Store,
    pub(crate) events: Arc<Hub>,
    pub(crate) settings_tx: tokio::sync::watch::Sender<Settings>,
    pub(crate) settings_lock: tokio::sync::Mutex<()>,
    pub(crate) settings_store: SettingsStore,
    pub(crate) secrets: Mutex<Secrets>,
    pub(crate) client: OllamaClient,
    pub(crate) host: HostHandle,
    pub(crate) sched: Scheduler,
    pub(crate) semantic: SemanticIndex,
    pub(crate) hub: ScholarHub,
    pub(crate) enricher: Enricher,
    pub(crate) dialogue: DialogueEngine,
    pub(crate) library: Library,
    pub(crate) journal: RecoveryJournal,
    pub(crate) capture_journal: Mutex<CaptureJournal>,
    pub(crate) drafts: DraftStore,
    pub(crate) questions: Arc<Questions>,
    pub(crate) recovery: Arc<dyn RecoveryRegistry>,
    pub(crate) kill: KillSwitch,
    pub(crate) stopped: AtomicBool,
}

impl Core {
    pub(crate) fn settings(&self) -> Settings {
        self.settings_tx.borrow().clone()
    }

    fn emit(&self, e: CoreEvent) {
        self.events.emit(e);
    }

    async fn emit_summary(&self, id: EntryId) {
        if let Ok(Some(s)) = self.store.entries().summary(id).await {
            self.emit(CoreEvent::EntryUpdated(s));
        }
    }

    fn secrets(&self) -> Secrets {
        self.secrets
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    async fn doc_meta(&self, doc: DocId) -> Result<cb_types::DocMeta, CoreError> {
        self.store
            .docs()
            .by_id(doc)
            .await
            .ce("Could not read the document list")?
            .ok_or_else(|| not_found("Document"))
    }

    /// Records path moves in the store and tells the UI, the journal and the recovery registry.
    async fn moved(&self, from: PathBuf, to: PathBuf, trashed: bool) {
        match self.store.docs().move_path(from, to).await {
            Ok(moves) => {
                for (doc, from, to) in moves {
                    self.recovery.moved(doc, to.clone());
                    let _ = self.journal.moved(doc, &to);
                    self.emit(CoreEvent::DocMoved {
                        doc,
                        from,
                        to,
                        trashed,
                    });
                }
            }
            Err(e) => tracing::warn!(%e, "could not record a path move"),
        }
    }
}

/// The scholarly configuration for the given settings and keys.
pub(crate) fn scholar_cfg(s: &Settings, secrets: Secrets) -> cb_scholar::ScholarConfig {
    cb_scholar::ScholarConfig::from_settings(
        &s.network,
        secrets,
        cb_settings::user_agent(),
        cb_scholar::Endpoints::default(),
    )
}

/// A provisional title: the first line, at most 10 words and 80 characters.
pub(crate) fn title_from(text: &str) -> String {
    let line = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    let words: Vec<&str> = line.split_whitespace().take(10).collect();
    let mut t = words.join(" ");
    if t.chars().count() > 80 {
        t = t.chars().take(80).collect();
    }
    t
}

fn word_count(text: &str) -> u32 {
    u32::try_from(text.split_whitespace().count()).unwrap_or(u32::MAX)
}

fn doc_title(p: &Path) -> String {
    p.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn is_markdown(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "md" | "markdown"))
}

fn node_view(n: LibraryNode) -> LibraryNodeView {
    LibraryNodeView {
        path: n.path,
        name: n.name,
        is_dir: n.is_dir,
        words: None,
        cloud_only: n.cloud_only,
        children: n.children.into_iter().map(node_view).collect(),
    }
}

fn secrets_status(s: &Secrets) -> SecretsStatus {
    SecretsStatus {
        openalex: s.openalex_key.is_some(),
        semantic_scholar: s.semantic_scholar_key.is_some(),
        core: s.core_key.is_some(),
    }
}

fn pull_view(status: String, done: bool, error: Option<String>) -> PullProgressView {
    PullProgressView {
        status,
        completed: 0,
        total: 0,
        bytes_per_s: 0.0,
        eta_s: None,
        done,
        error,
    }
}

/// The `CoreApi` implementation handed to the UI.
pub(crate) struct CoreImpl(pub(crate) Arc<Core>);

impl CoreImpl {
    /// Runs `f` on the core runtime inside `guarded`; a panic resolves with an internal error.
    fn go<T, F, Fut>(&self, f: F) -> Pending<T>
    where
        T: Send + 'static,
        F: FnOnce(Arc<Core>) -> Fut,
        Fut: Future<Output = Result<T, CoreError>> + Send + 'static,
    {
        if self.0.stopped.load(Ordering::Acquire) {
            return Pending::ready(Err(CoreError::core_stopped()));
        }
        let (res, pending) = Pending::channel();
        let fut = f(Arc::clone(&self.0));
        self.0.rt.spawn(async move {
            let r = cb_api::guard::guarded(fut)
                .await
                .unwrap_or_else(|m| Err(CoreError::internal(m)));
            res.resolve(r);
        });
        pending
    }

    /// A stream that yields one error item: for features the prototype lacks.
    fn unavailable_stream(what: &str) -> StreamHandle<PullProgressView> {
        let (tx, rx) = async_channel::bounded(1);
        let _ = tx.try_send(pull_view(
            NOT_IN_PROTOTYPE.into(),
            true,
            Some(what.to_owned()),
        ));
        StreamHandle::new(rx, Arc::new(|| {}))
    }
}

impl CoreApi for CoreImpl {
    fn subscribe(&self) -> StreamHandle<CoreEvent> {
        let rx = self.0.events.subscribe();
        StreamHandle::new(rx, Arc::new(|| {}))
    }

    fn recovery(&self) -> Arc<dyn RecoveryRegistry> {
        Arc::clone(&self.0.recovery)
    }

    // ---- capture and entries ----

    fn capture(&self, cap: Capture) -> Pending<EntrySummary> {
        self.go(move |c| async move {
            let kind = cap
                .kind_hint
                .map(|(k, _)| k)
                .unwrap_or_else(|| cb_text::capture::heuristic_kind(&cap.text));
            let title = title_from(&cap.text);
            let seq = c
                .capture_journal
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .append(&cap)
                .ce("Could not save the capture")?;
            let enrich = cap.enrich;
            let s = c
                .store
                .entries()
                .create_from_capture(cap, seq, kind, title)
                .await
                .ce("Could not save the capture")?;
            if let Err(e) = c
                .capture_journal
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .mark_committed(seq)
            {
                tracing::warn!(%e, "capture journal commit mark failed");
            }
            c.emit(CoreEvent::EntryCreated(s.clone()));
            if enrich && c.settings().enrichment.auto_enrich {
                c.enricher.on_captured(s.id, Priority::UserVisible);
            }
            Ok(s)
        })
    }

    fn save_draft(&self, d: Option<DraftCapture>) -> Pending<()> {
        self.go(move |c| async move { c.drafts.save(d.as_ref()).ce("Could not save the draft") })
    }

    fn load_draft(&self) -> Pending<Option<DraftCapture>> {
        self.go(|c| async move { c.drafts.load().ce("Could not read the draft") })
    }

    fn query_entries(&self, q: EntryQuery) -> Pending<Page<EntrySummary>> {
        self.go(move |c| async move {
            c.store
                .entries()
                .query(q)
                .await
                .ce("Could not read entries")
        })
    }

    fn facets(&self, q: EntryQuery) -> Pending<Facets> {
        self.go(move |c| async move {
            c.store
                .entries()
                .facets(q)
                .await
                .ce("Could not read entries")
        })
    }

    fn entry_detail(&self, id: EntryId) -> Pending<Option<EntryDetail>> {
        self.go(move |c| async move {
            c.store
                .entries()
                .detail(id)
                .await
                .ce("Could not read the entry")
        })
    }

    fn mark_seen(&self, id: EntryId) {
        let _ = self.go(move |c| async move {
            c.store
                .entries()
                .touch_seen(id)
                .await
                .ce("Could not update the entry")
        });
    }

    fn edit_original(&self, id: EntryId, text: String) -> Pending<u32> {
        self.go(move |c| async move {
            let v = c
                .store
                .entries()
                .add_original(id, text, TextAuthor::User)
                .await
                .ce("Could not save the edit")?;
            c.emit_summary(id).await;
            if c.settings().enrichment.auto_enrich {
                c.enricher.rerun(
                    id,
                    StageSet(StageSet::ALL.0 & !StageSet::of(Stage::Capture).0),
                    false,
                );
            }
            Ok(v)
        })
    }

    fn set_headline(&self, id: EntryId, pref: HeadlinePref) -> Pending<()> {
        self.go(move |c| async move {
            c.store
                .entries()
                .set_headline(id, pref)
                .await
                .ce("Could not update the entry")?;
            c.emit_summary(id).await;
            Ok(())
        })
    }

    fn refine(&self, id: EntryId, style: RefineStyle) -> Pending<()> {
        self.go(move |c| async move {
            c.enricher.refine(id, style);
            Ok(())
        })
    }

    fn patch_entry(&self, id: EntryId, p: EntryPatch) -> Pending<EntrySummary> {
        self.go(move |c| async move {
            let s = c
                .store
                .entries()
                .patch(id, p)
                .await
                .ce("Could not update the entry")?;
            c.emit(CoreEvent::EntryUpdated(s.clone()));
            Ok(s)
        })
    }

    fn set_resource_state(
        &self,
        entry: EntryId,
        res: ResourceId,
        s: SuggestionState,
    ) -> Pending<()> {
        self.go(move |c| async move {
            c.store
                .resources()
                .set_state(entry, res, s)
                .await
                .ce("Could not update the source")?;
            c.emit_summary(entry).await;
            Ok(())
        })
    }

    fn delete_entry(&self, id: EntryId, mode: DeleteMode) -> Pending<()> {
        self.go(move |c| async move {
            c.enricher.cancel(id);
            c.store
                .entries()
                .delete(id, mode)
                .await
                .ce("Could not delete the entry")?;
            c.emit(CoreEvent::EntryRemoved(id));
            Ok(())
        })
    }

    fn resolve_duplicate(&self, id: EntryId, other: EntryId, merge: bool) -> Pending<()> {
        self.go(move |c| async move {
            if merge {
                c.store
                    .entries()
                    .merge(id, other)
                    .await
                    .ce("Could not merge the entries")?;
                c.emit(CoreEvent::EntryRemoved(other));
                c.emit_summary(id).await;
            }
            // TODO(prototype): remember "not a duplicate" so the pair is not suggested again.
            Ok(())
        })
    }

    fn enrich(&self, id: EntryId, stages: StageSet, force: bool) -> Pending<()> {
        self.go(move |c| async move {
            c.enricher.rerun(id, stages, force);
            Ok(())
        })
    }

    fn cancel_enrich(&self, id: EntryId) -> Pending<()> {
        self.go(move |c| async move {
            c.enricher.cancel(id);
            Ok(())
        })
    }

    fn suggest_for_passage(
        &self,
        _doc: Option<DocId>,
        passage: String,
    ) -> Pending<Vec<Suggestion>> {
        self.go(move |c| async move {
            let hits = c
                .semantic
                .suggest_for_passage(&passage, &[], 8)
                .await
                .ce("Could not find suggestions")?;
            let mut out = Vec::with_capacity(hits.len());
            for (id, score, why) in hits {
                if let Ok(Some(entry)) = c.store.entries().summary(id).await {
                    out.push(Suggestion { entry, score, why });
                }
            }
            Ok(out)
        })
    }

    fn find_sources_for_text(&self, text: String) -> StreamHandle<Vec<RankedResource>> {
        let (tx, rx) = async_channel::unbounded();
        if self.0.stopped.load(Ordering::Acquire) {
            return StreamHandle::new(rx, Arc::new(|| {}));
        }
        let events = self.0.events.subscribe();
        let job = self.0.enricher.find_sources_for_text(text);
        let task = self.0.rt.spawn(async move {
            while let Ok(ev) = events.recv().await {
                if let CoreEvent::TransientSources {
                    job: j,
                    resources,
                    is_final,
                } = ev
                    && j == job
                {
                    if tx.send(resources).await.is_err() || is_final {
                        break;
                    }
                }
            }
        });
        StreamHandle::new(rx, Arc::new(move || task.abort()))
    }

    fn format_insert(
        &self,
        target: InsertTarget,
        format: InsertFormat,
        style: CiteStyle,
    ) -> Pending<InsertPayload> {
        self.go(move |c| async move {
            let _ = style; // TODO(prototype): styled inline citations need BibItems built from the store.
            let mut payload = InsertPayload {
                target: target.clone(),
                format,
                text: String::new(),
                cite_key: None,
                footnote_definition: None,
                warning: None,
            };
            match target {
                InsertTarget::Entry(id) => {
                    let d = c
                        .store
                        .entries()
                        .detail(id)
                        .await
                        .ce("Could not read the entry")?
                        .ok_or_else(|| not_found("Entry"))?;
                    let original = d
                        .originals
                        .iter()
                        .max_by_key(|o| o.version)
                        .map(|o| o.text.clone())
                        .unwrap_or_default();
                    let author = d.summary.author.clone();
                    payload.text = match format {
                        InsertFormat::BlockQuote => {
                            cb_docs::cite::quote_block(&original, author.as_deref())
                        }
                        InsertFormat::InlineQuote => format!("\u{201c}{original}\u{201d}"),
                        InsertFormat::Link | InsertFormat::CitationKey => {
                            format!("[{}](cb://entry/{})", d.summary.title, id.0)
                        }
                        InsertFormat::Footnote => {
                            payload.footnote_definition = Some(original.clone());
                            String::new()
                        }
                        InsertFormat::OwnWords { force_original } => {
                            if force_original || d.summary.kind.is_verbatim() {
                                original
                            } else {
                                d.summary.display_text.clone()
                            }
                        }
                    };
                }
                InsertTarget::Resource { entry, resource } => {
                    let r = c
                        .store
                        .resources()
                        .get(resource)
                        .await
                        .ce("Could not read the source")?
                        .ok_or_else(|| not_found("Source"))?;
                    let key = c.store.resources().cite_key(entry, resource).await.ok();
                    payload.cite_key.clone_from(&key);
                    let link = r.url.clone();
                    payload.text = match (format, key) {
                        (InsertFormat::CitationKey, Some(k)) => format!("[@{k}]"),
                        (InsertFormat::Link, _) if !link.is_empty() => {
                            format!("[{}]({link})", r.title)
                        }
                        _ => r.title.clone(),
                    };
                }
            }
            Ok(payload)
        })
    }

    fn complete_titles(&self, prefix: String, limit: u32) -> Pending<Vec<(EntryId, String)>> {
        self.go(move |c| async move {
            let hits = c
                .store
                .search()
                .everything(prefix, limit.saturating_mul(2))
                .await
                .ce("Search failed")?;
            Ok(hits
                .into_iter()
                .filter_map(|h| match h.kind {
                    SearchHitKind::Entry(id) => Some((id, h.title)),
                    _ => None,
                })
                .take(limit as usize)
                .collect())
        })
    }

    fn resolve_cite_key(&self, key: String) -> Pending<Option<CiteTargetView>> {
        self.go(move |c| async move {
            c.store
                .entries()
                .resolve_cite_key(key)
                .await
                .ce("Could not resolve the citation")
        })
    }

    fn search_everything(&self, q: String, limit: u32) -> Pending<Vec<SearchHit>> {
        self.go(move |c| async move {
            c.store
                .search()
                .everything(q, limit)
                .await
                .ce("Search failed")
        })
    }

    // ---- collections ----

    fn collections(&self) -> Pending<Vec<CollectionView>> {
        self.go(|c| async move {
            c.store
                .collections()
                .list()
                .await
                .ce("Could not read collections")
        })
    }

    fn create_collection(&self, name: String, kind: CollectionKind) -> Pending<CollectionView> {
        self.go(move |c| async move {
            let id = c
                .store
                .collections()
                .create(name, kind)
                .await
                .ce("Could not create the collection")?;
            c.store
                .collections()
                .list()
                .await
                .ce("Could not read collections")?
                .into_iter()
                .find(|v| v.id == id)
                .ok_or_else(|| not_found("Collection"))
        })
    }

    fn rename_collection(&self, cid: CollectionId, name: String) -> Pending<()> {
        self.go(move |c| async move {
            c.store
                .collections()
                .rename(cid, name)
                .await
                .ce("Could not rename the collection")
        })
    }

    fn remove_collection(&self, cid: CollectionId) -> Pending<()> {
        self.go(move |c| async move {
            c.store
                .collections()
                .remove(cid)
                .await
                .ce("Could not remove the collection")
        })
    }

    fn add_to_collection(&self, cid: CollectionId, e: EntryId) -> Pending<()> {
        self.go(move |c| async move {
            c.store
                .collections()
                .add(cid, e)
                .await
                .ce("Could not add to the collection")
        })
    }

    fn remove_from_collection(&self, cid: CollectionId, e: EntryId) -> Pending<()> {
        self.go(move |c| async move {
            c.store
                .collections()
                .remove_entry(cid, e)
                .await
                .ce("Could not remove from the collection")
        })
    }

    fn reorder_collection(
        &self,
        cid: CollectionId,
        e: EntryId,
        after: Option<EntryId>,
    ) -> Pending<()> {
        self.go(move |c| async move {
            c.store
                .collections()
                .reorder(cid, e, after)
                .await
                .ce("Could not reorder the collection")
        })
    }

    // ---- documents and the library ----

    fn library_tree(&self) -> Pending<Vec<LibraryNodeView>> {
        self.go(|c| async move {
            Ok(c
                .library
                .list()
                .ce("Could not read the library")?
                .into_iter()
                .map(node_view)
                .collect())
        })
    }

    fn open_doc(&self, path: PathBuf) -> Pending<OpenedDoc> {
        self.go(move |c| async move { open_doc(&c, path).await })
    }

    fn new_doc(&self, dir: Option<PathBuf>, title: String) -> Pending<OpenedDoc> {
        self.go(move |c| async move {
            let dir = dir.unwrap_or_else(|| c.library.root().to_path_buf());
            let p = c
                .library
                .create(&dir, &title)
                .ce("Could not create the document")?;
            open_doc(&c, p).await
        })
    }

    fn create_folder(&self, parent: PathBuf, name: String) -> Pending<PathBuf> {
        self.go(move |c| async move {
            c.library
                .create_dir(&parent, &name)
                .ce("Could not create the folder")
        })
    }

    fn rename_path(&self, from: PathBuf, to_name: String) -> Pending<PathBuf> {
        self.go(move |c| async move {
            let to = c.library.rename(&from, &to_name).ce("Could not rename")?;
            c.moved(from, to.clone(), false).await;
            Ok(to)
        })
    }

    fn move_path(&self, from: PathBuf, to_dir: PathBuf) -> Pending<PathBuf> {
        self.go(move |c| async move {
            let to = c.library.move_to(&from, &to_dir).ce("Could not move")?;
            c.moved(from, to.clone(), false).await;
            Ok(to)
        })
    }

    fn trash_path(&self, path: PathBuf) -> Pending<PathBuf> {
        self.go(move |c| async move {
            let to = c.library.trash(&path).ce("Could not move to the trash")?;
            c.moved(path, to.clone(), true).await;
            Ok(to)
        })
    }

    fn recent_docs(&self, limit: u32) -> Pending<Vec<RecentDoc>> {
        self.go(move |c| async move {
            Ok(c
                .store
                .docs()
                .recent(limit)
                .await
                .ce("Could not read recent documents")?
                .into_iter()
                .map(|(meta, at)| RecentDoc {
                    exists: meta.path.exists(),
                    meta,
                    last_opened_at: at,
                })
                .collect())
        })
    }

    fn forget_recent(&self, doc: DocId) -> Pending<()> {
        self.go(move |c| async move {
            c.store
                .docs()
                .forget_recent(doc)
                .await
                .ce("Could not update recent documents")
        })
    }

    fn save_doc(&self, doc: DocId, text: String, reason: SaveReason) -> Pending<SavedDoc> {
        self.go(move |c| async move {
            let meta = c.doc_meta(doc).await?;
            save_to(&c, doc, &meta.path, text, reason == SaveReason::Explicit).await
        })
    }

    fn save_doc_as(&self, doc: DocId, text: String, dest: PathBuf) -> Pending<SavedDoc> {
        self.go(move |c| async move {
            let meta = c.doc_meta(doc).await?;
            c.library
                .write_atomic(&dest, &text)
                .ce("Could not save the document")?;
            c.moved(meta.path, dest.clone(), false).await;
            save_to(&c, doc, &dest, text, true).await
        })
    }

    fn check_external_change(&self, _doc: DocId) -> Pending<Option<String>> {
        // TODO(prototype): compare the file with the hash of the last save (cb_docs::external_change).
        Pending::ready(Ok(None))
    }

    fn record_insertion(&self, doc: DocId, payload: InsertPayload) -> Pending<()> {
        self.go(move |c| async move {
            c.store
                .docs()
                .record_citation(doc, payload)
                .await
                .ce("Could not record the insertion")
        })
    }

    fn export_doc(
        &self,
        doc: DocId,
        text: String,
        fmt: ExportFormat,
        dest: PathBuf,
    ) -> Pending<()> {
        self.go(move |c| async move {
            let meta = c.doc_meta(doc).await?;
            let style = c.settings().editor.cite_style;
            // TODO(prototype): the bibliography from the document's citations.
            let bytes: Vec<u8> = match fmt {
                ExportFormat::Markdown => {
                    cb_docs::export::markdown_with_bib(&text, &[], style).into_bytes()
                }
                ExportFormat::Html => {
                    cb_docs::export::html_page(&text, &[], style, &meta.title).into_bytes()
                }
                ExportFormat::Docx => {
                    cb_docs::export::docx(&text, &[], style).ce("Could not export")?
                }
                #[expect(unreachable_patterns, reason = "future formats")]
                _ => return Err(unavailable("this export format")),
            };
            cb_settings::fsx::atomic_write(&dest, &bytes).ce("Could not write the export")
        })
    }

    fn print_doc(&self, doc: DocId, text: String) -> Pending<PathBuf> {
        self.go(move |c| async move {
            let meta = c.doc_meta(doc).await?;
            let style = c.settings().editor.cite_style;
            let html = cb_docs::export::print_html(&text, &[], style, &meta.title);
            let dir = c.dirs.cache.join("print");
            std::fs::create_dir_all(&dir).ce("Could not prepare printing")?;
            let p = dir.join(format!("{}.html", doc.0));
            cb_settings::fsx::atomic_write(&p, html.as_bytes()).ce("Could not prepare printing")?;
            Ok(p)
        })
    }

    fn snapshots(&self, doc: DocId) -> Pending<Vec<SnapshotMeta>> {
        self.go(move |c| async move {
            c.store
                .docs()
                .snapshots(doc)
                .await
                .ce("Could not read versions")
        })
    }

    fn snapshot_now(&self, doc: DocId, text: String) -> Pending<SnapshotMeta> {
        self.go(move |c| async move {
            let id = c
                .store
                .docs()
                .snapshot(doc, text, "manual".into())
                .await
                .ce("Could not save a version")?;
            c.store
                .docs()
                .snapshots(doc)
                .await
                .ce("Could not read versions")?
                .into_iter()
                .find(|s| s.id == id)
                .ok_or_else(|| not_found("Version"))
        })
    }

    fn snapshot_text(&self, doc: DocId, id: i64) -> Pending<String> {
        self.go(move |c| async move {
            c.store
                .docs()
                .snapshot_text(doc, id)
                .await
                .ce("Could not read the version")?
                .ok_or_else(|| not_found("Version"))
        })
    }

    fn recovery_items(&self) -> Pending<Vec<RecoveryItem>> {
        self.go(|c| async move { c.journal.pending().ce("Could not read recovery files") })
    }

    fn resolve_recovery(&self, doc: DocId, choice: RecoveryChoice) -> Pending<Option<String>> {
        self.go(move |c| async move {
            let text = match choice {
                RecoveryChoice::Restore => c.journal.read(doc).ce("Could not read recovery")?,
                RecoveryChoice::Discard => None,
            };
            c.journal.clear(doc).ce("Could not clear recovery")?;
            Ok(text)
        })
    }

    fn spell_config(&self) -> Pending<SpellConfig> {
        self.go(|c| async move {
            Ok(SpellConfig {
                language: c.settings().editor.language,
                dictionary: None,
                user_dict: c.dirs.config.join("user.dic"),
            })
        })
    }

    // ---- dialogue ----

    fn start_dialogue(&self, s: StartDialogue) -> Pending<DialogueView> {
        self.go(move |c| async move { dlg(c.dialogue.start(s).await) })
    }

    fn dialogue(&self, id: DialogueId) -> Pending<DialogueView> {
        self.go(move |c| async move { dlg(c.dialogue.view(id).await) })
    }

    fn list_dialogues(&self, q: DialogueQuery) -> Pending<Page<DialogueSummary>> {
        self.go(move |c| async move {
            c.store
                .dialogues()
                .list(q)
                .await
                .ce("Could not read dialogues")
        })
    }

    fn send_turn(&self, id: DialogueId, text: String, o: TurnOptions) -> Pending<TurnId> {
        self.go(move |c| async move { dlg(c.dialogue.send(id, text, o).await) })
    }

    fn regenerate(&self, id: DialogueId, o: TurnOptions) -> Pending<TurnId> {
        self.go(move |c| async move { dlg(c.dialogue.regenerate(id, o).await) })
    }

    fn edit_and_resend(
        &self,
        id: DialogueId,
        turn: TurnId,
        text: String,
        o: TurnOptions,
    ) -> Pending<TurnId> {
        self.go(move |c| async move { dlg(c.dialogue.edit_and_resend(id, turn, text, o).await) })
    }

    fn continue_reply(&self, id: DialogueId) -> Pending<TurnId> {
        self.go(move |c| async move { dlg(c.dialogue.continue_reply(id).await) })
    }

    fn stop_turn(&self, id: DialogueId) -> Pending<()> {
        self.go(move |c| async move {
            c.dialogue.stop(id);
            Ok(())
        })
    }

    fn dialogue_control(&self, id: DialogueId, ctl: DialogueControl) -> Pending<()> {
        self.go(move |c| async move { dlg(c.dialogue.control(id, ctl).await) })
    }

    fn harvest(&self, id: DialogueId) -> Pending<HarvestResult> {
        self.go(move |c| async move { dlg(c.dialogue.harvest(id).await) })
    }

    fn save_insights(&self, id: DialogueId, picks: Vec<InsightCandidate>) -> Pending<Vec<EntryId>> {
        self.go(move |c| async move {
            let ids = dlg(c.dialogue.save_insights(id, picks).await)?;
            for e in &ids {
                if let Ok(Some(s)) = c.store.entries().summary(*e).await {
                    c.emit(CoreEvent::EntryCreated(s));
                }
            }
            Ok(ids)
        })
    }

    fn critique_passage(
        &self,
        passage: String,
        base_offset: usize,
        focus: Option<CritiqueIssue>,
    ) -> Pending<Vec<CritiqueComment>> {
        self.go(move |c| async move { dlg(c.dialogue.critique(passage, base_offset, focus).await) })
    }

    // ---- questions and retries ----

    fn answer_question(&self, id: QuestionId, choice: String, remember: bool) -> Pending<()> {
        self.go(move |c| async move {
            if c.questions.answer(id, choice, remember) {
                Ok(())
            } else {
                Err(not_found("Question"))
            }
        })
    }

    fn retry(&self, _job: JobId) -> Pending<()> {
        // TODO(prototype): per-job retry (re-run the failed stage from the entry's Retry button instead).
        Pending::ready(Err(unavailable("retrying a job by id")))
    }

    // ---- models and system ----

    fn system_status(&self) -> Pending<SystemStatus> {
        self.go(|c| async move { Ok(system_status(&c)) })
    }

    fn model_inventory(&self) -> Pending<Vec<ModelStatus>> {
        self.go(|c| async move {
            let s = c.settings();
            let role_of = |name: &str| -> Option<ModelRole> {
                if name == s.models.primary.name {
                    Some(ModelRole::Primary)
                } else if name == s.models.fast.name {
                    Some(ModelRole::Fast)
                } else if s.models.embedding.as_ref().is_some_and(|e| e.name == name) {
                    Some(ModelRole::Embedding)
                } else if s.models.deep.as_ref().is_some_and(|d| d.name == name) {
                    Some(ModelRole::Deep)
                } else {
                    None
                }
            };
            let tags = c.client.tags().await.ce("Ollama is not reachable")?;
            let ps = c.client.ps().await.unwrap_or_default();
            Ok(tags
                .into_iter()
                .map(|m| {
                    let loaded = ps.iter().find(|r| r.name == m.name).map(|r| LoadedInfo {
                        size: r.size,
                        size_vram: r.size_vram,
                        vram_ratio: r.vram_ratio(),
                        context_length: r.context_length,
                        ours: c.host.is_ours(&r.name),
                    });
                    ModelStatus {
                        role: role_of(&m.name),
                        installed: true,
                        size: Some(m.size),
                        capabilities: m.capabilities,
                        loaded,
                        name: m.name,
                    }
                })
                .collect())
        })
    }

    fn pull_model(&self, name: String) -> StreamHandle<PullProgressView> {
        use futures::StreamExt;
        let (tx, rx) = async_channel::unbounded();
        let cancel = tokio_util::sync::CancellationToken::new();
        let mut stream = self.0.client.pull(&name, cancel.clone());
        self.0.rt.spawn(async move {
            while let Some(item) = stream.next().await {
                let view = match item {
                    Ok(p) => PullProgressView {
                        status: p.status,
                        completed: p.completed.unwrap_or(0),
                        total: p.total.unwrap_or(0),
                        bytes_per_s: 0.0,
                        eta_s: None,
                        done: false,
                        error: None,
                    },
                    Err(e) => {
                        let _ = tx
                            .send(pull_view("failed".into(), true, Some(e.to_string())))
                            .await;
                        return;
                    }
                };
                if tx.send(view).await.is_err() {
                    return;
                }
            }
            let _ = tx.send(pull_view("success".into(), true, None)).await;
        });
        StreamHandle::new(rx, Arc::new(move || cancel.cancel()))
    }

    fn calibrate(&self) -> Pending<CalibrationResult> {
        self.go(|c| async move {
            let floor = c.settings().models.primary_min_decode_tok_s;
            c.sched
                .calibrate_primary(floor)
                .await
                .ce("Calibration failed")
        })
    }

    fn benchmark(&self, _model: String) -> Pending<CalibrationResult> {
        Pending::ready(Err(unavailable("benchmarking other models")))
    }

    fn machine_facts(&self) -> Pending<MachineFacts> {
        // TODO(prototype): persist calibration and co-residency results.
        Pending::ready(Ok(MachineFacts {
            calibration: None,
            co_residency: None,
        }))
    }

    fn prewarm(&self, role: ModelRole) {
        if !self.0.stopped.load(Ordering::Acquire) {
            let _g = self.0.rt.enter();
            self.0.sched.prewarm(role);
        }
    }

    fn set_attention(&self, a: Attention) {
        let _g = self.0.rt.enter();
        self.0.sched.set_attention(a);
    }

    fn settings(&self) -> Pending<Settings> {
        Pending::ready(Ok(self.0.settings()))
    }

    fn update_settings(&self, edit: SettingsEdit) -> Pending<Arc<Settings>> {
        self.go(move |c| async move {
            let _serial = c.settings_lock.lock().await;
            let cur = c.settings();
            let new = cb_settings::apply_edit(&cur, &edit, &c.dirs).ce("Invalid setting")?;
            c.settings_store
                .save(&new)
                .ce("Could not save settings")?;
            c.settings_tx.send_replace(new.clone());
            c.enricher.pause(new.enrichment.paused);
            c.hub.set_config(scholar_cfg(&new, c.secrets()));
            let (p, policy) = crate::start::profiles_for(&new, &c.host);
            c.sched.update_profiles(p, policy).await;
            let arc = Arc::new(new);
            c.emit(CoreEvent::SettingsChanged(Arc::clone(&arc)));
            Ok(arc)
        })
    }

    fn secrets_status(&self) -> Pending<SecretsStatus> {
        Pending::ready(Ok(secrets_status(&self.0.secrets())))
    }

    fn update_secrets(&self, p: SecretsPatch) -> Pending<SecretsStatus> {
        self.go(move |c| async move {
            let mut s = c.secrets();
            if let Some(v) = p.openalex {
                s.openalex_key = v;
            }
            if let Some(v) = p.semantic_scholar {
                s.semantic_scholar_key = v;
            }
            if let Some(v) = p.core {
                s.core_key = v;
            }
            c.settings_store
                .save_secrets(&s)
                .ce("Could not save the keys")?;
            *c.secrets.lock().unwrap_or_else(PoisonError::into_inner) = s.clone();
            c.hub.set_config(scholar_cfg(&c.settings(), s.clone()));
            Ok(secrets_status(&s))
        })
    }

    fn download_gutenberg_catalog(&self) -> StreamHandle<PullProgressView> {
        // TODO(prototype): the local Gutenberg catalog.
        Self::unavailable_stream("the Project Gutenberg catalog download")
    }

    fn retry_ollama(&self) -> Pending<()> {
        self.go(|c| async move {
            c.host.retry_now().await;
            Ok(())
        })
    }

    // ---- lifecycle ----

    fn shutdown(&self, budget: Duration) -> Pending<ShutdownReport> {
        let p = self.go(move |c| async move { Ok(shutdown(&c, budget).await) });
        self.0.stopped.store(true, Ordering::Release);
        p
    }

    fn emergency_stop(&self) {
        self.0.stopped.store(true, Ordering::Release);
        self.0.host.begin_shutdown();
        self.0.kill.fire();
        self.0.recovery.flush_all_sync();
    }
}

pub(crate) fn system_status(c: &Core) -> SystemStatus {
    let s = c.settings();
    SystemStatus {
        host: c.host.state(),
        lanes: c.sched.status().borrow().lanes.clone(),
        network_enabled: !s.network.offline,
        sources: c.hub.health(),
        dialogue_active: false,
    }
}

async fn open_doc(c: &Core, path: PathBuf) -> Result<OpenedDoc, CoreError> {
    let read = c.library.read(&path).ce("Could not open the document")?;
    let meta = c
        .store
        .docs()
        .upsert(path.clone(), doc_title(&path), word_count(&read.text))
        .await
        .ce("Could not open the document")?;
    let _ = c.store.docs().touch_opened(meta.id).await;
    let recovery = c
        .journal
        .pending()
        .ok()
        .and_then(|v| v.into_iter().find(|r| r.doc == meta.id));
    Ok(OpenedDoc {
        read_only: read
            .lossy
            .then(|| "Some characters could not be read; saving is disabled.".to_owned()),
        markdown: is_markdown(&path),
        text: read.text,
        recovery,
        meta,
    })
}

async fn save_to(
    c: &Core,
    doc: DocId,
    path: &Path,
    text: String,
    snapshot: bool,
) -> Result<SavedDoc, CoreError> {
    c.library
        .write_atomic(path, &text)
        .ce("Could not save the document")?;
    let title = doc_title(path);
    let meta = c
        .store
        .docs()
        .upsert(path.to_path_buf(), title.clone(), word_count(&text))
        .await
        .ce("Could not save the document")?;
    let _ = c.store.docs().index_text(doc, title, text.clone()).await;
    let _ = c.journal.clear(doc);
    let snapshot = snapshot
        && c.store
            .docs()
            .snapshot(doc, text, "save".into())
            .await
            .is_ok();
    Ok(SavedDoc { meta, snapshot })
}

/// Tier 0 quit: pause enrichment, unload only the models we loaded, stop only the server we started, close the DB.
async fn shutdown(c: &Core, budget: Duration) -> ShutdownReport {
    let started = Instant::now();
    c.enricher.pause(true);
    let unload_budget = budget / 2;
    let unloaded = tokio::time::timeout(
        unload_budget,
        c.sched.release_models(Duration::from_millis(1500)),
    )
    .await
    .unwrap_or_default();
    let _ = tokio::time::timeout(Duration::from_millis(500), c.sched.shutdown()).await;
    let remaining = budget.saturating_sub(started.elapsed());
    let mut report = c.host.graceful_shutdown(remaining).await;
    report.unloaded = unloaded;
    if let Err(e) = c.store.close(Duration::from_millis(500)).await {
        tracing::warn!(%e, "database close at quit");
    }
    report.elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    report
}
