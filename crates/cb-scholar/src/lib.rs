//! Scholarly retrieval: sources, the in-house pacer, rate gates, breakers, the OpenAlex budget, the normalized cache,
//! quote provenance and the "Sent to the internet" query log (DESIGN §4.10, §8.6).
//!
//! Module ownership after scaffold (§13): `scholar-core` owns this file, `hub`, `pacer`, `ratelimit`, `breaker`,
//! `budget`, `plan`, `cache`, `provenance`, `querylog`, `sources/mod.rs` (the `registry()` list),
//! `sources/{openalex,wikipedia,wikiquote,wikidata}.rs`, `parse/mod.rs` and `parse/{openalex,wikimedia}.rs`;
//! `scholar-sources` owns the other `sources/*.rs` and `parse/*.rs` files and `gutenberg.rs`.

use std::collections::BTreeSet;
use std::time::Duration;

use cb_types::{
    GutenbergRow, NetworkSettings, Resource, Secrets, SemanticQueryPolicy, SourceId, Timestamp,
};
use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};

mod breaker;
mod budget;
mod cache;
pub mod guard;
pub mod gutenberg;
/// The further-reading link policy (lives in cb-types so the UI can re-check links without depending on cb-scholar).
pub use cb_types::links;
mod hub;
mod pacer;
pub mod parse;
mod plan;
mod provenance;
mod querylog;
mod ratelimit;
pub mod sources;

pub use breaker::Breaker;
pub use cache::SourceCache;
pub use hub::{ScholarHub, SourceEvent};
pub use pacer::{Pacer, PacerPermit};
pub use plan::{RetrievalPlan, plan_instant, plan_retrieval};
pub use provenance::ProvenanceInput;
pub use querylog::QueryLogSink;
pub use ratelimit::RateGate;

/// How a source should interpret [`SourceQuery::text`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueryKind {
    /// Space-separated keywords (stop-words already removed by the analyzer).
    Keyword,
    /// One natural-language sentence (OpenAlex `search.semantic`).
    Semantic,
    /// An exact phrase (Wikiquote provenance).
    Phrase,
    /// A named entity: person, work or concept name.
    Entity,
}

/// One query sent to one source.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SourceQuery {
    pub text: String,
    pub kind: QueryKind,
    /// Maximum number of hits requested.
    pub limit: u32,
    /// BCP 47 primary language subtag of the entry (`"en"`); fills the `{lang}` of templated endpoints.
    pub lang: String,
}

/// Static request policy of a source (§8.6 mechanics).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SourcePolicy {
    /// Minimum interval between request starts ([`Pacer`]).
    pub min_interval: Duration,
    /// Maximum requests in flight ([`Pacer`] semaphore).
    pub max_concurrency: u32,
    /// Per-request timeout.
    pub timeout: Duration,
    /// Cost of one request in USD, for budgeted sources (OpenAlex).
    pub cost_usd: Option<f64>,
    /// Lifetime of a cached search result; `Duration::ZERO` means results are not cached.
    pub cache_ttl: Duration,
    /// Shared host-group gate, if any.
    pub host_group: Option<HostGroup>,
}

/// Sources that share one [`RateGate`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum HostGroup {
    /// Wikipedia, Wikiquote and Wikidata share one RateGate: concurrency <= 3, <= 200 requests/min.
    Wikimedia,
}

/// Why a source request produced no results.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SourceError {
    /// The source answered with a non-success HTTP status (other than 429).
    #[error("the source answered HTTP {0}")]
    Http(u16),
    /// HTTP 429 (or an equivalent); `retry_after` is the parsed `Retry-After`, if any.
    #[error("the source asked us to slow down")]
    RateLimited { retry_after: Option<Duration> },
    #[error("the source did not answer in time")]
    Timeout,
    /// The OpenAlex daily budget is spent (or only the reserve is left) until `until` (midnight UTC).
    #[error("the daily budget for this source is used up until {until}")]
    BudgetExhausted { until: Timestamp },
    /// The circuit breaker is open until `until`.
    #[error("the source is paused after repeated failures until {until}")]
    CircuitOpen { until: Timestamp },
    /// The response could not be parsed.
    #[error("the source sent an unexpected response: {0}")]
    Parse(String),
    /// Offline mode blocks every request.
    #[error("offline mode is on")]
    Offline,
    /// The source is turned off (or not implemented yet).
    #[error("the source is turned off")]
    Disabled,
    /// The entry is private; nothing about it leaves the machine.
    #[error("the entry is private")]
    Private,
}

