//! Shared fakes for the scholar-core integration tests (`#[path = "core_support.rs"] mod support;`): an in-memory
//! `SourceCache`, a recording `QueryLogSink`, and a hub configuration pointing at FakeScholar.
#![allow(
    dead_code,
    reason = "each test file uses a different part of the support module"
)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cb_scholar::{Endpoints, QueryLogSink, ScholarConfig, ScholarHub, SourceCache, SourceEvent};
use cb_testkit::FakeScholar;
use cb_types::{EntryId, NetworkSettings, QueryLogEntry, Resource, Secrets, SourceId};
use futures::FutureExt as _;
use futures::future::BoxFuture;

pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// An in-memory `SourceCache` that also records spend.
#[derive(Default)]
pub struct MemCache {
    pub map: Mutex<HashMap<(SourceId, String), Vec<Resource>>>,
    pub spend: Mutex<Vec<(SourceId, f64, Option<f64>)>>,
    pub today: Mutex<Option<(f64, Option<f64>)>>,
}

impl SourceCache for MemCache {
    fn get(&self, source: SourceId, key: String) -> BoxFuture<'static, Option<Vec<Resource>>> {
        let hit = lock(&self.map).get(&(source, key)).cloned();
        async move { hit }.boxed()
    }

    fn put(
        &self,
        source: SourceId,
        key: String,
        hits: Vec<Resource>,
        _ttl: Duration,
    ) -> BoxFuture<'static, ()> {
        lock(&self.map).insert((source, key), hits);
        async {}.boxed()
    }

    fn record_spend(
        &self,
        source: SourceId,
        cost: f64,
        remaining: Option<f64>,
    ) -> BoxFuture<'static, ()> {
        lock(&self.spend).push((source, cost, remaining));
        async {}.boxed()
    }

    fn budget_today(&self, _source: SourceId) -> BoxFuture<'static, Option<(f64, Option<f64>)>> {
        let today = *lock(&self.today);
        async move { today }.boxed()
    }
}

/// Records every query-log entry.
#[derive(Default)]
pub struct MemLog(pub Mutex<Vec<(Option<EntryId>, QueryLogEntry)>>);

impl QueryLogSink for MemLog {
    fn log(&self, entry: Option<EntryId>, rec: QueryLogEntry) {
        lock(&self.0).push((entry, rec));
    }
}

impl MemLog {
    pub fn records(&self) -> Vec<QueryLogEntry> {
        lock(&self.0).iter().map(|(_, r)| r.clone()).collect()
    }

    pub fn entries(&self) -> Vec<(Option<EntryId>, QueryLogEntry)> {
        lock(&self.0).clone()
    }

    /// Records of requests that were actually sent (not answered from the cache).
    pub fn sent(&self) -> Vec<QueryLogEntry> {
        self.records()
            .into_iter()
            .filter(|r| !r.from_cache)
            .collect()
    }
}

/// The endpoints of every source on FakeScholar.
pub fn endpoints(fake: &FakeScholar) -> Endpoints {
    let urls = fake.base_urls();
    let url = |s: SourceId| urls.get(&s).cloned().unwrap_or_default();
    Endpoints {
        openalex: url(SourceId::OpenAlex),
        wikipedia: url(SourceId::Wikipedia),
        wikiquote: url(SourceId::Wikiquote),
        wikidata: url(SourceId::Wikidata),
        sep: url(SourceId::Sep),
        iep: url(SourceId::Iep),
        openlibrary: url(SourceId::OpenLibrary),
        crossref: url(SourceId::Crossref),
        semantic_scholar: url(SourceId::SemanticScholar),
        core: url(SourceId::Core),
        doaj: url(SourceId::Doaj),
        arxiv: url(SourceId::Arxiv),
        europepmc: url(SourceId::EuropePmc),
    }
}

/// The default configuration (default sources on), pointed at FakeScholar.
pub fn config(fake: &FakeScholar) -> ScholarConfig {
    ScholarConfig::from_settings(
        &NetworkSettings::default(),
        Secrets::default(),
        "CommonBook/0.0 (+https://example.invalid; desktop app; tests)".into(),
        endpoints(fake),
    )
}

pub struct Rig {
    pub hub: ScholarHub,
    pub cache: Arc<MemCache>,
    pub log: Arc<MemLog>,
}

/// A hub built from `sources::registry` over FakeScholar.
pub fn rig(cfg: ScholarConfig) -> Rig {
    let cache = Arc::new(MemCache::default());
    let log = Arc::new(MemLog::default());
    let hub = ScholarHub::new(cfg, cache.clone(), log.clone(), None);
    Rig { hub, cache, log }
}

/// Every event up to and including `Finished` (and checks that nothing follows it).
pub async fn collect(rx: async_channel::Receiver<SourceEvent>) -> Vec<SourceEvent> {
    let mut out = Vec::new();
    let finished = tokio::time::timeout(Duration::from_secs(60), async {
        while let Ok(e) = rx.recv().await {
            let done = e == SourceEvent::Finished;
            out.push(e);
            if done {
                return true;
            }
        }
        false
    })
    .await;
    assert_eq!(finished, Ok(true), "the stream ends with Finished: {out:?}");
    assert!(rx.recv().await.is_err(), "nothing follows Finished");
    out
}

/// The events of one source.
pub fn of(events: &[SourceEvent], source: SourceId) -> Vec<&SourceEvent> {
    events
        .iter()
        .filter(|e| match e {
            SourceEvent::Results { source: s, .. }
            | SourceEvent::Failed { source: s, .. }
            | SourceEvent::Skipped { source: s, .. } => *s == source,
            SourceEvent::Finished => false,
        })
        .collect()
}
