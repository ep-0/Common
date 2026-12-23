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
use cb_llm::{LlmError, Scheduler};
use cb_ollama::OllamaClient;
use cb_ollama_host::{HostHandle, KillSwitch};
use cb_scholar::ScholarHub;
use cb_semantic::SemanticIndex;
use cb_settings::{AppDirs, SettingsStore};
use cb_store::{CaptureJournal, DraftStore, Store};
use cb_types::{
    Attention, Bibliography, CalibrationResult, Capture, CiteStyle, CiteTargetView, CollectionId, CollectionKind,
    CollectionView, CoreEvent, CourseId, CourseSummary, CourseView, CritiqueComment, CritiqueIssue, DeleteMode, Depth, DialogueControl,
    DialogueId, DialogueMode, DialogueQuery, DialogueSummary, DialogueView, DocId, DraftCapture, EntryDetail,
    EntryId, EntryKind, EntryPatch, EntryQuery, EntrySummary, EventSink, ExportFormat, Facets, FolderContents, Folio, HarvestResult,
    HeadlinePref, InsertFormat, InsertPayload, InsertTarget, InsightCandidate, JobId,
    LessonDone, LessonPlace, LessonRef, LessonSay, LessonsCheck, LessonsFrom, LibraryNodeView, LoadedInfo, ModelRole, ModelStatus, OpenedDoc, Page, Priority,
    PullProgressView, QuestionId, RankedResource, RecentDoc, RecoveryChoice, RecoveryItem,
    RefineStyle, Resource, ResourceId, SaveReason, SavedDoc, SearchHit, SearchHitKind, Secrets,
    SecretsPatch, SecretsStatus, SessionState, Settings, SettingsEdit, Shelf, ShutdownReport, SnapshotMeta,
    SpellConfig, Stage, StageSet, StartDialogue, StatedSource, Suggestion, SuggestionState, SystemStatus,
    TextAuthor, TrashItem, TrashRef, TrashedDialogue, TurnId, TurnOptions, WorkRef,
};

use crate::adapters::{Hub, Questions};
use crate::{essays, lessons, shelf, trash, versions};

/// Why an essay can only be read.
pub(crate) const LOSSY: &str = "Some characters could not be read; saving is disabled.";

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

pub(crate) fn dlg<T>(r: Result<T, DialogueError>) -> Result<T, CoreError> {
    r.map_err(|e| match e {
        DialogueError::Busy { .. } => CoreError::busy(),
        DialogueError::Llm(LlmError::ContextOverflow { .. }) => CoreError::new(
            "Too long for the AI to take in",
            "Send a shorter message, or start a new dialogue.",
            false,
        ),
        DialogueError::Llm(LlmError::Unavailable(_)) | DialogueError::ModelUnavailable(_) => {
            CoreError::new("The local AI isn't running", "See Local AI in Settings.", true)
        }
        DialogueError::Llm(LlmError::Invalid { .. } | LlmError::Truncated | LlmError::Ollama(_)) => {
            CoreError::new("The AI gave no usable answer", "Try again.", true)
        }
        other => CoreError::new("Dialogue", other.to_string(), true),
    })
}

pub(crate) fn not_found(what: &str) -> CoreError {
    CoreError::new(format!("{what} not found"), "", false)
}

pub(crate) fn unavailable(what: &str) -> CoreError {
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
    /// Held while the note of the day is chosen.
    pub(crate) earlier: tokio::sync::Mutex<()>,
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
    /// The folders essays were left in when they were kept elsewhere from then on (`essays_folder`).
    pub(crate) former: std::sync::OnceLock<Vec<Library>>,
    pub(crate) gone_notes: crate::used::GoneNotes,
    pub(crate) fit: crate::fit::Fit,
    /// Held while an essay's file is written or moved. A save that looked the path up before a rename would otherwise
    /// write the old file again, and the list would have the essay twice.
    pub(crate) doc_files: tokio::sync::Mutex<()>,
    /// Essays are read and written in the order it was asked for.
    pub(crate) essay_line: crate::line::Line,
    /// The essays made by `save_new_doc`, by the id the caller made up.
    pub(crate) new_essays: Mutex<std::collections::HashMap<DocId, DocId>>,
    pub(crate) looking: shelf::Looking,
    /// What the files of the opened essays had in them last.
    pub(crate) known_files: versions::KnownFiles,
    pub(crate) journal: RecoveryJournal,
    pub(crate) capture_journal: Mutex<CaptureJournal>,
    pub(crate) drafts: DraftStore,
    pub(crate) questions: Arc<Questions>,
    pub(crate) recovery: Arc<dyn RecoveryRegistry>,
    pub(crate) kill: KillSwitch,
    pub(crate) stopped: AtomicBool,
    pub(crate) backup: crate::backup::BackupState,
    pub(crate) ai_used: crate::quiet::LastUse,
    pub(crate) lessons: lessons::Lessons,
    /// Held while notes are matched with each other ([`Core::match_notes`]).
    pub(crate) matching: tokio::sync::Mutex<()>,
}

impl Core {
    pub(crate) fn settings(&self) -> Settings {
        self.settings_tx.borrow().clone()
    }

    pub(crate) fn emit(&self, e: CoreEvent) {
        self.events.emit(e);
    }