/// The offline Gutenberg catalog lives in cb-store (`gutenberg_books` + `gutenberg_fts`); cb-core implements this over
/// `Store::catalog()`, so cb-scholar never depends on cb-store. The FTS query is built with cb_text-style quoting by the
/// impl.
pub trait GutenbergIndex: Send + Sync {
    /// Full-text search over title and author; at most `limit` rows.
    fn search(&self, terms: String, limit: u32) -> BoxFuture<'static, Vec<GutenbergRow>>;
    /// Whether the catalog has been downloaded and imported.
    fn is_loaded(&self) -> BoxFuture<'static, bool>;
}

/// Everything a [`Source`] needs to make a request.
#[derive(Clone, Debug)]
pub struct SourceCtx {
    /// The one shared scholarly client: rustls, gzip, HTTP/2; honors the system proxy.
    pub http: reqwest::Client,
    pub endpoints: Endpoints,
    pub keys: Secrets,
    /// `cb_settings::user_agent()`.
    pub user_agent: String,
}

/// One scholarly source. Implementations live in `sources/<name>.rs`.
pub trait Source: Send + Sync {
    fn id(&self) -> SourceId;
    fn policy(&self) -> SourcePolicy;
    /// Runs one query. Pacing, rate gates, breakers, budget, cache and the query log are the hub's job, not the
    /// source's: a source only builds the request, sends it with `cx.http` and parses the answer.
    fn search<'a>(
        &'a self,
        q: &'a SourceQuery,
        cx: &'a SourceCtx,
    ) -> BoxFuture<'a, Result<SourceResponse, SourceError>>;
}

/// What a source returned for one query.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SourceResponse {
    pub hits: Vec<Resource>,
    /// `X-RateLimit-Remaining-USD` (OpenAlex), when the source reports it.
    pub remaining_budget_usd: Option<f64>,
}

/// API roots of every networked source (no trailing slash; each source appends its own path and query).
/// `wikipedia` and `wikiquote` are templated with `{lang}`. Overridable for FakeScholar
/// (`cb_testkit::FakeScholar::base_urls`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Endpoints {
    pub openalex: String,
    /// `"{lang}"` templated.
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

impl Default for Endpoints {
    /// The production endpoints.
    fn default() -> Self {
        Self {
            openalex: "https://api.openalex.org".into(),
            wikipedia: "https://{lang}.wikipedia.org/w/api.php".into(),
            wikiquote: "https://{lang}.wikiquote.org/w/api.php".into(),
            wikidata: "https://www.wikidata.org/w/api.php".into(),
            sep: "https://plato.stanford.edu".into(),
            iep: "https://iep.utm.edu/wp-json/wp/v2".into(),
            openlibrary: "https://openlibrary.org".into(),
            crossref: "https://api.crossref.org".into(),
            semantic_scholar: "https://api.semanticscholar.org/graph/v1".into(),
            core: "https://api.core.ac.uk/v3".into(),
            doaj: "https://doaj.org/api".into(),
            arxiv: "https://export.arxiv.org/api/query".into(),
            europepmc: "https://www.ebi.ac.uk/europepmc/webservices/rest".into(),
        }
    }
}

