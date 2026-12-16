//! Shared helpers for the scholar-sources integration tests (`#[path = "sources_support.rs"] mod support;`):
//! FakeScholar endpoints, a `SourceCtx`, an in-memory cache and query log, a hub rig and an in-memory Gutenberg index.
#![allow(
    dead_code,
    reason = "each test file uses a different part of the support module"
)]

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cb_scholar::{
    Endpoints, GutenbergIndex, QueryKind, QueryLogSink, ScholarConfig, ScholarHub, SourceCache,
    SourceCtx, SourceEvent, SourceQuery,
};
use cb_testkit::FakeScholar;
use cb_types::{
    EntryId, GutenbergRow, NetworkSettings, QueryLogEntry, Resource, Secrets, SourceId,
};
use futures::FutureExt as _;
use futures::future::BoxFuture;

pub const UA: &str = "CommonBook/0.0 (+https://example.invalid; desktop app; tests)";

pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn q(text: &str, kind: QueryKind, limit: u32) -> SourceQuery {
    SourceQuery {
        text: text.into(),
        kind,
        limit,
        lang: "en".into(),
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

/// Every endpoint set to `base`.
pub fn endpoints_at(base: &str) -> Endpoints {
    let b = || base.to_owned();
    Endpoints {
        openalex: b(),
        wikipedia: b(),
        wikiquote: b(),
        wikidata: b(),
        sep: b(),
        iep: b(),
        openlibrary: b(),
        crossref: b(),
        semantic_scholar: b(),
        core: b(),
        doaj: b(),
        arxiv: b(),
        europepmc: b(),
    }
}

/// A request context pointing at FakeScholar.
pub fn ctx(fake: &FakeScholar, keys: Secrets) -> SourceCtx {
    SourceCtx {
        http: reqwest::Client::new(),
        endpoints: endpoints(fake),
        keys,
        user_agent: UA.into(),
    }
}

pub fn keys(s2: Option<&str>, core: Option<&str>) -> Secrets {
    Secrets {
        openalex_key: None,
        semantic_scholar_key: s2.map(str::to_owned),
        core_key: core.map(str::to_owned),
    }
}

/// The default configuration (default sources on, opt-in sources off), pointed at FakeScholar.
pub fn config(fake: &FakeScholar) -> ScholarConfig {
    ScholarConfig::from_settings(
        &NetworkSettings::default(),
        Secrets::default(),
        UA.into(),
        endpoints(fake),
    )
}

/// The default configuration with every source turned on.
pub fn config_all_on(fake: &FakeScholar, keys: Secrets) -> ScholarConfig {
    let mut cfg = config(fake);
    cfg.enabled = SourceId::ALL.into_iter().collect::<BTreeSet<_>>();
    cfg.keys = keys;
    cfg
}

/// An in-memory `SourceCache`.
#[derive(Default)]
pub struct MemCache(pub Mutex<HashMap<(SourceId, String), Vec<Resource>>>);

impl SourceCache for MemCache {
    fn get(&self, source: SourceId, key: String) -> BoxFuture<'static, Option<Vec<Resource>>> {
        let hit = lock(&self.0).get(&(source, key)).cloned();
        async move { hit }.boxed()
    }

    fn put(
        &self,
        source: SourceId,
        key: String,
        hits: Vec<Resource>,
        _ttl: Duration,
    ) -> BoxFuture<'static, ()> {
        lock(&self.0).insert((source, key), hits);
        async {}.boxed()
    }

    fn record_spend(
        &self,
        _source: SourceId,
        _cost: f64,
        _remaining: Option<f64>,
    ) -> BoxFuture<'static, ()> {
        async {}.boxed()
    }

    fn budget_today(&self, _source: SourceId) -> BoxFuture<'static, Option<(f64, Option<f64>)>> {
        async { None }.boxed()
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
}

/// An in-memory Gutenberg catalog: a case-insensitive "every term in title or authors" match, recording each search.
pub struct MemCatalog {
    pub loaded: bool,
    pub rows: Vec<GutenbergRow>,
    pub searches: Mutex<Vec<(String, u32)>>,
}

impl MemCatalog {
    pub fn new(loaded: bool, rows: Vec<GutenbergRow>) -> Arc<Self> {
        Arc::new(Self {
            loaded,
            rows,
            searches: Mutex::new(Vec::new()),
        })
    }
}

impl GutenbergIndex for MemCatalog {
    fn search(&self, terms: String, limit: u32) -> BoxFuture<'static, Vec<GutenbergRow>> {
        lock(&self.searches).push((terms.clone(), limit));
        let words: Vec<String> = terms.split_whitespace().map(str::to_lowercase).collect();
        let found: Vec<GutenbergRow> = self
            .rows
            .iter()
            .filter(|r| {
                let hay = format!("{} {}", r.title, r.authors).to_lowercase();
                words.iter().all(|w| hay.contains(w.as_str()))
            })
            .cloned()
            .collect();
        async move { found }.boxed()
    }

    fn is_loaded(&self) -> BoxFuture<'static, bool> {
        let loaded = self.loaded;
        async move { loaded }.boxed()
    }
}

pub struct Rig {
    pub hub: ScholarHub,
    pub cache: Arc<MemCache>,
    pub log: Arc<MemLog>,
}

/// A hub built from `sources::registry`.
pub fn rig(cfg: ScholarConfig, gutenberg: Option<Arc<dyn GutenbergIndex>>) -> Rig {
    let cache = Arc::new(MemCache::default());
    let log = Arc::new(MemLog::default());
    let hub = ScholarHub::new(cfg, cache.clone(), log.clone(), gutenberg);
    Rig { hub, cache, log }
}

/// Every event up to and including `Finished`.
pub async fn collect(rx: async_channel::Receiver<SourceEvent>) -> Vec<SourceEvent> {
    let mut out = Vec::new();
    let finished = tokio::time::timeout(Duration::from_secs(90), async {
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
    out
}

/// The events of one source, in arrival order.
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

/// The FakeScholar requests that reached `source`.
pub fn requests(fake: &FakeScholar, source: SourceId) -> Vec<String> {
    fake.hits()
        .into_iter()
        .filter(|(s, _)| *s == source)
        .map(|(_, path)| path)
        .collect()
}