    /// Finds related notes for those that have none yet. With the small model that matches by meaning, it first reads the
    /// notes it has not seen; if it read any, or one was caught since the others were matched, every note is matched anew:
    /// the new one may be nearer to an old one than those it was matched with. Takes a while; nothing waits for it.
    pub(crate) async fn match_notes(&self) {
        let _one_at_a_time = self.matching.lock().await;
        let (mut read, mut all) = (0, false);
        if let Some(model) = self.settings().models.embedding.map(|e| e.name)
            && self.client.tags().await.is_ok_and(|all| all.iter().any(|m| m.name == model))
        {
            if let Err(e) = self.semantic.validate_dims().await {
                tracing::warn!(%e, "could not check the size of the vectors");
            }
            match self.semantic.backfill(Box::new(|_, _| {})).await {
                Ok(n) => (read, all) = (n, n > 0 || self.store.stages().links_are_behind().await.unwrap_or(false)),
                Err(e) => tracing::warn!(%e, "could not read all notes for matching them by meaning"),
            }
        }
        match self.enricher.relate(all).await {
            Ok(n) if n > 0 => tracing::info!(n, read, "looked for related notes"),
            Ok(_) => {}
            Err(e) => tracing::warn!(%e, "could not look for related notes"),
        }
    }

    pub(crate) async fn emit_summary(&self, id: EntryId) {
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

    pub(crate) async fn doc_meta(&self, doc: DocId) -> Result<cb_types::DocMeta, CoreError> {
        self.store
            .docs()
            .by_id(doc)
            .await
            .ce("Could not read the document list")?
            .ok_or_else(|| not_found("Document"))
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

/// What can be told about a note without the AI: its kind and a first title, and for a quotation who said it and
/// where, which goes into the empty fields of `cap`. The text is left as it is.
pub(crate) fn take_in(cap: &mut Capture) -> (EntryKind, String) {
    let guess = cb_text::capture::heuristic_kind(&cap.text);
    let chosen = cap.kind_hint.map(|(k, _)| k);
    let quotation = cb_text::quotation::read(&cap.text)
        .filter(|q| chosen.map_or(q.whole || guess.is_verbatim(), EntryKind::is_verbatim));
    let Some(q) = quotation else {
        return (chosen.unwrap_or(guess), title_from(cap.text.trim_start().trim_start_matches('\u{201C}')));
    };
    let (source, place) = (q.source(), q.place_or_address());
    if cap.author.is_none() && cap.work.is_none() {
        (cap.author, cap.work, cap.locator) = (q.author, q.work, place);
        if cap.user_source.is_none() {
            cap.user_source = source;
        }
    }
    let kind = chosen.unwrap_or(if guess.is_verbatim() { guess } else { EntryKind::Quote });
    let title = if q.whole || q.address.is_some() { title_from(&cap.text[q.words]) } else { title_from(&cap.text) };
    (kind, title)
}

/// A first title for `text`, and the source that stands in it.
fn read_off(text: &str) -> (String, Option<StatedSource>) {
    let Some(q) = cb_text::quotation::read(text) else { return (title_from(text), None) };
    let place = q.place_or_address();
    let title = if q.whole || q.address.is_some() { title_from(&text[q.words]) } else { title_from(text) };
    (title, Some(StatedSource { author: q.author, work: q.work, place }))
}

#[cfg(test)]
mod take_in_tests {
    use super::*;

    #[test]
    fn the_source_of_a_quotation_is_filled_in_and_nothing_they_gave_is_changed() {
        let note = |text: &str| Capture {
            id: EntryId::new(),
            text: text.into(),
            origin: cb_types::EntryOrigin::QuickCapture,
            kind_hint: None,
            author: None,
            work: None,
            locator: None,
            user_source: None,
            tags: vec![],
            private: false,
            enrich: true,
            context: None,
        };
        let text = "We suffer more often in imagination than in reality.\n\u{2014} Seneca, *Letters*, 13";
        let mut cap = note(text);
        let (kind, title) = take_in(&mut cap);
        assert_eq!((kind, cap.text.as_str()), (EntryKind::Quote, text));
        assert_eq!(title, "We suffer more often in imagination than in reality.");
        let source = (cap.author.as_deref(), cap.work.as_deref(), cap.locator.as_deref());
        assert_eq!(source, (Some("Seneca"), Some("Letters"), Some("13")));

        let mut cap = note(text);
        cap.author = Some("Lucilius".into());
        take_in(&mut cap);
        assert_eq!((cap.author.as_deref(), cap.work), (Some("Lucilius"), None));

        // A passage from a web page, with a thought below it.
        let page = "https://plato.stanford.edu/entries/identity-personal/";
        let mut cap = note(&format!("\u{201C}What does it take to persist?\u{201D}\n\u{2014} Personal Identity, {page}\n\nOr nothing?"));
        cap.kind_hint = Some((EntryKind::Excerpt, cb_types::Provenance::Heuristic));
        assert_eq!(take_in(&mut cap), (EntryKind::Excerpt, "What does it take to persist?".into()));
        assert_eq!((cap.author, cap.work.as_deref()), (None, Some("Personal Identity")));
        assert_eq!(cap.locator.as_deref(), Some(page), "or the address would go when the note is edited");
        assert_eq!(cap.user_source, Some(format!("Personal Identity, {page}")));

        let mut cap = note("Identity is not what matters in survival (Parfit, Reasons and Persons)");
        assert!(!take_in(&mut cap).0.is_verbatim());
        assert_eq!(cap.author, None);
    }
}

pub(crate) fn word_count(text: &str) -> u32 {
    u32::try_from(text.split_whitespace().count()).unwrap_or(u32::MAX)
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

    /// The same for work that ends when nobody waits for it any more: the model is let go at once.
    fn go_while_wanted<T, F, Fut>(&self, f: F) -> Pending<T>
    where
        T: Send + 'static,
        F: FnOnce(Arc<Core>) -> Fut,
        Fut: Future<Output = Result<T, CoreError>> + Send + 'static,
    {
        if self.0.stopped.load(Ordering::Acquire) {
            return Pending::ready(Err(CoreError::core_stopped()));
        }
        let (mut res, pending) = Pending::channel();
        let fut = f(Arc::clone(&self.0));
        self.0.rt.spawn(async move {
            let r = tokio::select! {
                r = cb_api::guard::guarded(fut) => r.unwrap_or_else(|m| Err(CoreError::internal(m))),
                () = res.canceled() => return,
            };
            res.resolve(r);
        });
        pending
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

    fn capture(&self, mut cap: Capture) -> Pending<EntrySummary> {
        self.go(move |c| async move {
            let (kind, title) = take_in(&mut cap);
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
            let detail = c.store.entries().detail(id).await.ce("Could not read the entry")?;
            Ok(match detail {
                Some(d) => Some(crate::used::without_deleted(&c, d).await),
                None => None,
            })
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
            let before = c.store.entries().detail(id).await.ce("Could not read the entry")?;
            let (title, source) = read_off(&text);
            let v = c
                .store
                .entries()
                .add_original(id, text, TextAuthor::User)
                .await
                .ce("Could not save the edit")?;
            // A source that was read off the old text follows the new one; what the person gave by hand stays, also when
            // it is written at this moment, so the store compares the two.
            let read_before = before.and_then(|d| read_off(&d.originals.iter().max_by_key(|o| o.version)?.text).1);
            let source = read_before.zip(source).filter(|(old, now)| old != now);
            if let Err(e) = c.store.entries().follow_text(id, title, source).await {
                tracing::warn!(error = %e, "the title and the source of an edited note are the old ones");
            }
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
            // Asked for, so it is to be seen: an edited note shows the person's own words until then.
            c.store
                .entries()
                .set_headline(id, HeadlinePref::Auto)
                .await
                .ce("Could not update the entry")?;
            c.enricher.refine(id, style);
            Ok(())
        })
    }

    fn patch_entry(&self, id: EntryId, p: EntryPatch) -> Pending<EntrySummary> {
        self.go(move |c| async move {
            let private = p.private;
            let s = c
                .store
                .entries()
                .patch(id, p)
                .await
                .ce("Could not update the entry")?;
            c.emit(CoreEvent::EntryUpdated(s.clone()));
            match private {
                Some(true) => {
                    // A search that is under way began before the note was private. The rest of the work goes on.
                    c.enricher.cancel(id);
                    if c.settings().enrichment.auto_enrich {
                        c.enricher.rerun(id, StageSet(StageSet::ALL.0 & !StageSet::of(Stage::Capture).0), false);
                    }
                }
                Some(false) => {
                    c.enricher.rerun(id, StageSet::of(Stage::Retrieve).union(StageSet::of(Stage::Rank)), true);
                }
                None => {}
            }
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
            match mode {
                DeleteMode::Restore => {
                    c.emit_summary(id).await;
                    c.emit(CoreEvent::EntryRestored(id));
                }
                DeleteMode::Archive | DeleteMode::SoftDelete => c.emit(CoreEvent::EntryRemoved(id)),
            }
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

    fn written_before(&self, doc: Option<DocId>, passage: String) -> Pending<Vec<cb_types::EarlierPassage>> {
        self.go(move |c| async move { crate::written::before(&c, doc, &passage).await })
    }

    fn gathered(&self, question: EntryId) -> Pending<Vec<EntrySummary>> {
        self.go(move |c| async move { crate::gather::known(&c, question).await })
    }

    fn gather_for(&self, question: EntryId) -> Pending<Vec<EntrySummary>> {
        self.go_while_wanted(move |c| async move { crate::gather::look(&c, question).await })
    }

    fn leave_out(&self, question: EntryId, entry: EntryId, out: bool) -> Pending<()> {
        self.go(move |c| async move { crate::gather::leave_out(&c, question, entry, out).await })
    }

    fn put_to(&self, question: EntryId, entry: EntryId) -> Pending<()> {
        self.go(move |c| async move { crate::gather::put_to(&c, question, entry).await })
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
                    reached,
                } = ev
                    && j == job
                {
                    if !reached {
                        break; // Ending without a list is how a failed search is told (see `CoreApi`).
                    }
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
                    // The words without the source that was typed after them, which is set apart here.
                    let quotation = cb_text::quotation::read(&original).filter(|q| q.whole);
                    let quoted = cb_docs::cite::quote_text(&d);
                    let (words, source) = match &quotation {
                        // An author they corrected since counts more than the one in the text.
                        Some(q) if author.is_none() || author == q.author => {
                            (&original[q.words.clone()], q.source_markdown())
                        }
                        Some(q) => (&original[q.words.clone()], author),
                        // Nothing the person wrote above or below a quotation is part of it.
                        None if d.summary.kind.is_verbatim() => (quoted.as_str(), author),
                        None => (original.as_str(), author),
                    };
                    payload.text = match format {
                        InsertFormat::BlockQuote => {
                            cb_docs::cite::quote_block(words, source.as_deref())
                        }
                        InsertFormat::InlineQuote => match source.filter(|_| quotation.is_some()) {
                            Some(s) => format!("\u{201c}{words}\u{201d} ({s})"),
                            None => format!("\u{201c}{words}\u{201d}"),
                        },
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

    fn insert_cited(&self, target: InsertTarget, format: InsertFormat, before: Vec<String>) -> Pending<InsertPayload> {
        self.go(move |c| async move {
            if let Some(cited) = crate::citing::payload(&c, target, format, &before).await? {
                return Ok(cited);
            }
            let style = c.settings().editor.cite_style;
            CoreImpl(c).format_insert(target, format, style).await
        })
    }

    fn cite_reading(&self, reading: Resource, before: Vec<String>) -> Pending<String> {
        self.go(move |c| async move { crate::citing::reading(&c, reading, &before).await })
    }

    fn bibliography(&self, doc: DocId, text: String) -> Pending<Bibliography> {
        self.go(move |c| async move { crate::citing::bibliography(&c, doc, &text).await })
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
            let mut hits = c.store.search().everything(q, limit).await.ce("Search failed")?;
            let mut deleted = Vec::new();
            for hit in &hits {
                if let SearchHitKind::Doc(d) = hit.kind
                    && c.doc_meta(d).await.is_ok_and(|m| c.library_of(&m.path).in_trash(&m.path))
                {
                    deleted.push(d);
                }
            }
            hits.retain(|h| !matches!(h.kind, SearchHitKind::Doc(d) if deleted.contains(&d)));
            Ok(hits)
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
                .ce("Could not add to the collection")?;
            c.emit_summary(e).await;
            Ok(())
        })
    }

    fn remove_from_collection(&self, cid: CollectionId, e: EntryId) -> Pending<()> {
        self.go(move |c| async move {
            c.store
                .collections()
                .remove_entry(cid, e)
                .await
                .ce("Could not remove from the collection")?;
            c.emit_summary(e).await;
            Ok(())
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

    fn folio(&self, doc: DocId) -> Pending<Folio> {
        self.go(move |c| async move {
            c.store.collections().folio(doc).await.ce("Could not read the notes set aside")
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
        let mut turn = self.0.essay_line.join();
        self.go(move |c| async move {
            turn.come().await;
            let _files = c.doc_files.lock().await;
            let is_new = matches!(c.store.docs().by_path(path.clone()).await, Ok(None));
            let opened = open_doc(&c, path, None).await?;
            if is_new && cb_types::title::is_untitled(&opened.meta.title) {
                essays::not_ours(&c, opened.meta.id).await;
            }
            Ok(opened)
        })
    }

    fn open_essay(&self, doc: DocId) -> Pending<OpenedDoc> {
        let mut turn = self.0.essay_line.join();
        self.go(move |c| async move {
            turn.come().await;
            let _files = c.doc_files.lock().await;
            let path = essays::found(&c, doc).await?.path;
            versions::forget(&c, doc);
            open_doc(&c, path, None).await
        })
    }

    fn new_doc(&self, dir: Option<PathBuf>, title: String) -> Pending<OpenedDoc> {
        let mut turn = self.0.essay_line.join();
        self.go(move |c| async move {
            turn.come().await;
            let _files = c.doc_files.lock().await;
            let dir = dir.unwrap_or_else(|| c.library.root().to_path_buf());
            let p = c
                .library
                .create(&dir, &title)
                .ce("Could not create the document")?;
            essays::make_room(&c, &p).await;
            open_doc(&c, p, Some(title)).await
        })
    }

    fn shelf(&self) -> Pending<Shelf> {
        self.go(move |c| async move { shelf::look(&c).await })
    }

    fn draft_in(&self, draft: DocId, dir: PathBuf) -> Pending<()> {
        // Asked for right before the first save, or before the folder gets another name.
        let mut turn = self.0.essay_line.join();
        self.go(move |c| async move {
            turn.come().await;
            shelf::draft_in(&c, draft, dir);
            Ok(())
        })
    }

    fn folder_contents(&self, dir: PathBuf) -> Pending<FolderContents> {
        self.go(move |c| async move { shelf::contents(&c, dir).await })
    }

    fn create_folder(&self, parent: PathBuf, name: String) -> Pending<PathBuf> {
        let mut turn = self.0.essay_line.join();
        self.go(move |c| async move {
            turn.come().await;
            let _files = c.doc_files.lock().await;
            shelf::make_folder(&c, &parent, &name)
        })
    }

    fn rename_path(&self, from: PathBuf, to_name: String) -> Pending<PathBuf> {
        let mut turn = self.0.essay_line.join();
        self.go(move |c| async move {
            turn.come().await;
            let _files = c.doc_files.lock().await;
            shelf::rename(&c, from, &to_name).await
        })
    }

    fn move_path(&self, from: PathBuf, to_dir: PathBuf) -> Pending<PathBuf> {
        let mut turn = self.0.essay_line.join();
        self.go(move |c| async move {
            turn.come().await;
            let _files = c.doc_files.lock().await;
            shelf::move_to(&c, from, &to_dir).await
        })
    }

    fn trash_path(&self, path: PathBuf) -> Pending<PathBuf> {
        let mut turn = self.0.essay_line.join();
        self.go(move |c| async move {
            turn.come().await;
            let _files = c.doc_files.lock().await;
            trash::throw_away(&c, path).await
        })
    }

    fn recent_docs(&self, limit: u32) -> Pending<Vec<RecentDoc>> {
        self.go(move |c| async move {
            // What is in the trash is not listed, and does not count towards the limit.
            let (fetch, keep) = match limit {
                0 => (0, usize::MAX),
                n => (u32::MAX, usize::try_from(n).unwrap_or(usize::MAX)),
            };
            Ok(c
                .store
                .docs()
                .recent(fetch)
                .await
                .ce("Could not read recent documents")?
                .into_iter()
                .filter(|(meta, _)| !c.library_of(&meta.path).in_trash(&meta.path))
                .take(keep)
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
        let mut turn = self.0.essay_line.join();
        self.go(move |c| async move {
            turn.come().await;
            let _files = c.doc_files.lock().await;
            essays::save(&c, doc, text, reason).await
        })
    }

    fn save_new_doc(&self, draft: DocId, text: String, reason: SaveReason) -> Pending<SavedDoc> {
        let mut turn = self.0.essay_line.join();
        self.go(move |c| async move {
            turn.come().await;
            let _files = c.doc_files.lock().await;
            essays::save_new(&c, draft, text, reason).await
        })
    }

    fn name_after_text(&self, doc: DocId, title: String) -> Pending<()> {
        let mut turn = self.0.essay_line.join();
        self.go(move |c| async move {
            turn.come().await;
            let _files = c.doc_files.lock().await;
            essays::name_after_text(&c, doc, &title).await
        })
    }

    fn close_doc(&self, doc: DocId, unsaved: Option<String>, title: Option<String>) -> Pending<()> {
        let mut turn = self.0.essay_line.join();
        self.go(move |c| async move {
            turn.come().await;
            let _files = c.doc_files.lock().await;
            essays::close(&c, doc, unsaved, title).await
        })
    }

    fn save_doc_as(&self, doc: DocId, text: String, dest: PathBuf) -> Pending<SavedDoc> {
        let mut turn = self.0.essay_line.join();
        self.go(move |c| async move {
            turn.come().await;
            let _files = c.doc_files.lock().await;
            let meta = c.doc_meta(doc).await?;
            c.library
                .write_atomic(&dest, &text)
                .ce("Could not save the document")?;
            essays::record(&c, meta.path, dest.clone(), None, false).await;
            let title = essays::title_at(&dest, Some(&meta.title));
            save_to(&c, doc, &dest, title, text, SaveReason::Explicit).await
        })
    }

    fn text_in_file(&self, doc: DocId) -> Pending<cb_types::FileText> {
        let mut turn = self.0.essay_line.join();
        self.go(move |c| async move {
            turn.come().await;
            let _files = c.doc_files.lock().await;
            versions::text_in_file(&c, doc).await
        })
    }

    fn took_text(&self, doc: DocId, text: String, before: String) -> Pending<()> {
        let mut turn = self.0.essay_line.join();
        self.go(move |c| async move {
            turn.come().await;
            let _files = c.doc_files.lock().await;
            versions::took(&c, doc, text, before).await
        })
    }

    fn record_insertion(&self, doc: DocId, payload: InsertPayload) -> Pending<()> {
        self.go(move |c| async move {
            let (InsertTarget::Entry(entry) | InsertTarget::Resource { entry, .. }) = payload.target;
            c.store
                .docs()
                .record_citation(doc, payload)
                .await
                .ce("Could not record the insertion")?;
            c.emit_summary(entry).await;
            Ok(())
        })
    }

    fn export_doc(
        &self,
        doc: DocId,
        text: String,
        fmt: ExportFormat,
        dest: PathBuf,
    ) -> Pending<PathBuf> {
        self.go(move |c| async move { crate::export::export(&c, doc, &text, fmt, dest).await })
    }

    fn print_doc(&self, doc: DocId, text: String) -> Pending<PathBuf> {
        self.go(move |c| async move { crate::export::print(&c, doc, &text).await })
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
            versions::keep(&c, doc, text, cb_types::kept::MANUAL).await?;
            // Its text is that of the last one, whether it was added now or there already.
            let all = c.store.docs().snapshots(doc).await.ce("Could not read versions")?;
            all.into_iter().next().ok_or_else(|| not_found("Version"))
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
        let mut turn = self.0.essay_line.join();
        self.go(move |c| async move {
            turn.come().await;
            let _files = c.doc_files.lock().await;
            versions::resolve(&c, doc, choice).await
        })
    }

    fn put_aside(&self, doc: DocId, text: String) -> Pending<cb_types::Cutting> {
        self.go(move |c| async move { c.store.docs().put_aside(doc, text).await.ce("Could not put it aside") })
    }

    fn cuttings(&self, doc: DocId) -> Pending<Vec<cb_types::Cutting>> {
        self.go(move |c| async move { c.store.docs().cuttings(doc).await.ce("Could not read what is put aside") })
    }

    fn delete_cutting(&self, id: cb_types::CuttingId) -> Pending<()> {
        self.go(move |c| async move { c.store.docs().mark_cutting(id, true).await.ce("Could not delete it") })
    }

    fn restore_cutting(&self, id: cb_types::CuttingId) -> Pending<()> {
        self.go(move |c| async move { c.store.docs().mark_cutting(id, false).await.ce("Could not bring it back") })
    }

    fn beside(&self, doc: DocId) -> Pending<Vec<cb_types::Beside>> {
        self.go(move |c| async move { c.store.docs().beside(doc).await.ce("Could not read the remarks") })
    }

    fn keep_beside(&self, it: cb_types::Beside) -> Pending<()> {
        // In its turn, as `set_where_stopped`.
        let mut turn = self.0.essay_line.join();
        self.go(move |c| async move {
            turn.come().await;
            let doc = it.doc;
            c.store.docs().keep_beside(it).await.ce("Could not keep it")?;
            c.emit(CoreEvent::BesideChanged(doc));
            Ok(())
        })
    }

    fn delete_beside(&self, id: cb_types::BesideId) -> Pending<()> {
        // Not before it is kept.
        let mut turn = self.0.essay_line.join();
        self.go(move |c| async move {
            turn.come().await;
            let doc = c.store.docs().mark_beside(id, true).await.ce("Could not delete it")?;
            c.emit(CoreEvent::BesideChanged(doc));
            Ok(())
        })
    }

    fn restore_beside(&self, id: cb_types::BesideId) -> Pending<()> {
        let mut turn = self.0.essay_line.join();
        self.go(move |c| async move {
            turn.come().await;
            let doc = c.store.docs().mark_beside(id, false).await.ce("Could not bring it back")?;
            c.emit(CoreEvent::BesideChanged(doc));
            Ok(())
        })
    }

    fn where_stopped(&self, doc: DocId) -> Pending<Option<String>> {
        self.go(move |c| async move { c.store.docs().where_stopped(doc).await.ce("Could not read the note") })
    }

    fn set_where_stopped(&self, doc: DocId, note: Option<String>) -> Pending<()> {
        // In its turn: an essay that is closed next is not blank if it has such a note.
        let mut turn = self.0.essay_line.join();
        self.go(move |c| async move {
            turn.come().await;
            c.store.docs().set_where_stopped(doc, note).await.ce("Could not keep the note")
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

    fn ignored_words(&self, doc: DocId) -> Pending<Vec<String>> {
        self.go(move |c| async move { essays::ignored_words(&c, doc).await })
    }

    fn ignore_word(&self, doc: DocId, word: String) -> Pending<()> {
        self.go(move |c| async move { essays::ignore_word(&c, doc, word).await })
    }

    fn session(&self) -> Pending<SessionState> {
        self.go(|c| async move { Ok(crate::sessions::last(&c).await) })
    }

    fn save_session(&self, session: SessionState) -> Pending<()> {
        // After the essays asked for before: one that got its file only now has an id to remember it by.
        let mut turn = self.0.essay_line.join();
        self.go(move |c| async move {
            turn.come().await;
            crate::sessions::save(&c, session)
        })
    }

    // ---- dialogue ----

    fn start_dialogue(&self, s: StartDialogue) -> Pending<DialogueView> {
        self.go(move |c| async move { dlg(c.dialogue.start(s).await) })
    }

    fn discuss_point(&self, s: StartDialogue, point: String) -> Pending<DialogueView> {
        self.go(move |c| async move { dlg(c.dialogue.start_from_point(s, point).await) })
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

    fn hurry_turn(&self, id: DialogueId) -> Pending<()> {
        self.go(move |c| async move {
            c.dialogue.hurry(id);
            Ok(())
        })
    }

    fn expected_times(&self) -> Pending<Vec<(Depth, u32)>> {
        self.go(move |c| async move { Ok(c.dialogue.expected_times().await) })
    }

    fn dialogue_control(&self, id: DialogueId, ctl: DialogueControl) -> Pending<()> {
        self.go(move |c| async move { dlg(c.dialogue.control(id, ctl).await) })
    }

    fn open_in_mode(&self, id: DialogueId, mode: DialogueMode, o: TurnOptions) -> Pending<DialogueView> {
        self.go(move |c| async move { dlg(c.dialogue.open_in_mode(id, mode, o).await) })
    }

    fn delete_dialogue(&self, id: DialogueId) -> Pending<()> {
        self.go(move |c| async move { dlg(c.dialogue.delete(id).await) })
    }

    fn restore_dialogue(&self, id: DialogueId) -> Pending<()> {
        self.go(move |c| async move { dlg(c.dialogue.restore(id).await) })
    }

    fn deleted_dialogues(&self) -> Pending<Vec<TrashedDialogue>> {
        self.go(move |c| async move { c.store.dialogues().trashed().await.ce("Could not read the trash") })
    }

    fn trash(&self) -> Pending<Vec<TrashItem>> {
        self.go(move |c| async move { trash::list(&c).await })
    }

    fn restore_from_trash(&self, what: TrashRef) -> Pending<()> {
        let mut turn = self.0.essay_line.join();
        self.go(move |c| async move {
            turn.come().await;
            trash::restore(&c, what).await
        })
    }

    fn delete_for_good(&self, what: Vec<TrashRef>) -> Pending<u32> {
        // The last words of an essay that was closed are in its file by then.
        let mut turn = self.0.essay_line.join();
        self.go(move |c| async move {
            turn.come().await;
            trash::delete_for_good(&c, what).await
        })
    }

    fn reading_list(&self) -> Pending<Vec<cb_types::ReadingItem>> {
        self.go(move |c| async move { c.store.reading_list().all().await.ce("Could not read the reading list") })
    }

    fn put_on_reading_list(&self, item: cb_types::ReadingItem) -> Pending<ResourceId> {
        self.go(move |c| async move {
            let id = c.store.reading_list().put(item).await.ce("Could not change the reading list")?;
            c.emit(CoreEvent::ReadingListChanged);
            Ok(id)
        })
    }

    fn remove_from_reading_list(&self, id: ResourceId) -> Pending<()> {
        self.go(move |c| async move {
            c.store.reading_list().remove(id).await.ce("Could not change the reading list")?;
            c.emit(CoreEvent::ReadingListChanged);
            Ok(())
        })
    }

    fn earlier_note(&self, another: bool) -> Pending<Option<cb_types::EarlierNote>> {
        self.go(move |c| async move { crate::earlier::note(&c, another).await })
    }

    fn hide_earlier_note(&self) -> Pending<()> {
        self.go(move |c| async move { crate::earlier::hide(&c).await })
    }

    fn harvest(&self, id: DialogueId, job: JobId) -> Pending<HarvestResult> {
        self.go_while_wanted(move |c| async move {
            let mut found = dlg(c.dialogue.harvest(id, job).await)?;
            // What was kept is not offered again.
            let kept = c.store.entries().texts_kept_of(id).await.ce("Could not read the notes of this dialogue")?;
            found.insights.retain(|p| !p.is_among(&kept));
            Ok(found)
        })
    }

    fn save_insights(&self, id: DialogueId, picks: Vec<InsightCandidate>) -> Pending<Vec<EntryId>> {
        self.go(move |c| async move {
            let ids = dlg(c.dialogue.save_insights(id, picks).await)?;
            for e in &ids {
                if let Ok(Some(s)) = c.store.entries().summary(*e).await {
                    c.emit(CoreEvent::EntryCreated(s));
                }
                // So it is found by what it means, too. Nothing about it goes online.
                c.enricher.rerun(*e, StageSet::of(Stage::Embed).union(StageSet::of(Stage::Link)), false);
            }
            Ok(ids)
        })
    }

    fn critique_passage(
        &self,
        passage: String,
        base_offset: usize,
        focus: Option<CritiqueIssue>,
        job: JobId,
    ) -> Pending<Vec<CritiqueComment>> {
        self.go_while_wanted(move |c| async move {
            dlg(c.dialogue.critique(passage, base_offset, focus, job).await)
        })
    }

    // ---- books ----

    fn open_book(&self, path: PathBuf) -> Pending<cb_types::BookFile> {
        self.go(move |c| async move { c.store.books().open(path).await.ce("Could not open the book") })
    }

    fn books(&self) -> Pending<Vec<cb_types::BookFile>> {
        self.go(move |c| async move { c.store.books().all().await.ce("Could not read the books") })
    }

    fn book(&self, id: cb_types::BookId) -> Pending<cb_types::BookFile> {
        self.go(move |c| async move { c.store.books().one(id).await.ce("Could not open the book") })
    }

    fn find_book(&self, id: cb_types::BookId, path: PathBuf) -> Pending<cb_types::BookFile> {
        self.go(move |c| async move { c.store.books().found(id, path).await.ce("Could not open the book") })
    }

    fn name_book(&self, id: cb_types::BookId, title: Option<String>, author: Option<String>) -> Pending<()> {
        self.go(move |c| async move {
            c.store.books().name(id, title, author).await.ce("Could not keep the title")?;
            crate::citing::book_named(&c, id).await
        })
    }

    fn leave_book(&self, id: cb_types::BookId, page: u32, place: f32, zoom: f32) -> Pending<()> {
        self.go(move |c| async move { c.store.books().leave(id, page, place, zoom).await.ce("Could not keep the page") })
    }

    fn book_marks(&self, id: cb_types::BookId) -> Pending<Vec<cb_types::BookMark>> {
        self.go(move |c| async move { c.store.books().marks(id).await.ce("Could not read the marks") })
    }

    fn keep_book_mark(&self, mark: cb_types::BookMark) -> Pending<()> {
        self.go(move |c| async move { c.store.books().keep_mark(mark).await.ce("Could not keep the mark") })
    }

    fn delete_book_mark(&self, id: cb_types::BookMarkId) -> Pending<()> {
        self.go(move |c| async move { c.store.books().delete_mark(id, true).await.ce("Could not remove the mark") })
    }

    fn restore_book_mark(&self, id: cb_types::BookMarkId) -> Pending<()> {
        self.go(move |c| async move { c.store.books().delete_mark(id, false).await.ce("Could not bring it back") })
    }

    fn cite_book(&self, id: cb_types::BookId, place: String, before: Vec<String>) -> Pending<String> {
        self.go(move |c| async move { crate::citing::book(&c, id, &place, &before).await })
    }

    fn cited_book(&self, key: String) -> Pending<Option<cb_types::BookId>> {
        self.go(move |c| async move { crate::citing::cited_book(&c, &key).await })
    }

    // ---- lessons ----

    fn courses(&self) -> Pending<Vec<CourseSummary>> {
        self.go(move |c| async move { lessons::all(&c).await })
    }

    fn course(&self, id: CourseId) -> Pending<CourseView> {
        self.go(move |c| async move { lessons::one(&c, id).await })
    }

    fn check_lessons(&self, from: LessonsFrom) -> Pending<LessonsCheck> {
        self.go(move |c| async move { lessons::check(&c, from).await })
    }

    fn add_lessons(&self, text: String, update: Option<CourseId>) -> Pending<CourseId> {
        self.go(move |c| async move { lessons::add(&c, text, update).await })
    }

    fn lessons_before(&self, id: CourseId) -> Pending<()> {
        self.go(move |c| async move { lessons::before(&c, id).await })
    }

    fn save_lessons_copy(&self, id: CourseId, dest: PathBuf) -> Pending<()> {
        self.go(move |c| async move { lessons::save_copy(&c, id, dest).await })
    }

    fn remove_lessons(&self, id: CourseId) -> Pending<()> {
        self.go(move |c| async move { lessons::remove(&c, id).await })
    }

    fn leave_off(&self, at: LessonRef) -> Pending<()> {
        self.go(move |c| async move { lessons::leave_off(&c, at).await })
    }

    fn discuss_idea(&self, at: LessonRef, again: bool) -> Pending<DialogueView> {
        self.go(move |c| async move { lessons::discuss(&c, at, again).await })
    }

    fn lesson_say(&self, id: DialogueId, say: LessonSay) -> Pending<DialogueView> {
        self.go(move |c| async move { lessons::say(&c, id, say).await })
    }

    fn begin_lesson_essay(&self, at: LessonRef, title: String) -> Pending<DocId> {
        let mut turn = self.0.essay_line.join();
        self.go(move |c| async move {
            turn.come().await;
            lessons::begin_essay(&c, at, title).await
        })
    }

    fn begin_lesson_notes(&self, at: LessonRef) -> Pending<DocId> {
        let mut turn = self.0.essay_line.join();
        self.go(move |c| async move {
            turn.come().await;
            lessons::begin_notes(&c, at).await
        })
    }

    fn mark_lesson_step(&self, id: CourseId, what: LessonDone, done: bool) -> Pending<()> {
        self.go(move |c| async move { lessons::mark(&c, id, what, done).await })
    }

    fn lesson_of(&self, what: WorkRef) -> Pending<Option<LessonPlace>> {
        self.go(move |c| async move { lessons::place_of(&c, what).await })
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
            let s = c.fit.fitted(&c.settings());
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
        let settings = self.0.settings();
        if settings.network.offline {
            let why = "Offline mode is on. Turn it off in Settings to get this.";
            let _ = tx.try_send(pull_view("offline".into(), true, Some(why.into())));
            return StreamHandle::new(rx, Arc::new(|| {}));
        }
        let matches_notes = settings.models.embedding.is_some_and(|e| e.name == name);
        let core = Arc::clone(&self.0);
        let cancel = tokio_util::sync::CancellationToken::new();
        if self.0.settings().network.offline {
            let why = "Offline mode is on. Turn it off in Settings to download models.";
            let _ = tx.try_send(pull_view("failed".into(), true, Some(why.into())));
            return StreamHandle::new(rx, Arc::new(|| {}));
        }
        let c = Arc::clone(&self.0);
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
            // Used from now on.
            crate::fit::look(&c).await;
            let _ = tx.send(pull_view("success".into(), true, None)).await;
            if matches_notes {
                core.match_notes().await;
            }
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

    fn prewarm(&self, role: ModelRole) {
        if !self.0.stopped.load(Ordering::Acquire) {
            let _g = self.0.rt.enter();
            self.0.sched.prewarm(role);
            self.0.ai_used.now();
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
        self.go(move |c| async move { update_settings(&c, edit).await })
    }

    fn essays_folder(&self) -> Pending<cb_types::EssaysFolder> {
        self.go(|c| async move { Ok(crate::essays_folder::view(&c).await) })
    }

    fn keep_essays_in(&self, folder: PathBuf, move_them: bool) -> Pending<cb_types::EssaysFolder> {
        self.go(move |c| async move {
            let edit = crate::essays_folder::ask(&c, folder, move_them).await?;
            update_settings(&c, edit).await?;
            Ok(crate::essays_folder::view(&c).await)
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

    fn retry_ollama(&self) -> Pending<()> {
        self.go(|c| async move {
            c.host.retry_now().await;
            crate::fit::look(&c).await;
            Ok(())
        })
    }

    // ---- backups ----

    fn backups(&self) -> Pending<cb_types::Backups> {
        self.go(|c| async move { Ok(crate::backup::view(&c)) })
    }

    fn back_up_now(&self) -> Pending<()> {
        self.go(|c| async move {
            let made = crate::backup::back_up(&c, cb_types::BackupKind::ByHand).await;
            made.map_err(|e| CoreError::new("Couldn't make a backup", e.why(), true))
        })
    }

    fn restore_at_next_start(&self, backup: Option<String>) -> Pending<()> {
        self.go(move |c| async move {
            crate::backup::ask(&c.dirs, backup).ce("Couldn't prepare the restore")?;
            c.emit(CoreEvent::BackupsChanged);
            Ok(())
        })
    }

    fn bring_in_notes(&self, folder: PathBuf) -> Pending<cb_types::BroughtIn> {
        self.go(move |c| async move { crate::bring_in::bring_in(&c, folder).await })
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

async fn update_settings(c: &Core, edit: SettingsEdit) -> Result<Arc<Settings>, CoreError> {
    let _serial = c.settings_lock.lock().await;
    let cur = c.settings();
    let new = cb_settings::apply_edit(&cur, &edit, &c.dirs).ce("Invalid setting")?;
    c.settings_store.save(&new).ce("Could not save settings")?;
    c.settings_tx.send_replace(new.clone());
    c.enricher.pause(new.enrichment.paused);
    c.hub.set_config(scholar_cfg(&new, c.secrets()));
    if cur.network.offline && !new.network.offline {
        match c.enricher.resume_offline().await {
            Ok(n) => tracing::info!(n, "looking for the reading of notes written offline"),
            Err(e) => tracing::warn!(%e, "could not resume notes written offline"),
        }
    }
    let (p, policy) = crate::start::profiles_for(&c.fit.fitted(&new), &c.host);
    c.sched.update_profiles(p, policy).await;
    let arc = Arc::new(new);
    c.emit(CoreEvent::SettingsChanged(Arc::clone(&arc)));
    Ok(arc)
}

pub(crate) fn system_status(c: &Core) -> SystemStatus {
    let s = c.settings();
    SystemStatus {
        host: c.host.state(),
        lanes: c.sched.status().borrow().lanes.clone(),
        network_enabled: !s.network.offline,
        sources: c.hub.health(),
        dialogue_active: false,
        missing_model: c.fit.missing(&s),
    }
}

/// `named` is the title of an essay just made; another one has the title kept for it.
pub(crate) async fn open_doc(c: &Core, path: PathBuf, named: Option<String>) -> Result<OpenedDoc, CoreError> {
    let read = c.library.read(&path).ce("Could not open the document")?;
    let known = c.store.docs().by_path(path.clone()).await.ce("Could not open the document")?;
    let title = essays::title_at(&path, named.or(known.map(|m| m.title)).as_deref());
    let meta = c
        .store
        .docs()
        .upsert(path.clone(), title, word_count(&read.text))
        .await
        .ce("Could not open the document")?;
    let _ = c.store.docs().touch_opened(meta.id).await;
    let recovery = c
        .journal
        .pending()
        .ok()
        .and_then(|v| v.into_iter().find(|r| r.doc == meta.id))
        .filter(|r| r.journal_text != read.text && !r.journal_text.trim().is_empty());
    versions::opened(c, meta.id, &read.text, recovery.as_ref().map(|r| r.journal_text.clone()));
    Ok(OpenedDoc {
        read_only: read.lossy.then(|| LOSSY.to_owned()),
        markdown: is_markdown(&path),
        text: read.text,
        recovery,
        sheet: lessons::is_sheet(c, meta.id).await,
        meta,
    })
}

/// Writes `text` to the essay's file, unless another program changed that.
pub(crate) async fn save_to(
    c: &Core,
    doc: DocId,
    path: &Path,
    title: String,
    text: String,
    reason: SaveReason,
) -> Result<SavedDoc, CoreError> {
    if versions::before_writing(c, doc, path, &text, reason).await?
        && let Err(e) = c.library_of(path).remake_folder_of(path).and_then(|()| c.library.write_atomic(path, &text))
    {
        versions::not_written(c, doc, path, &text).await;
        return Err(e).ce("Could not save the document");
    }
    let snapshot = versions::written(c, doc, &text, reason).await && reason == SaveReason::Explicit;
    let meta = c
        .store
        .docs()
        .upsert(path.to_path_buf(), title.clone(), word_count(&text))
        .await
        .ce("Could not save the document")?;
    let _ = c.store.docs().index_text(doc, title, text.clone()).await;
    crate::used::look(c, doc, &text).await;
    Ok(SavedDoc { meta, snapshot })
}

/// Tier 0 quit: pause enrichment, unload only the models we loaded, stop only the server we started, close the DB.
async fn shutdown(c: &Core, budget: Duration) -> ShutdownReport {
    let started = Instant::now();
    c.enricher.pause(true);
    // An essay saved as the window closed is written before anything stops.
    let mut turn = c.essay_line.join();
    let _ = tokio::time::timeout(budget / 4, async {
        turn.come().await;
        drop(c.doc_files.lock().await);
    })
    .await;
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
