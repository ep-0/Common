//! Small adapters that wire the backend crates together: the event hub, the host-backed model-use sink, the question
//! asker, the store-backed scholarly cache and query log, and the (empty) book context.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cb_llm::{Asker, ModelUseSink};
use cb_ollama_host::HostHandle;
use cb_scholar::{QueryLogSink, SourceCache};
use cb_store::Store;
use cb_types::{
    CoreEvent, EntryId, EventSink, QueryLogEntry, QuestionId, Resource, Seed, SourceId,
    UserQuestion,
};
use futures::future::BoxFuture;

// ---- events ---------------------------------------------------------------------------------------------------

/// Fan-out of `CoreEvent`s to every subscriber (the UI event pump, and private listeners such as transient source
/// searches).
#[derive(Default)]
pub(crate) struct Hub {
    subs: Mutex<Vec<async_channel::Sender<CoreEvent>>>,
}

impl Hub {
    pub(crate) fn subscribe(&self) -> async_channel::Receiver<CoreEvent> {
        let (tx, rx) = async_channel::unbounded();
        self.subs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(tx);
        rx
    }
}

impl EventSink for Hub {
    fn emit(&self, e: CoreEvent) {
        let mut subs = self.subs.lock().unwrap_or_else(PoisonError::into_inner);
        subs.retain(|s| s.try_send(e.clone()).is_ok());
    }
}

// ---- model use ------------------------------------------------------------------------------------------------

/// Records which models this app loaded, so quit unloads only those (§7.1).
pub(crate) struct HostSink(pub(crate) HostHandle);

impl ModelUseSink for HostSink {
    fn instance(&self) -> u64 {
        self.0.instance()
    }
    fn loaded_by_us(&self, model: &str, instance: u64) {
        self.0.note_loaded_by_us(model, instance);
    }
    fn unloaded(&self, model: &str) {
        self.0.note_unloaded(model);
    }
    fn is_ours(&self, model: &str) -> bool {
        self.0.is_ours(model)
    }
}

// ---- questions --------------------------------------------------------------------------------------------------

/// Pending user questions: the scheduler asks, the UI answers through `CoreApi::answer_question`.
pub(crate) struct Questions {
    pub(crate) events: Arc<Hub>,
    pending: Mutex<HashMap<QuestionId, tokio::sync::oneshot::Sender<(String, bool)>>>,
}

impl Questions {
    pub(crate) fn new(events: Arc<Hub>) -> Self {
        Self {
            events,
            pending: Mutex::new(HashMap::new()),
        }
    }

    /// Resolves a pending question; false when it is unknown (already answered or timed out).
    pub(crate) fn answer(&self, id: QuestionId, choice: String, remember: bool) -> bool {
        let tx = self
            .pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&id);
        tx.is_some_and(|tx| tx.send((choice, remember)).is_ok())
    }
}

/// How long a question waits for an answer before the default (no) applies.
const QUESTION_TIMEOUT: Duration = Duration::from_secs(120);

/// The scheduler's `Asker`, backed by [`Questions`].
pub(crate) struct QAsker(pub(crate) Arc<Questions>);

impl Asker for QAsker {
    fn ask(&self, q: UserQuestion) -> BoxFuture<'static, Option<(String, bool)>> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.0
            .pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(q.id, tx);
        self.0.events.emit(CoreEvent::Question(q));
        Box::pin(async move {
            tokio::time::timeout(QUESTION_TIMEOUT, rx)
                .await
                .ok()
                .and_then(Result::ok)
        })
    }
}

// ---- scholarly cache and query log --------------------------------------------------------------------------------

/// `SourceCache` over `source_cache` (bodies are the JSON of the hits).
pub(crate) struct StoreCache(pub(crate) Store);

impl SourceCache for StoreCache {
    fn get(&self, source: SourceId, key: String) -> BoxFuture<'static, Option<Vec<Resource>>> {
        let store = self.0.clone();
        Box::pin(async move {
            let body = store.cache().get(source, key).await.ok()??;
            serde_json::from_slice(&body).ok()
        })
    }

    fn put(
        &self,
        source: SourceId,
        key: String,
        hits: Vec<Resource>,
        ttl: Duration,
    ) -> BoxFuture<'static, ()> {
        let store = self.0.clone();
        Box::pin(async move {
            if let Ok(body) = serde_json::to_vec(&hits)
                && let Err(e) = store.cache().put(source, key, body, ttl).await
            {
                tracing::debug!(%e, "source cache write failed");
            }
        })
    }

    fn record_spend(
        &self,
        source: SourceId,
        cost: f64,
        remaining: Option<f64>,
    ) -> BoxFuture<'static, ()> {
        let store = self.0.clone();
        Box::pin(async move {
            let _ = store.cache().record_spend(source, cost, remaining).await;
        })
    }

    fn budget_today(&self, source: SourceId) -> BoxFuture<'static, Option<(f64, Option<f64>)>> {
        let store = self.0.clone();
        Box::pin(async move { store.cache().budget_today(source).await.ok().flatten() })
    }
}

/// `QueryLogSink` over `query_log`; also emits `CoreEvent::QueryLogged`.
pub(crate) struct StoreQueryLog {
    pub(crate) store: Store,
    pub(crate) events: Arc<Hub>,
    pub(crate) rt: tokio::runtime::Handle,
}

impl QueryLogSink for StoreQueryLog {
    fn log(&self, entry: Option<EntryId>, rec: QueryLogEntry) {
        if let Some(e) = entry {
            self.events.emit(CoreEvent::QueryLogged {
                entry: e,
                rec: rec.clone(),
            });
        }
        let store = self.store.clone();
        self.rt.spawn(async move {
            if let Err(e) = store.query_log().append(entry, rec).await {
                tracing::debug!(%e, "query log write failed");
            }
        });
    }
}

// ---- dialogue book context ------------------------------------------------------------------------------------------

/// TODO(prototype): the book context block (the open document around the seed) is not assembled yet.
pub(crate) struct NoBook;

impl cb_dialogue::BookContext for NoBook {
    fn context_block(&self, _seed: &Seed) -> BoxFuture<'static, Option<String>> {
        Box::pin(async { None })
    }
}