/// Live configuration of the hub (`ScholarHub::set_config` replaces it).
#[derive(Clone, Debug, PartialEq)]
pub struct ScholarConfig {
    /// Offline mode: every request is refused with [`SourceError::Offline`].
    pub offline: bool,
    /// Sources the user has turned on.
    pub enabled: BTreeSet<SourceId>,
    pub user_agent: String,
    pub endpoints: Endpoints,
    pub keys: Secrets,
    pub semantic_query_policy: SemanticQueryPolicy,
    /// 8.
    pub max_requests_per_entry: u32,
    /// 0.20: the share of the OpenAlex budget kept for user-initiated searches.
    pub openalex_reserve_frac: f64,
    /// 0.005: below this many USD remaining, OpenAlex is skipped until midnight UTC.
    pub openalex_floor_usd: f64,
    /// Opt-in raw-keyword Wikipedia lookup before analysis.
    pub instant_wikipedia: bool,
}

impl ScholarConfig {
    /// The OpenAlex floor of §8.6 ($0.005).
    pub const OPENALEX_FLOOR_USD: f64 = 0.005;

    /// Builds the hub configuration from the user's network settings (`enabled` = every [`SourceId`] for which
    /// [`NetworkSettings::is_enabled`] holds; `openalex_floor_usd` = [`Self::OPENALEX_FLOOR_USD`]).
    #[must_use]
    pub fn from_settings(
        net: &NetworkSettings,
        keys: Secrets,
        user_agent: String,
        endpoints: Endpoints,
    ) -> Self {
        Self {
            offline: net.offline,
            enabled: SourceId::ALL
                .into_iter()
                .filter(|s| net.is_enabled(*s))
                .collect(),
            user_agent,
            endpoints,
            keys,
            semantic_query_policy: net.semantic_query_policy,
            max_requests_per_entry: net.max_requests_per_entry,
            openalex_reserve_frac: net.openalex_reserve_frac,
            openalex_floor_usd: Self::OPENALEX_FLOOR_USD,
            instant_wikipedia: net.instant_wikipedia,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_from_default_settings_enables_default_sources() {
        let cfg = ScholarConfig::from_settings(
            &NetworkSettings::default(),
            Secrets::default(),
            "ua".into(),
            Endpoints::default(),
        );
        assert!(!cfg.offline);
        assert_eq!(cfg.max_requests_per_entry, 8);
        assert_eq!(cfg.openalex_floor_usd, 0.005);
        let on: Vec<SourceId> = cfg.enabled.into_iter().collect();
        let expected: Vec<SourceId> = SourceId::ALL
            .into_iter()
            .filter(|s| !s.is_opt_in())
            .collect();
        assert_eq!(on, expected);
    }

    #[test]
    fn source_error_is_displayable() {
        assert_eq!(
            SourceError::Http(503).to_string(),
            "the source answered HTTP 503"
        );
        assert_eq!(
            SourceError::Disabled.to_string(),
            "the source is turned off"
        );
    }

    fn is_send_sync<T: Send + Sync>() {}
    fn is_send<T: Send>(_: &T) {}

    #[test]
    fn shared_types_are_send_and_sync() {
        is_send_sync::<ScholarHub>();
        is_send_sync::<Pacer>();
        is_send_sync::<PacerPermit>();
        is_send_sync::<RateGate>();
        is_send_sync::<Breaker>();
        is_send_sync::<SourceCtx>();
        is_send_sync::<SourceEvent>();
        is_send_sync::<SourceError>();
        is_send_sync::<ScholarConfig>();
        is_send_sync::<std::sync::Arc<dyn Source>>();
    }

    /// Type-checked only (the closure is never called): cb-enrich and cb-core await these on a multi-threaded tokio
    /// runtime, so their futures must stay `Send` whatever the implementation holds across `.await`.
    #[test]
    fn async_methods_return_send_futures() {
        let _check = |hub: &ScholarHub, pacer: &Pacer| {
            let input = ProvenanceInput {
                quote: "The unexamined life is not worth living.",
                claimed_author: Some("Socrates"),
                author_hint: None,
                lang: "en",
            };
            is_send(&hub.quote_provenance(None, input, tokio_util::sync::CancellationToken::new()));
            is_send(&hub.search_gutenberg_local("seneca", 5));
            is_send(&pacer.acquire());
        };
    }
}
