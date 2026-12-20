//! The scholar hub: streaming fan-out over every planned source with pacers, rate gates, breakers, budget, cache and
//! query log (DESIGN §4.10, §8.6 "Mechanics").
//!
//! Every request goes through [`Inner::guarded`]: the source must be enabled and (unless it is the local Gutenberg
//! catalog) Offline mode off; the breaker must be closed or half-open; the source's [`Pacer`] and its host group's
//! [`RateGate`] must grant a start; then the request runs under the source's timeout and is written to the query log
//! when it ends (also when it is cancelled or times out). A 429 opens the breaker and pushes the pacer and gate back by
//! its `Retry-After`.
//!
//! No request waits long for its turn: when the source or its host group is deferred by a `Retry-After` more than
//! [`MAX_TURN_WAIT`] ahead (a 429 from another Wikimedia source defers the whole group, but opens only that source's
//! breaker), the request is refused at once with [`SourceError::RateLimited`] (not sent, so not logged), and any wait
//! for a turn longer than [`MAX_QUEUE_WAIT`] gives the request up unsent with [`SourceError::Timeout`].

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::sync::{Arc, PoisonError, RwLock};
use std::time::Duration;

use cb_types::{
    EntryId, GutenbergRow, QueryLogEntry, QueryTrigger, QuoteAttribution, Resource, ResourceId,
    ResourceKind, SourceHealth, SourceHit, SourceId, Timestamp,
};
use futures::future::BoxFuture;
use tokio::task::JoinSet;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::breaker::MAX_RETRY_AFTER;
use crate::budget::{self, Budget, Refusal, Rules, Ticket, Want};
use crate::plan::LATE_RESULTS_UNTIL;
use crate::ratelimit::RateGate;
use crate::{
    Breaker, GutenbergIndex, HostGroup, Pacer, ProvenanceInput, QueryKind, QueryLogSink,
    RetrievalPlan, ScholarConfig, Source, SourceCache, SourceCtx, SourceError, SourcePolicy,
    SourceQuery,
};

/// One streamed fan-out event.
#[derive(Clone, Debug, PartialEq)]
pub enum SourceEvent {
    /// One source answered one query (possibly from the cache; cached answers are still logged).
    Results {
        source: SourceId,
        query: String,
        hits: Vec<Resource>,
        from_cache: bool,
    },
    /// One source failed for one query.
    Failed {
        source: SourceId,
        error: SourceError,
    },
    /// A planned query was not sent (disabled source, open breaker, budget reserve, per-entry cap, Offline, a long
    /// `Retry-After` on the source or its host group, or no turn within 20 s).
    Skipped { source: SourceId, reason: String },
    /// Every planned query has finished, failed or been skipped, or the plan's deadline passed or it was cancelled.
    /// Always the last event.
    ///
    /// The fan-out keeps listening for late results until `max(plan.deadline, 30 s)` after it started (§8.6: the
    /// final rank is due at the 12 s deadline, late results are merged until 30 s); queries still in flight then are
    /// reported as `Failed { error: Timeout }` before `Finished`.
    Finished,
}

/// The shared scholarly retrieval service. Cheap to clone (one shared state behind an `Arc`).
#[derive(Clone)]
pub struct ScholarHub {
    inner: Arc<Inner>,
}

impl fmt::Debug for ScholarHub {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ScholarHub").finish_non_exhaustive()
    }
}

/// One source and its request machinery.
struct Slot {
    source: Arc<dyn Source>,
    policy: SourcePolicy,
    pacer: Pacer,
    breaker: Breaker,
}

/// The configuration in force for a request (requests keep the snapshot they started with).
pub(crate) struct Snapshot {
    pub cfg: ScholarConfig,
    pub ctx: SourceCtx,
}

pub(crate) struct Inner {
    slots: BTreeMap<SourceId, Slot>,
    gates: BTreeMap<HostGroup, RateGate>,
    budget: Budget,
    pub cache: Arc<dyn SourceCache>,
    log: Arc<dyn QueryLogSink>,
    gutenberg: Option<Arc<dyn GutenbergIndex>>,
    http: reqwest::Client,
    snap: RwLock<Arc<Snapshot>>,
}

/// A request whose source (or host group) is deferred by a `Retry-After` further ahead than this is refused at once
/// instead of waiting.
pub(crate) const MAX_TURN_WAIT: Duration = Duration::from_secs(10);
/// The longest a request waits for its turn (concurrency slots, pacing, the rate gate's window) before it is given up
/// unsent.
pub(crate) const MAX_QUEUE_WAIT: Duration = Duration::from_secs(20);
/// `quote_provenance` gives up (with [`SourceError::Timeout`]) after this long, whatever the sources do.
pub(crate) const PROVENANCE_DEADLINE: Duration = Duration::from_secs(30);
/// A fan-out never runs longer than this, whatever `RetrievalPlan::deadline` asks for.
const MAX_FAN_OUT: Duration = Duration::from_secs(10 * 60);

/// The result of one guarded request.
pub(crate) enum Sent<T> {
    Ok(T),
    /// Not sent: disabled, Offline, breaker open (the request never left the machine).
    Blocked(SourceError),
    /// Sent and failed (HTTP error, 429, timeout, unparsable answer).
    Failed(SourceError),
    /// The caller cancelled.
    Cancelled,
}

/// What one fan-out query produced.
enum Outcome {
    Results {
        hits: Vec<Resource>,
        from_cache: bool,
    },
    Failed(SourceError),
    Skipped(String),
}

/// The budget decision for one planned query.
enum Allowance {
    /// Not a budgeted source.
    Free,
    Granted(Ticket),
    Refused(Refusal),
}

/// Who a request is logged against.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LogCtx {
    pub entry: Option<EntryId>,
    pub trigger: QueryTrigger,
}

/// Writes the query-log record when the request ends, also when its future is dropped (cancelled, aborted).
///
/// Known gap: the record is written when the request ends, not when it is sent, because the frozen
/// [`QueryLogSink::log`] takes one complete record (with the result count) and has no way to update it. A request in
/// flight when the process crashes or is killed is therefore missing from "Sent to the internet". Closing the gap
/// needs a sink method that adds the result count to an earlier record (a contract change).
struct LogGuard {
    sink: Arc<dyn QueryLogSink>,
    entry: Option<EntryId>,
    rec: Option<QueryLogEntry>,
}

impl LogGuard {
    fn new(sink: Arc<dyn QueryLogSink>, entry: Option<EntryId>, rec: QueryLogEntry) -> Self {
        Self {
            sink,
            entry,
            rec: Some(rec),
        }
    }

    fn finish(mut self, results: Option<u32>) {
        if let Some(mut rec) = self.rec.take() {
            rec.results = results;
            self.sink.log(self.entry, rec);
        }
    }

    /// The request was not actually sent after all (the source refused it locally).
    fn disarm(mut self) {
        self.rec = None;
    }
}

impl Drop for LogGuard {
    fn drop(&mut self) {
        if let Some(rec) = self.rec.take() {
            self.sink.log(self.entry, rec);
        }
    }
}

/// Sources that never touch the network (not logged, not blocked by Offline mode).
fn is_local(source: SourceId) -> bool {
    source == SourceId::Gutenberg
}

/// The wall-clock time of a tokio instant (for `CircuitOpen { until }`).
fn wall_time(at: Instant) -> Timestamp {
    let ahead = at.saturating_duration_since(Instant::now());
    Timestamp::now()
        .checked_add(ahead)
        .unwrap_or(Timestamp::MAX)
}

fn len_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// The cache key of a search: format version, kind, language, limit and the normalized text.
pub(crate) fn cache_key(q: &SourceQuery) -> String {
    let kind = match q.kind {
        QueryKind::Keyword => "kw",
        QueryKind::Semantic => "sem",
        QueryKind::Phrase => "phrase",
        QueryKind::Entity => "ent",
    };
    let text = q
        .text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    format!(
        "v1|{kind}|{}|{}|{text}",
        crate::sources::wiki_lang(&q.lang),
        q.limit
    )
}

fn shared_client() -> reqwest::Client {
    match reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .pool_idle_timeout(Duration::from_secs(60))
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            tracing::error!(error = %e, "could not build the scholarly HTTP client; using the defaults");
            reqwest::Client::new()
        }
    }
}

impl Inner {
    fn build(
        cfg: ScholarConfig,
        cache: Arc<dyn SourceCache>,
        log: Arc<dyn QueryLogSink>,
        gutenberg: Option<Arc<dyn GutenbergIndex>>,
        sources: Vec<Arc<dyn Source>>,
    ) -> Self {
        let mut slots = BTreeMap::new();
        let mut gates = BTreeMap::new();
        for source in sources {
            let policy = source.policy();
            if let Some(group) = policy.host_group {
                gates
                    .entry(group)
                    .or_insert_with(|| RateGate::for_group(group));
            }
            let slot = Slot {
                pacer: Pacer::new(policy.min_interval, policy.max_concurrency),
                breaker: Breaker::new(),
                policy,
                source: Arc::clone(&source),
            };
            if slots.insert(source.id(), slot).is_some() {
                tracing::warn!(source = ?source.id(), "two sources share one id; the later one is used");
            }
        }
        let http = shared_client();
        let snap = Arc::new(Snapshot {
            ctx: ctx_for(&cfg, &http),
            cfg,
        });
        Self {
            slots,
            gates,
            budget: Budget::new(),
            cache,
            log,
            gutenberg,
            http,
            snap: RwLock::new(snap),
        }
    }

    pub(crate) fn snapshot(&self) -> Arc<Snapshot> {
        Arc::clone(&self.snap.read().unwrap_or_else(PoisonError::into_inner))
    }

    pub(crate) fn log_cached(&self, source: SourceId, query: &str, log: LogCtx, results: u32) {
        self.log.log(
            log.entry,
            QueryLogEntry {
                source,
                query: query.to_owned(),
                trigger: log.trigger,
                sent_at: Timestamp::now(),
                results: Some(results),
                from_cache: true,
            },
        );
    }

    /// Sends one request of `source` through its breaker, pacer, gate and timeout, logging it as `log_query`.
    pub(crate) async fn guarded<'a, T>(
        &'a self,
        snap: &'a Snapshot,
        source: SourceId,
        log_query: &str,
        log: LogCtx,
        cancel: &CancellationToken,
        request: impl FnOnce(&'a dyn Source, &'a SourceCtx) -> BoxFuture<'a, Result<T, SourceError>>,
        count: impl FnOnce(&T) -> u32,
    ) -> Sent<T> {
        let Some(slot) = self.slots.get(&source) else {
            return Sent::Blocked(SourceError::Disabled);
        };
        if let Err(e) = self.may_send(&snap.cfg, source, slot) {
            return Sent::Blocked(e);
        }
        let gate = slot.policy.host_group.and_then(|g| self.gates.get(&g));
        // A long `Retry-After` (this source's, or another one's of its host group) is not waited out.
        let now = Instant::now();
        let deferred = [
            slot.pacer.deferred_until(now),
            gate.and_then(|g| g.deferred_until(now)),
        ]
        .into_iter()
        .flatten()
        .max();
        if let Some(until) = deferred
            && until.saturating_duration_since(now) > MAX_TURN_WAIT
        {
            return Sent::Blocked(SourceError::RateLimited {
                retry_after: Some(until.saturating_duration_since(now)),
            });
        }
        let permits = tokio::select! {
            biased;
            () = cancel.cancelled() => return Sent::Cancelled,
            p = tokio::time::timeout(MAX_QUEUE_WAIT, async {
                let own = slot.pacer.acquire().await;
                let group = match gate {
                    Some(g) => Some(g.acquire().await),
                    None => None,
                };
                (own, group)
            }) => match p {
                Ok(p) => p,
                Err(_) => {
                    tracing::debug!(?source, "a scholarly request waited too long for its turn");
                    return Sent::Blocked(SourceError::Timeout);
                }
            },
        };
        // The wait may have been long: the breaker may have opened, or the user may have gone offline meanwhile.
        if let Err(e) = self.may_send(&self.snapshot().cfg, source, slot) {
            return Sent::Blocked(e);
        }
        let guard = (!is_local(source)).then(|| {
            LogGuard::new(
                Arc::clone(&self.log),
                log.entry,
                QueryLogEntry {
                    source,
                    query: log_query.to_owned(),
                    trigger: log.trigger,
                    sent_at: Timestamp::now(),
                    results: None,
                    from_cache: false,
                },
            )
        });
        let result = tokio::select! {
            biased;
            () = cancel.cancelled() => return Sent::Cancelled,
            r = tokio::time::timeout(slot.policy.timeout, request(slot.source.as_ref(), &snap.ctx)) => {
                r.unwrap_or(Err(SourceError::Timeout))
            }
        };
        drop(permits);
        match result {
            Ok(value) => {
                slot.breaker.on_success(Instant::now());
                if let Some(g) = guard {
                    g.finish(Some(count(&value)));
                }
                Sent::Ok(value)
            }
            Err(e @ (SourceError::Disabled | SourceError::Offline | SourceError::Private)) => {
                if let Some(g) = guard {
                    g.disarm();
                }
                Sent::Blocked(e)
            }
            Err(e) => {
                let now = Instant::now();
                let _ = slot.breaker.on_failure(&e, now);
                if let SourceError::RateLimited {
                    retry_after: Some(d),
                } = e
                {
                    let at = now + d.min(MAX_RETRY_AFTER);
                    slot.pacer.defer_until(at);
                    if let Some(g) = gate {
                        g.defer_until(at);
                    }
                }
                tracing::debug!(?source, error = %e, "scholarly request failed");
                if let Some(g) = guard {
                    g.finish(None);
                }
                Sent::Failed(e)
            }
        }
    }

    /// Whether a request of `source` may leave the machine under `cfg` right now.
    fn may_send(
        &self,
        cfg: &ScholarConfig,
        source: SourceId,
        slot: &Slot,
    ) -> Result<(), SourceError> {
        if !cfg.enabled.contains(&source) {
            return Err(SourceError::Disabled);
        }
        if cfg.offline && !is_local(source) {
            return Err(SourceError::Offline);
        }
        slot.breaker
            .check(Instant::now())
            .map_err(|until| SourceError::CircuitOpen {
                until: wall_time(until),
            })
    }

    /// One search, through the cache: cached answers are returned (and logged) without a request.
    pub(crate) async fn search(
        &self,
        snap: &Snapshot,
        source: SourceId,
        q: &SourceQuery,
        log: LogCtx,
        cancel: &CancellationToken,
    ) -> Sent<Vec<Resource>> {
        match self
            .search_with(snap, source, q, log, Allowance::Free, cancel)
            .await
        {
            (Outcome::Results { hits, .. }, _) => Sent::Ok(hits),
            (Outcome::Failed(e), _) => Sent::Failed(e),
            (Outcome::Skipped(_), e) => Sent::Blocked(e.unwrap_or(SourceError::Disabled)),
        }
    }

    /// One fan-out query: enabled and Offline checks, cache, budget, then the guarded request. Returns the outcome
    /// and, for skips, the error behind it (when there is one).
    async fn search_with(
        &self,
        snap: &Snapshot,
        source: SourceId,
        q: &SourceQuery,
        log: LogCtx,
        allowance: Allowance,
        cancel: &CancellationToken,
    ) -> (Outcome, Option<SourceError>) {
        let skipped = |e: SourceError| (Outcome::Skipped(e.to_string()), Some(e));
        let Some(slot) = self.slots.get(&source) else {
            self.give_back(allowance);
            return (
                Outcome::Skipped("this source is not available in this build".to_owned()),
                Some(SourceError::Disabled),
            );
        };
        if !snap.cfg.enabled.contains(&source) {
            self.give_back(allowance);
            return skipped(SourceError::Disabled);
        }
        if snap.cfg.offline && !is_local(source) {
            self.give_back(allowance);
            return skipped(SourceError::Offline);
        }
        let ttl = slot.policy.cache_ttl;
        let key = cache_key(q);
        if !ttl.is_zero()
            && let Some(mut hits) = self.cache.get(source, key.clone()).await
        {
            self.give_back(allowance);
            fill_hits(&mut hits, source, &q.text);
            if !is_local(source) {
                self.log_cached(source, &q.text, log, len_u32(hits.len()));
            }
            return (
                Outcome::Results {
                    hits,
                    from_cache: true,
                },
                None,
            );
        }
        let ticket = match allowance {
            Allowance::Free => None,
            Allowance::Granted(t) => Some(t),
            Allowance::Refused(r) => {
                let e = match r {
                    Refusal::Exhausted { until } => Some(SourceError::BudgetExhausted { until }),
                    Refusal::Reserve | Refusal::HalfBudget => None,
                };
                return (Outcome::Skipped(r.reason()), e);
            }
        };
        let sent = self
            .guarded(
                snap,
                source,
                &q.text,
                log,
                cancel,
                |src, cx| src.search(q, cx),
                |r| len_u32(r.hits.len()),
            )
            .await;
        match sent {
            Sent::Ok(resp) => {
                let mut hits = resp.hits;
                fill_hits(&mut hits, source, &q.text);
                if let Some(t) = ticket {
                    let cost = slot.policy.cost_usd.unwrap_or(0.0);
                    self.budget
                        .settle(Timestamp::now(), t, resp.remaining_budget_usd);
                    self.cache
                        .record_spend(SourceId::OpenAlex, cost, resp.remaining_budget_usd)
                        .await;
                }
                if !ttl.is_zero() {
                    self.cache.put(source, key, hits.clone(), ttl).await;
                }
                (
                    Outcome::Results {
                        hits,
                        from_cache: false,
                    },
                    None,
                )
            }
            Sent::Blocked(e) => {
                self.give_back_ticket(ticket);
                skipped(e)
            }
            Sent::Failed(e) => {
                match (ticket, &e) {
                    // OpenAlex said (with a 429) that the budget is spent: remember it until midnight UTC.
                    (Some(t), SourceError::BudgetExhausted { .. }) => {
                        self.budget.settle(Timestamp::now(), t, Some(0.0));
                        self.cache
                            .record_spend(SourceId::OpenAlex, 0.0, Some(0.0))
                            .await;
                    }
                    (t, _) => self.give_back_ticket(t),
                }
                (Outcome::Failed(e), None)
            }
            Sent::Cancelled => {
                self.give_back_ticket(ticket);
                (Outcome::Failed(SourceError::Timeout), None)
            }
        }
    }

    fn give_back(&self, allowance: Allowance) {
        if let Allowance::Granted(t) = allowance {
            self.budget.release(t);
        }
    }

    fn give_back_ticket(&self, ticket: Option<Ticket>) {
        if let Some(t) = ticket {
            self.budget.release(t);
        }
    }

    /// Budget decisions for every planned query, in plan order (§8.6: the first keyword query, then semantic search,
    /// then further keyword queries).
    async fn allowances(
        &self,
        snap: &Snapshot,
        queries: &[(SourceId, SourceQuery)],
        user_initiated: bool,
    ) -> Vec<Allowance> {
        let mut wants = Vec::new();
        let mut index = Vec::new();
        let mut seen_keyword = false;
        for (i, (source, _)) in queries.iter().enumerate() {
            let budgeted = matches!(source, SourceId::OpenAlex | SourceId::OpenAlexSemantic)
                && snap.cfg.enabled.contains(source)
                && !snap.cfg.offline;
            let Some(slot) = self.slots.get(source).filter(|_| budgeted) else {
                continue;
            };
            let want = match source {
                SourceId::OpenAlexSemantic => Want::Semantic,
                _ if !seen_keyword => {
                    seen_keyword = true;
                    Want::FirstKeyword
                }
                _ => Want::MoreKeyword,
            };
            wants.push((want, slot.policy.cost_usd.unwrap_or(0.0)));
            index.push(i);
        }
        let mut out: Vec<Allowance> = queries.iter().map(|_| Allowance::Free).collect();
        if wants.is_empty() {
            return out;
        }
        let now = Timestamp::now();
        let has_key = has_openalex_key(&snap.cfg);
        if self.budget.needs_load(now) {
            let today = self.cache.budget_today(SourceId::OpenAlex).await;
            self.budget.load(now, today, has_key);
        }
        let rules = Rules {
            daily_usd: budget::daily_usd(has_key),
            reserve_frac: snap.cfg.openalex_reserve_frac,
            floor_usd: snap.cfg.openalex_floor_usd,
            user_initiated,
        };
        for (i, verdict) in index
            .into_iter()
            .zip(self.budget.allocate(now, rules, &wants))
        {
            out[i] = match verdict {
                Ok(t) => Allowance::Granted(t),
                Err(r) => Allowance::Refused(r),
            };
        }
        out
    }
}

fn has_openalex_key(cfg: &ScholarConfig) -> bool {
    cfg.keys
        .openalex_key
        .as_deref()
        .is_some_and(|k| !k.trim().is_empty())
}

fn ctx_for(cfg: &ScholarConfig, http: &reqwest::Client) -> SourceCtx {
    SourceCtx {
        http: http.clone(),
        endpoints: cfg.endpoints.clone(),
        keys: cfg.keys.clone(),
        user_agent: cfg.user_agent.clone(),
    }
}

/// Every hit carries the query that found it, and every resource at least one hit of `source`.
fn fill_hits(hits: &mut [Resource], source: SourceId, query: &str) {
    for (i, r) in hits.iter_mut().enumerate() {
        if !r.hits.iter().any(|h| h.source == source) {
            r.hits.push(SourceHit {
                source,
                native_id: r.url.clone(),
                rank: len_u32(i + 1),
                query: String::new(),
            });
        }
        for h in &mut r.hits {
            if h.query.is_empty() {
                h.query = query.to_owned();
            }
        }
    }
}

/// Maps one catalog row to a resource.
fn gutenberg_resource(row: GutenbergRow, rank: u32) -> Resource {
    let url = format!("https://www.gutenberg.org/ebooks/{}", row.id);
    let authors = row
        .authors
        .split(';')
        .filter_map(clean_gutenberg_author)
        .collect();
    let subjects = row
        .subjects
        .split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("; ");
    Resource {
        id: ResourceId::new(),
        kind: ResourceKind::PrimaryText,
        title: row.title.split_whitespace().collect::<Vec<_>>().join(" "),
        authors,
        // `issued` is the date of the Gutenberg release, not of the work.
        year: None,
        venue: Some("Project Gutenberg".to_owned()),
        doi: None,
        oa_url: Some(url.clone()),
        url,
        snippet: (!subjects.is_empty())
            .then(|| crate::parse::cut_snippet(&subjects, crate::parse::SNIPPET_CHARS)),
        citations: None,
        hits: vec![SourceHit {
            source: SourceId::Gutenberg,
            native_id: row.id.to_string(),
            rank,
            query: String::new(),
        }],
    }
}

/// `"Seneca, Lucius Annaeus, 4? BCE-65 [Translator]"` -> `"Seneca, Lucius Annaeus"`.
fn clean_gutenberg_author(raw: &str) -> Option<String> {
    let mut s = raw.trim();
    if let Some(open) = s.find('[') {
        s = s[..open].trim();
    }
    // Drop trailing life dates ("1878-1965", "4? BCE-65", "-1520", "fl. 1500").
    let parts: Vec<&str> = s.split(',').map(str::trim).collect();
    let keep: Vec<&str> = parts
        .iter()
        .copied()
        .filter(|p| !p.is_empty() && !p.chars().any(|c| c.is_ascii_digit()))
        .collect();
    let name = keep.join(", ");
    (!name.is_empty()).then_some(name)
}

impl ScholarHub {
    /// Builds the hub from `sources::registry(gutenberg)`.
    #[must_use]
    pub fn new(
        cfg: ScholarConfig,
        cache: Arc<dyn SourceCache>,
        log: Arc<dyn QueryLogSink>,
        gutenberg: Option<Arc<dyn GutenbergIndex>>,
    ) -> Self {
        let sources = crate::sources::registry(gutenberg.clone());
        Self::with_sources(cfg, cache, log, gutenberg, sources)
    }

    /// The hub over explicit sources (tests use fakes).
    pub(crate) fn with_sources(
        cfg: ScholarConfig,
        cache: Arc<dyn SourceCache>,
        log: Arc<dyn QueryLogSink>,
        gutenberg: Option<Arc<dyn GutenbergIndex>>,
        sources: Vec<Arc<dyn Source>>,
    ) -> Self {
        Self {
            inner: Arc::new(Inner::build(cfg, cache, log, gutenberg, sources)),
        }
    }

    /// Runs `plan` and streams one event per (source, query) as it completes, then [`SourceEvent::Finished`].
    /// Must be called inside a tokio runtime (it spawns the requests). Cancelling `cancel` aborts in-flight requests
    /// and ends the stream with `Finished`.
    ///
    /// Queries beyond `max_requests_per_entry` are skipped. Outside a tokio runtime every query is reported as
    /// skipped (and an error is logged) instead of panicking.
    #[must_use]
    pub fn fan_out(
        &self,
        plan: RetrievalPlan,
        cancel: CancellationToken,
    ) -> async_channel::Receiver<SourceEvent> {
        let (tx, rx) = async_channel::unbounded();
        match tokio::runtime::Handle::try_current() {
            Ok(handle) => {
                handle.spawn(drive(Arc::clone(&self.inner), plan, cancel, tx));
            }
            Err(_) => {
                tracing::error!(
                    "ScholarHub::fan_out called outside a tokio runtime; nothing is sent"
                );
                for (source, _) in plan.queries {
                    let _ = tx.try_send(SourceEvent::Skipped {
                        source,
                        reason: "internal error: no async runtime".to_owned(),
                    });
                }
                let _ = tx.try_send(SourceEvent::Finished);
            }
        }
        rx
    }

    /// Wikiquote phrase search + section classification + Wikidata author normalization; no model involved.
    /// Every request is logged with `QueryTrigger::Provenance`.
    ///
    /// Errors: `Offline` in Offline mode, `Disabled` when Wikiquote is turned off, `Timeout` when cancelled or when the
    /// check takes longer than 30 s, and the first request error when nothing was found and some request failed
    /// (`NotFound` is reported only when every step completed); `RateLimited` when Wikiquote (or its host group) is
    /// paused by a long `Retry-After`.
    ///
    /// Privacy: the quotation and the claimed author are sent to Wikiquote and Wikidata. [`ProvenanceInput`] carries
    /// no privacy flag (frozen signature), so callers must never call this for a private entry.
    pub async fn quote_provenance(
        &self,
        entry: Option<EntryId>,
        input: ProvenanceInput<'_>,
        cancel: CancellationToken,
    ) -> Result<QuoteAttribution, SourceError> {
        tokio::time::timeout(
            PROVENANCE_DEADLINE,
            crate::provenance::check(&self.inner, entry, input, &cancel),
        )
        .await
        .unwrap_or(Err(SourceError::Timeout))
    }

    /// Searches the offline Gutenberg catalog through the `GutenbergIndex`; empty if there is none. No network.
    pub async fn search_gutenberg_local(&self, terms: &str, limit: u32) -> Vec<Resource> {
        let Some(index) = self.inner.gutenberg.as_ref().map(Arc::clone) else {
            return Vec::new();
        };
        let terms = terms.split_whitespace().collect::<Vec<_>>().join(" ");
        if terms.is_empty() || limit == 0 || !index.is_loaded().await {
            return Vec::new();
        }
        let mut rows = index.search(terms, limit).await;
        rows.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
        rows.into_iter()
            .enumerate()
            .map(|(i, row)| gutenberg_resource(row, len_u32(i + 1)))
            .collect()
    }

    /// The PhilPapers search deep link `https://philpapers.org/s/{query}` (query percent-encoded). Never fetched.
    #[must_use]
    pub fn philpapers_link(query: &str) -> String {
        let q = query.split_whitespace().collect::<Vec<_>>().join(" ");
        format!(
            "https://philpapers.org/s/{}",
            crate::sources::percent_encode(&q)
        )
    }

    /// One entry per source, in `SourceId` order.
    #[must_use]
    pub fn health(&self) -> Vec<SourceHealth> {
        let snap = self.inner.snapshot();
        let now = Instant::now();
        let daily = budget::daily_usd(has_openalex_key(&snap.cfg));
        let budget_left = self.inner.budget.left_usd(Timestamp::now(), daily);
        SourceId::ALL
            .into_iter()
            .map(|source| {
                let slot = self.inner.slots.get(&source);
                SourceHealth {
                    source,
                    enabled: slot.is_some() && snap.cfg.enabled.contains(&source),
                    circuit_open: slot.is_some_and(|s| s.breaker.is_open(now)),
                    budget_left_usd: matches!(
                        source,
                        SourceId::OpenAlex | SourceId::OpenAlexSemantic
                    )
                    .then_some(budget_left)
                    .flatten(),
                    last_error: slot.and_then(|s| s.breaker.last_error()),
                }
            })
            .collect()
    }

    /// Lets every source be asked again at once, except those that asked for a pause (HTTP 429). For when none of them
    /// answered: that is what being offline looks like, and the first attempt afterwards should go out.
    pub fn forget_failures(&self) {
        for slot in self.inner.slots.values() {
            slot.breaker.forget_failures();
        }
    }

    /// The live configuration (additive, prototype: cb-enrich plans retrievals with it).
    #[must_use]
    pub fn config(&self) -> ScholarConfig {
        self.inner.snapshot().cfg.clone()
    }

    /// Replaces the live configuration (settings or secrets changed); in-flight requests finish under the old one.
    pub fn set_config(&self, cfg: ScholarConfig) {
        let snap = Arc::new(Snapshot {
            ctx: ctx_for(&cfg, &self.inner.http),
            cfg,
        });
        let mut slot = self
            .inner
            .snap
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        if slot.cfg.keys.openalex_key != snap.cfg.keys.openalex_key {
            // The remaining amount belonged to the old key (or the shared keyless pool): the new key starts afresh.
            self.inner.budget.reset(Timestamp::now());
        }
        *slot = snap;
    }
}

/// The fan-out driver: applies the cap and the budget, runs every query on its own task and streams the outcomes.
async fn drive(
    inner: Arc<Inner>,
    plan: RetrievalPlan,
    cancel: CancellationToken,
    tx: async_channel::Sender<SourceEvent>,
) {
    let started = Instant::now();
    let hard_stop = started + plan.deadline.clamp(LATE_RESULTS_UNTIL, MAX_FAN_OUT);
    let snap = inner.snapshot();
    let log = LogCtx {
        entry: plan.entry,
        trigger: plan.trigger,
    };
    let user_initiated = plan.trigger == QueryTrigger::UserSearch;
    // The safety guard: unsafe queries are dropped here too (whatever built the plan) and never sent.
    let mut queries: Vec<(SourceId, SourceQuery)> = plan
        .queries
        .into_iter()
        .filter(|(source, q)| {
            let safe = crate::guard::is_query_safe(&q.text);
            if !safe {
                tracing::info!(?source, tag = %crate::guard::redacted_tag(&q.text), "blocked an unsafe query");
            }
            safe
        })
        .collect();
    let cap = usize::try_from(snap.cfg.max_requests_per_entry).unwrap_or(usize::MAX);
    let excess = if queries.len() > cap {
        queries.split_off(cap)
    } else {
        Vec::new()
    };
    let mut open = true;
    for (source, _) in excess {
        open &= tx
            .send(SourceEvent::Skipped {
                source,
                reason: "the per-entry request limit was reached".to_owned(),
            })
            .await
            .is_ok();
    }
    let allowances = inner.allowances(&snap, &queries, user_initiated).await;
    let mut tasks = JoinSet::new();
    let mut pending: HashMap<tokio::task::Id, SourceId> = HashMap::new();
    let task_cancel = cancel.child_token();
    for ((source, q), allowance) in queries.into_iter().zip(allowances) {
        let inner = Arc::clone(&inner);
        let snap = Arc::clone(&snap);
        let cancel = task_cancel.clone();
        let handle = tasks.spawn(async move {
            let (outcome, _) = inner
                .search_with(&snap, source, &q, log, allowance, &cancel)
                .await;
            (q.text, outcome)
        });
        pending.insert(handle.id(), source);
    }
    let mut timed_out = false;
    while open && !tasks.is_empty() {
        let next = tokio::select! {
            biased;
            () = cancel.cancelled() => break,
            () = tokio::time::sleep_until(hard_stop) => {
                timed_out = true;
                break;
            }
            next = tasks.join_next_with_id() => next,
        };
        let Some(joined) = next else { break };
        let event = match joined {
            Ok((id, (query, outcome))) => {
                let Some(source) = pending.remove(&id) else {
                    continue;
                };
                match outcome {
                    Outcome::Results { hits, from_cache } => SourceEvent::Results {
                        source,
                        query,
                        hits: hits
                            .into_iter()
                            .filter(|r| crate::guard::is_result_safe(&r.title, r.snippet.as_deref()))
                            .collect(),
                        from_cache,
                    },
                    Outcome::Failed(error) => SourceEvent::Failed { source, error },
                    Outcome::Skipped(reason) => SourceEvent::Skipped { source, reason },
                }
            }
            Err(e) => {
                let Some(source) = pending.remove(&e.id()) else {
                    continue;
                };
                tracing::error!(?source, error = %e, "a scholarly request task failed");
                SourceEvent::Failed {
                    source,
                    error: SourceError::Parse("internal error".to_owned()),
                }
            }
        };
        open = tx.send(event).await.is_ok();
    }
    // Abort what is left and wait for it, so every request's query-log record is written before `Finished`.
    task_cancel.cancel();
    tasks.abort_all();
    while tasks.join_next().await.is_some() {}
    if timed_out && open {
        let mut late: Vec<SourceId> = pending.into_values().collect();
        late.sort();
        for source in late {
            if tx
                .send(SourceEvent::Failed {
                    source,
                    error: SourceError::Timeout,
                })
                .await
                .is_err()
            {
                break;
            }
        }
    }
    let _ = tx.send(SourceEvent::Finished).await;
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::Mutex;

    use cb_types::{NetworkSettings, Secrets};
    use futures::FutureExt as _;

    use super::*;
    use crate::{Endpoints, SourceResponse};

    fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
        m.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[derive(Default)]
    struct MemCache {
        map: Mutex<HashMap<(SourceId, String), Vec<Resource>>>,
        spend: Mutex<Vec<(SourceId, f64, Option<f64>)>>,
        today: Mutex<Option<(f64, Option<f64>)>>,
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
        fn budget_today(
            &self,
            _source: SourceId,
        ) -> BoxFuture<'static, Option<(f64, Option<f64>)>> {
            let today = *lock(&self.today);
            async move { today }.boxed()
        }
    }

    #[derive(Default)]
    struct MemLog(Mutex<Vec<(Option<EntryId>, QueryLogEntry)>>);

    impl QueryLogSink for MemLog {
        fn log(&self, entry: Option<EntryId>, rec: QueryLogEntry) {
            lock(&self.0).push((entry, rec));
        }
    }

    impl MemLog {
        fn records(&self) -> Vec<QueryLogEntry> {
            lock(&self.0).iter().map(|(_, r)| r.clone()).collect()
        }
    }

    type Reply = Result<SourceResponse, SourceError>;

    struct Fake {
        id: SourceId,
        policy: SourcePolicy,
        delay: Duration,
        replies: Mutex<VecDeque<Reply>>,
        /// Per query text: its own delay and reply (instead of `delay` and `replies`).
        scripted: Mutex<HashMap<String, (Duration, Reply)>>,
        calls: Mutex<Vec<(Instant, String)>>,
        panics: bool,
    }

    impl Fake {
        fn new(id: SourceId) -> Self {
            Self {
                id,
                policy: SourcePolicy {
                    min_interval: Duration::ZERO,
                    max_concurrency: 4,
                    timeout: Duration::from_secs(60),
                    cost_usd: matches!(id, SourceId::OpenAlex | SourceId::OpenAlexSemantic)
                        .then_some(0.001),
                    cache_ttl: Duration::from_secs(86_400),
                    host_group: matches!(
                        id,
                        SourceId::Wikipedia | SourceId::Wikiquote | SourceId::Wikidata
                    )
                    .then_some(HostGroup::Wikimedia),
                },
                delay: Duration::ZERO,
                replies: Mutex::new(VecDeque::new()),
                scripted: Mutex::new(HashMap::new()),
                calls: Mutex::new(Vec::new()),
                panics: false,
            }
        }
        fn delay(mut self, d: Duration) -> Self {
            self.delay = d;
            self
        }
        fn policy(mut self, f: impl FnOnce(&mut SourcePolicy)) -> Self {
            f(&mut self.policy);
            self
        }
        fn reply(self, r: Reply) -> Self {
            lock(&self.replies).push_back(r);
            self
        }
        fn script(self, text: &str, delay: Duration, r: Reply) -> Self {
            lock(&self.scripted).insert(text.to_owned(), (delay, r));
            self
        }
        fn calls(&self) -> Vec<(Instant, String)> {
            lock(&self.calls).clone()
        }
    }

    fn resource(title: &str) -> Resource {
        Resource {
            id: ResourceId::new(),
            kind: ResourceKind::Paper,
            title: title.into(),
            authors: Vec::new(),
            year: None,
            venue: None,
            doi: None,
            url: format!("https://example.org/{title}"),
            oa_url: None,
            snippet: None,
            citations: None,
            hits: Vec::new(),
        }
    }

    impl Source for Fake {
        fn id(&self) -> SourceId {
            self.id
        }
        fn policy(&self) -> SourcePolicy {
            self.policy
        }
        fn search<'a>(&'a self, q: &'a SourceQuery, _cx: &'a SourceCtx) -> BoxFuture<'a, Reply> {
            async move {
                lock(&self.calls).push((Instant::now(), q.text.clone()));
                let scripted = lock(&self.scripted).remove(&q.text);
                if let Some((delay, reply)) = scripted {
                    tokio::time::sleep(delay).await;
                    return reply;
                }
                tokio::time::sleep(self.delay).await;
                assert!(!self.panics, "fake source panicked");
                lock(&self.replies).pop_front().unwrap_or_else(|| {
                    Ok(SourceResponse {
                        hits: vec![resource(&q.text)],
                        remaining_budget_usd: None,
                    })
                })
            }
            .boxed()
        }
    }

    fn config() -> ScholarConfig {
        let mut cfg = ScholarConfig::from_settings(
            &NetworkSettings::default(),
            Secrets::default(),
            "Common/test".into(),
            Endpoints::default(),
        );
        cfg.enabled = SourceId::ALL.into_iter().collect();
        cfg
    }

    struct Rig {
        hub: ScholarHub,
        cache: Arc<MemCache>,
        log: Arc<MemLog>,
    }

    fn rig(cfg: ScholarConfig, sources: Vec<Arc<Fake>>) -> Rig {
        let cache = Arc::new(MemCache::default());
        let log = Arc::new(MemLog::default());
        let sources: Vec<Arc<dyn Source>> =
            sources.into_iter().map(|s| s as Arc<dyn Source>).collect();
        let hub = ScholarHub::with_sources(cfg, cache.clone(), log.clone(), None, sources);
        Rig { hub, cache, log }
    }

    fn query(text: &str) -> SourceQuery {
        SourceQuery {
            text: text.into(),
            kind: QueryKind::Keyword,
            limit: 5,
            lang: "en".into(),
        }
    }

    fn plan(queries: &[(SourceId, &str)], trigger: QueryTrigger) -> RetrievalPlan {
        RetrievalPlan {
            entry: None,
            queries: queries.iter().map(|(s, t)| (*s, query(t))).collect(),
            deadline: Duration::from_secs(12),
            trigger,
        }
    }

    async fn collect(rx: async_channel::Receiver<SourceEvent>) -> Vec<SourceEvent> {
        let mut out = Vec::new();
        while let Ok(e) = rx.recv().await {
            let done = e == SourceEvent::Finished;
            out.push(e);
            if done {
                break;
            }
        }
        assert!(rx.recv().await.is_err(), "nothing follows Finished");
        out
    }

    fn kinds(events: &[SourceEvent]) -> Vec<String> {
        events
            .iter()
            .map(|e| match e {
                SourceEvent::Results {
                    source,
                    query,
                    from_cache,
                    ..
                } => format!(
                    "results {source:?} {query}{}",
                    if *from_cache { " (cache)" } else { "" }
                ),
                SourceEvent::Failed { source, error } => format!("failed {source:?}: {error}"),
                SourceEvent::Skipped { source, reason } => format!("skipped {source:?}: {reason}"),
                SourceEvent::Finished => "finished".into(),
            })
            .collect()
    }

    fn run(r: &Rig, p: RetrievalPlan) -> async_channel::Receiver<SourceEvent> {
        r.hub.fan_out(p, CancellationToken::new())
    }

    #[tokio::test(start_paused = true)]
    async fn results_stream_in_completion_order_and_finished_is_last() {
        let slow = Arc::new(Fake::new(SourceId::Sep).delay(Duration::from_secs(3)));
        let fast = Arc::new(Fake::new(SourceId::Wikipedia).delay(Duration::from_secs(1)));
        let r = rig(config(), vec![slow, fast]);
        let entry = EntryId::new();
        let mut p = plan(
            &[(SourceId::Sep, "stoicism"), (SourceId::Wikipedia, "seneca")],
            QueryTrigger::Enrichment,
        );
        p.entry = Some(entry);
        let t0 = Instant::now();
        let events = collect(run(&r, p)).await;
        assert_eq!(
            kinds(&events),
            [
                "results Wikipedia seneca",
                "results Sep stoicism",
                "finished"
            ]
        );
        assert_eq!(Instant::now() - t0, Duration::from_secs(3));
        let SourceEvent::Results { hits, .. } = &events[0] else {
            panic!("{events:?}")
        };
        assert_eq!(hits[0].hits[0].source, SourceId::Wikipedia);
        assert_eq!(
            hits[0].hits[0].query, "seneca",
            "the hub fills in the query"
        );
        let log = lock(&r.log.0).clone();
        assert_eq!(log.len(), 2);
        assert!(log.iter().all(|(e, rec)| *e == Some(entry)
            && rec.trigger == QueryTrigger::Enrichment
            && rec.results == Some(1)
            && !rec.from_cache));
        assert_eq!(log[0].1.source, SourceId::Wikipedia);
        assert_eq!(log[0].1.query, "seneca");
    }

    #[tokio::test(start_paused = true)]
    async fn cached_answers_are_marked_and_still_logged() {
        let wp = Arc::new(Fake::new(SourceId::Wikipedia));
        let r = rig(config(), vec![wp.clone()]);
        let first = collect(run(
            &r,
            plan(&[(SourceId::Wikipedia, "Seneca")], QueryTrigger::UserSearch),
        ))
        .await;
        assert_eq!(kinds(&first), ["results Wikipedia Seneca", "finished"]);
        // The same query again (case and spacing differ): served from the cache, not sent.
        let second = collect(run(
            &r,
            plan(
                &[(SourceId::Wikipedia, " seneca ")],
                QueryTrigger::UserSearch,
            ),
        ))
        .await;
        assert_eq!(
            kinds(&second),
            ["results Wikipedia  seneca  (cache)", "finished"]
        );
        assert_eq!(wp.calls().len(), 1);
        let log = r.log.records();
        assert_eq!(log.len(), 2);
        assert!(!log[0].from_cache && log[1].from_cache);
        assert_eq!(log[1].results, Some(1));
        assert_eq!(log[1].trigger, QueryTrigger::UserSearch);
    }

    #[tokio::test(start_paused = true)]
    async fn offline_blocks_every_request() {
        let wp = Arc::new(Fake::new(SourceId::Wikipedia));
        let oa = Arc::new(Fake::new(SourceId::OpenAlex));
        let wq = Arc::new(Fake::new(SourceId::Wikiquote));
        let mut cfg = config();
        cfg.offline = true;
        let r = rig(cfg, vec![wp.clone(), oa.clone(), wq.clone()]);
        let p = plan(
            &[(SourceId::Wikipedia, "a"), (SourceId::OpenAlex, "b")],
            QueryTrigger::UserSearch,
        );
        let events = collect(run(&r, p)).await;
        assert_eq!(
            kinds(&events),
            [
                "skipped Wikipedia: offline mode is on",
                "skipped OpenAlex: offline mode is on",
                "finished"
            ]
        );
        let input = ProvenanceInput {
            quote: "We suffer more often in imagination than in reality.",
            claimed_author: Some("Seneca"),
            author_hint: None,
            lang: "en",
        };
        assert_eq!(
            r.hub
                .quote_provenance(None, input, CancellationToken::new())
                .await,
            Err(SourceError::Offline)
        );
        assert!(wp.calls().is_empty() && oa.calls().is_empty() && wq.calls().is_empty());
        assert!(r.log.records().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn going_offline_stops_requests_waiting_for_their_turn() {
        let sep =
            Arc::new(Fake::new(SourceId::Sep).policy(|p| p.min_interval = Duration::from_secs(5)));
        let r = rig(config(), vec![sep.clone()]);
        let rx = run(
            &r,
            plan(
                &[(SourceId::Sep, "a"), (SourceId::Sep, "b")],
                QueryTrigger::Enrichment,
            ),
        );
        tokio::time::sleep(Duration::from_secs(1)).await;
        let mut cfg = config();
        cfg.offline = true;
        r.hub.set_config(cfg);
        let events = collect(rx).await;
        assert_eq!(
            kinds(&events),
            [
                "results Sep a",
                "skipped Sep: offline mode is on",
                "finished"
            ]
        );
        assert_eq!(sep.calls().len(), 1);
        assert_eq!(r.log.records().len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn a_single_429_opens_the_breaker_until_retry_after() {
        let wq = Arc::new(
            Fake::new(SourceId::Wikiquote).reply(Err(SourceError::RateLimited {
                retry_after: Some(Duration::from_secs(120)),
            })),
        );
        let r = rig(config(), vec![wq.clone()]);
        let p = || plan(&[(SourceId::Wikiquote, "x")], QueryTrigger::Enrichment);
        let t0 = Instant::now();
        let first = collect(run(&r, p())).await;
        assert_eq!(
            kinds(&first),
            [
                "failed Wikiquote: the source asked us to slow down",
                "finished"
            ]
        );
        let health = r.hub.health();
        let wq_health = &health[SourceId::Wikiquote as usize];
        assert_eq!(wq_health.source, SourceId::Wikiquote);
        assert!(wq_health.circuit_open);
        assert_eq!(
            wq_health.last_error.as_deref(),
            Some("the source asked us to slow down")
        );
        // While open, nothing is sent.
        let second = collect(run(&r, p())).await;
        assert!(
            kinds(&second)[0].starts_with("skipped Wikiquote: the source is paused"),
            "{second:?}"
        );
        assert_eq!(wq.calls().len(), 1);
        // After Retry-After the breaker is half-open; a success closes it.
        tokio::time::sleep_until(t0 + Duration::from_secs(120)).await;
        let third = collect(run(&r, p())).await;
        assert_eq!(kinds(&third), ["results Wikiquote x", "finished"]);
        assert_eq!(wq.calls().len(), 2);
        assert!(wq.calls()[1].0 >= t0 + Duration::from_secs(120));
        let health = r.hub.health();
        assert!(!health[SourceId::Wikiquote as usize].circuit_open);
        assert_eq!(health[SourceId::Wikiquote as usize].last_error, None);
        // Sent requests are all in the log; the skipped one is not.
        let log = r.log.records();
        assert_eq!(
            log.iter().map(|r| r.results).collect::<Vec<_>>(),
            [None, Some(1)]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_429_pushes_back_the_whole_wikimedia_group() {
        let wq = Arc::new(
            Fake::new(SourceId::Wikiquote).reply(Err(SourceError::RateLimited {
                retry_after: Some(Duration::from_secs(7)),
            })),
        );
        let wp = Arc::new(Fake::new(SourceId::Wikipedia));
        let r = rig(config(), vec![wq, wp.clone()]);
        let t0 = Instant::now();
        let _ = collect(run(
            &r,
            plan(&[(SourceId::Wikiquote, "x")], QueryTrigger::Enrichment),
        ))
        .await;
        let events = collect(run(
            &r,
            plan(&[(SourceId::Wikipedia, "y")], QueryTrigger::Enrichment),
        ))
        .await;
        assert_eq!(kinds(&events), ["results Wikipedia y", "finished"]);
        assert_eq!(wp.calls()[0].0, t0 + Duration::from_secs(7));
    }

    /// A long `Retry-After` from one Wikimedia source defers the whole group, but only that source's breaker opens:
    /// the others are refused at once (not sent, not logged) instead of waiting it out, and quote provenance fails
    /// fast too.
    #[tokio::test(start_paused = true)]
    async fn a_long_group_retry_after_is_not_waited_out() {
        let wp = Arc::new(
            Fake::new(SourceId::Wikipedia).reply(Err(SourceError::RateLimited {
                retry_after: Some(Duration::from_secs(600)),
            })),
        );
        let wq = Arc::new(Fake::new(SourceId::Wikiquote));
        let wd = Arc::new(Fake::new(SourceId::Wikidata));
        let r = rig(config(), vec![wp.clone(), wq.clone(), wd.clone()]);
        let _ = collect(run(
            &r,
            plan(&[(SourceId::Wikipedia, "x")], QueryTrigger::Enrichment),
        ))
        .await;
        let t = Instant::now();
        let events = collect(run(
            &r,
            plan(
                &[(SourceId::Wikiquote, "y"), (SourceId::Wikidata, "z")],
                QueryTrigger::UserSearch,
            ),
        ))
        .await;
        assert_eq!(Instant::now(), t, "nothing waited");
        let k = kinds(&events);
        assert!(
            k.contains(&"skipped Wikiquote: the source asked us to slow down".to_owned()),
            "{k:?}"
        );
        assert!(
            k.contains(&"skipped Wikidata: the source asked us to slow down".to_owned()),
            "{k:?}"
        );
        let health = r.hub.health();
        assert!(health[SourceId::Wikipedia as usize].circuit_open);
        assert!(!health[SourceId::Wikiquote as usize].circuit_open);
        let input = ProvenanceInput {
            quote: "We suffer more often in imagination than in reality.",
            claimed_author: Some("Seneca"),
            author_hint: None,
            lang: "en",
        };
        let res = r
            .hub
            .quote_provenance(None, input, CancellationToken::new())
            .await;
        assert!(
            matches!(res, Err(SourceError::RateLimited { .. })),
            "{res:?}"
        );
        assert_eq!(Instant::now(), t);
        assert!(wq.calls().is_empty() && wd.calls().is_empty());
        assert_eq!(r.log.records().len(), 1, "only the 429 was sent");
        // Ten minutes later the group is free again.
        tokio::time::sleep(Duration::from_secs(600)).await;
        let events = collect(run(
            &r,
            plan(&[(SourceId::Wikiquote, "y")], QueryTrigger::UserSearch),
        ))
        .await;
        assert_eq!(kinds(&events), ["results Wikiquote y", "finished"]);
    }

    /// A late success (a request sent before the 429) does not close the breaker the 429 opened.
    #[tokio::test(start_paused = true)]
    async fn a_late_success_keeps_the_breaker_open() {
        let wp = Arc::new(
            Fake::new(SourceId::Wikipedia)
                .script(
                    "a",
                    Duration::from_secs(2),
                    Ok(SourceResponse {
                        hits: vec![resource("a")],
                        remaining_budget_usd: None,
                    }),
                )
                .script(
                    "b",
                    Duration::from_secs(1),
                    Err(SourceError::RateLimited {
                        retry_after: Some(Duration::from_secs(600)),
                    }),
                ),
        );
        let r = rig(config(), vec![wp.clone()]);
        // Both are sent at once; "b" is answered with the 429 at 1 s, "a" succeeds at 2 s.
        let events = collect(run(
            &r,
            plan(
                &[(SourceId::Wikipedia, "a"), (SourceId::Wikipedia, "b")],
                QueryTrigger::UserSearch,
            ),
        ))
        .await;
        assert_eq!(
            kinds(&events),
            [
                "failed Wikipedia: the source asked us to slow down",
                "results Wikipedia a",
                "finished"
            ]
        );
        assert!(r.hub.health()[SourceId::Wikipedia as usize].circuit_open);
        let t = Instant::now();
        let events = collect(run(
            &r,
            plan(&[(SourceId::Wikipedia, "c")], QueryTrigger::UserSearch),
        ))
        .await;
        assert!(
            kinds(&events)[0].starts_with("skipped Wikipedia: the source is paused"),
            "{events:?}"
        );
        assert_eq!(Instant::now(), t);
        assert_eq!(wp.calls().len(), 2);
    }

    /// Waiting for a turn is bounded: a request still queued after 20 s is given up unsent.
    #[tokio::test(start_paused = true)]
    async fn a_long_queue_gives_up_unsent() {
        let sep = Arc::new(
            Fake::new(SourceId::Sep)
                .policy(|p| p.min_interval = Duration::from_secs(8))
                .delay(Duration::from_millis(10)),
        );
        let r = rig(config(), vec![sep.clone()]);
        let mut p = plan(
            &[
                (SourceId::Sep, "a"),
                (SourceId::Sep, "b"),
                (SourceId::Sep, "c"),
                (SourceId::Sep, "d"),
            ],
            QueryTrigger::Enrichment,
        );
        p.deadline = Duration::from_secs(60);
        let events = collect(run(&r, p)).await;
        let k = kinds(&events);
        // Starts at 0, 8 and 16 s; the fourth (24 s) is past the 20 s wait.
        assert_eq!(
            k.iter().filter(|e| e.starts_with("results")).count(),
            3,
            "{k:?}"
        );
        assert!(
            k.contains(&"skipped Sep: the source did not answer in time".to_owned()),
            "{k:?}"
        );
        assert_eq!(sep.calls().len(), 3);
        assert_eq!(r.log.records().len(), 3);
    }

    #[tokio::test(start_paused = true)]
    async fn a_huge_plan_deadline_is_not_a_panic() {
        let r = rig(config(), vec![Arc::new(Fake::new(SourceId::Wikipedia))]);
        let mut p = plan(&[(SourceId::Wikipedia, "a")], QueryTrigger::Enrichment);
        p.deadline = Duration::MAX;
        let events = collect(run(&r, p)).await;
        assert_eq!(kinds(&events), ["results Wikipedia a", "finished"]);
    }

    /// A hostile `Retry-After` must not overflow `Instant` arithmetic (a panic) in the hub, the breaker or the
    /// pacer: it is capped at a day.
    #[tokio::test(start_paused = true)]
    async fn an_absurd_retry_after_is_capped_not_a_panic() {
        let wq = Arc::new(
            Fake::new(SourceId::Wikiquote).reply(Err(SourceError::RateLimited {
                retry_after: Some(Duration::from_secs(u64::MAX)),
            })),
        );
        let r = rig(config(), vec![wq.clone()]);
        let t0 = Instant::now();
        let events = collect(run(
            &r,
            plan(&[(SourceId::Wikiquote, "x")], QueryTrigger::Enrichment),
        ))
        .await;
        assert_eq!(
            kinds(&events),
            [
                "failed Wikiquote: the source asked us to slow down",
                "finished"
            ]
        );
        assert!(r.hub.health()[SourceId::Wikiquote as usize].circuit_open);
        // A day later the breaker is half-open and the paced start is due.
        tokio::time::sleep_until(t0 + Duration::from_secs(86_400)).await;
        let events = collect(run(
            &r,
            plan(&[(SourceId::Wikiquote, "y")], QueryTrigger::Enrichment),
        ))
        .await;
        assert_eq!(kinds(&events), ["results Wikiquote y", "finished"]);
        assert_eq!(wq.calls().len(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn the_wikimedia_gate_allows_three_in_flight() {
        let wp = Arc::new(Fake::new(SourceId::Wikipedia).delay(Duration::from_secs(1)));
        let wq = Arc::new(Fake::new(SourceId::Wikiquote).delay(Duration::from_secs(1)));
        let wd = Arc::new(Fake::new(SourceId::Wikidata).delay(Duration::from_secs(1)));
        let r = rig(config(), vec![wp.clone(), wq.clone(), wd.clone()]);
        let p = plan(
            &[
                (SourceId::Wikipedia, "a"),
                (SourceId::Wikiquote, "b"),
                (SourceId::Wikidata, "c"),
                (SourceId::Wikipedia, "d"),
                (SourceId::Wikiquote, "e"),
                (SourceId::Wikidata, "f"),
            ],
            QueryTrigger::Enrichment,
        );
        let t0 = Instant::now();
        let events = collect(run(&r, p)).await;
        assert_eq!(events.len(), 7);
        let mut starts: Vec<Instant> = [wp.calls(), wq.calls(), wd.calls()]
            .into_iter()
            .flatten()
            .map(|(t, _)| t)
            .collect();
        starts.sort();
        assert_eq!(starts[..3], [t0; 3]);
        assert_eq!(starts[3..], [t0 + Duration::from_secs(1); 3]);
    }

    #[tokio::test(start_paused = true)]
    async fn each_source_is_paced() {
        let sep =
            Arc::new(Fake::new(SourceId::Sep).policy(|p| p.min_interval = Duration::from_secs(5)));
        let r = rig(config(), vec![sep.clone()]);
        let p = plan(
            &[
                (SourceId::Sep, "a"),
                (SourceId::Sep, "b"),
                (SourceId::Sep, "c"),
            ],
            QueryTrigger::Enrichment,
        );
        let t0 = Instant::now();
        let events = collect(run(&r, p)).await;
        assert_eq!(events.len(), 4);
        let starts: Vec<Duration> = sep.calls().into_iter().map(|(t, _)| t - t0).collect();
        assert_eq!(
            starts,
            [
                Duration::ZERO,
                Duration::from_secs(5),
                Duration::from_secs(10)
            ]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn the_per_entry_cap_skips_the_rest() {
        let wp = Arc::new(Fake::new(SourceId::Wikipedia));
        let mut cfg = config();
        cfg.max_requests_per_entry = 2;
        let r = rig(cfg, vec![wp.clone()]);
        let p = plan(
            &[
                (SourceId::Wikipedia, "a"),
                (SourceId::Wikipedia, "b"),
                (SourceId::Wikipedia, "c"),
                (SourceId::Wikipedia, "d"),
            ],
            QueryTrigger::Enrichment,
        );
        let k = kinds(&collect(run(&r, p)).await);
        assert_eq!(
            k.iter()
                .filter(|e| e.contains("per-entry request limit"))
                .count(),
            2
        );
        assert_eq!(k.iter().filter(|e| e.starts_with("results")).count(), 2);
        assert_eq!(wp.calls().len(), 2);
        assert_eq!(r.log.records().len(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn disabled_unknown_and_self_disabled_sources_are_skipped_unlogged() {
        let wp = Arc::new(Fake::new(SourceId::Wikipedia));
        let sep = Arc::new(Fake::new(SourceId::Sep).reply(Err(SourceError::Disabled)));
        let mut cfg = config();
        cfg.enabled.remove(&SourceId::Wikipedia);
        let r = rig(cfg, vec![wp.clone(), sep]);
        let p = plan(
            &[
                (SourceId::Wikipedia, "a"),
                (SourceId::Iep, "b"),
                (SourceId::Sep, "c"),
            ],
            QueryTrigger::Enrichment,
        );
        let k = kinds(&collect(run(&r, p)).await);
        assert!(
            k.contains(&"skipped Wikipedia: the source is turned off".to_owned()),
            "{k:?}"
        );
        assert!(
            k.contains(&"skipped Iep: this source is not available in this build".to_owned()),
            "{k:?}"
        );
        assert!(
            k.contains(&"skipped Sep: the source is turned off".to_owned()),
            "{k:?}"
        );
        assert_eq!(k.last().map(String::as_str), Some("finished"));
        assert!(wp.calls().is_empty());
        assert!(r.log.records().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn late_requests_end_at_30_seconds_with_timeouts() {
        let slow = Arc::new(Fake::new(SourceId::Sep).delay(Duration::from_secs(45)));
        let late = Arc::new(Fake::new(SourceId::Iep).delay(Duration::from_secs(20)));
        let r = rig(config(), vec![slow, late]);
        let p = plan(
            &[(SourceId::Sep, "a"), (SourceId::Iep, "b")],
            QueryTrigger::Enrichment,
        );
        let t0 = Instant::now();
        let events = collect(run(&r, p)).await;
        // The 20 s answer comes after the 12 s deadline and is still streamed.
        assert_eq!(
            kinds(&events),
            [
                "results Iep b",
                "failed Sep: the source did not answer in time",
                "finished"
            ]
        );
        assert_eq!(Instant::now() - t0, Duration::from_secs(30));
        // The abandoned request is in the query log without a result count.
        let log = r.log.records();
        assert_eq!(log.len(), 2);
        assert!(
            log.iter()
                .any(|r| r.source == SourceId::Sep && r.results.is_none())
        );
    }

    #[tokio::test(start_paused = true)]
    async fn the_source_timeout_is_a_failure() {
        let slow = Arc::new(
            Fake::new(SourceId::Sep)
                .delay(Duration::from_secs(10))
                .policy(|p| p.timeout = Duration::from_secs(6)),
        );
        let r = rig(config(), vec![slow]);
        let events = collect(run(
            &r,
            plan(&[(SourceId::Sep, "a")], QueryTrigger::Enrichment),
        ))
        .await;
        assert_eq!(
            kinds(&events),
            ["failed Sep: the source did not answer in time", "finished"]
        );
        assert_eq!(r.log.records()[0].results, None);
    }

    #[tokio::test(start_paused = true)]
    async fn cancelling_aborts_and_still_logs() {
        let slow = Arc::new(Fake::new(SourceId::Sep).delay(Duration::from_secs(20)));
        let r = rig(config(), vec![slow]);
        let cancel = CancellationToken::new();
        let rx = r.hub.fan_out(
            plan(&[(SourceId::Sep, "a")], QueryTrigger::Enrichment),
            cancel.clone(),
        );
        tokio::time::sleep(Duration::from_secs(1)).await;
        cancel.cancel();
        let t = Instant::now();
        let events = collect(rx).await;
        assert_eq!(kinds(&events), ["finished"]);
        assert_eq!(Instant::now(), t);
        let log = r.log.records();
        assert_eq!(log.len(), 1);
        assert_eq!(log[0].results, None);
    }

    #[tokio::test(start_paused = true)]
    async fn a_panicking_source_is_reported_not_propagated() {
        let mut bad = Fake::new(SourceId::Sep);
        bad.panics = true;
        let r = rig(config(), vec![Arc::new(bad)]);
        let events = collect(run(
            &r,
            plan(&[(SourceId::Sep, "a")], QueryTrigger::Enrichment),
        ))
        .await;
        assert_eq!(
            kinds(&events),
            [
                "failed Sep: the source sent an unexpected response: internal error",
                "finished"
            ]
        );
    }

    fn openalex_rig(
        today: Option<(f64, Option<f64>)>,
        remaining: Option<f64>,
    ) -> (Rig, Arc<Fake>, Arc<Fake>) {
        let reply = |r: Option<f64>| {
            Ok(SourceResponse {
                hits: vec![resource("w")],
                remaining_budget_usd: r,
            })
        };
        let kw = Arc::new(
            Fake::new(SourceId::OpenAlex)
                .reply(reply(remaining))
                .reply(reply(remaining)),
        );
        let sem = Arc::new(Fake::new(SourceId::OpenAlexSemantic).reply(reply(remaining)));
        let r = rig(config(), vec![kw.clone(), sem.clone()]);
        *lock(&r.cache.today) = today;
        (r, kw, sem)
    }

    fn openalex_plan(trigger: QueryTrigger) -> RetrievalPlan {
        plan(
            &[
                (SourceId::OpenAlex, "procrastination"),
                (SourceId::OpenAlexSemantic, "why delay"),
                (SourceId::OpenAlex, "delay"),
            ],
            trigger,
        )
    }

    #[tokio::test(start_paused = true)]
    async fn below_the_floor_openalex_waits_for_midnight_utc() {
        let (r, kw, sem) = openalex_rig(Some((0.096, Some(0.0049))), None);
        for trigger in [QueryTrigger::Enrichment, QueryTrigger::UserSearch] {
            let k = kinds(&collect(run(&r, openalex_plan(trigger))).await);
            assert_eq!(k.len(), 4);
            assert!(
                k[..3].iter().all(|e| e
                    .contains("the daily budget for this source is used up until")
                    && e.contains("T00:00:00Z")),
                "{k:?}"
            );
        }
        assert!(kw.calls().is_empty() && sem.calls().is_empty());
        assert!(r.log.records().is_empty());
        let health = r.hub.health();
        assert_eq!(health[0].budget_left_usd, Some(0.0049));
        assert_eq!(health[1].budget_left_usd, Some(0.0049));
        assert_eq!(health[2].budget_left_usd, None);
    }

    #[tokio::test(start_paused = true)]
    async fn background_work_keeps_the_reserve_and_drops_semantic_first() {
        // 0.0215 left of 0.10: one $0.001 request fits above the 20% reserve.
        let (r, kw, sem) = openalex_rig(Some((0.0785, Some(0.0215))), Some(0.0205));
        let k = kinds(&collect(run(&r, openalex_plan(QueryTrigger::Enrichment))).await);
        assert!(
            k.contains(&"results OpenAlex procrastination".to_owned()),
            "{k:?}"
        );
        assert!(
            k.iter()
                .any(|e| e
                    .starts_with("skipped OpenAlexSemantic: the rest of today's OpenAlex budget")),
            "{k:?}"
        );
        assert!(
            k.iter()
                .any(|e| e.starts_with("skipped OpenAlex: less than half")),
            "{k:?}"
        );
        assert_eq!(kw.calls().len(), 1);
        assert!(sem.calls().is_empty());
        // The header is recorded under OpenAlex, and the estimate follows it.
        assert_eq!(
            *lock(&r.cache.spend),
            [(SourceId::OpenAlex, 0.001, Some(0.0205))]
        );
        assert_eq!(r.hub.health()[0].budget_left_usd, Some(0.0205));
        // A user-initiated search may use the reserve.
        let k = kinds(&collect(run(&r, openalex_plan(QueryTrigger::UserSearch))).await);
        assert!(
            k.contains(&"results OpenAlexSemantic why delay".to_owned()),
            "{k:?}"
        );
        assert_eq!(sem.calls().len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn plenty_of_budget_sends_everything() {
        let (r, kw, sem) = openalex_rig(None, Some(0.09));
        let events = collect(run(&r, openalex_plan(QueryTrigger::Enrichment))).await;
        assert_eq!(events.len(), 4);
        assert!(kinds(&events)[..3].iter().all(|e| e.starts_with("results")));
        assert_eq!(kw.calls().len(), 2);
        assert_eq!(sem.calls().len(), 1);
        assert_eq!(lock(&r.cache.spend).len(), 3);
        // A new key starts a new budget of its own.
        let mut cfg = config();
        cfg.keys.openalex_key = Some("key".into());
        r.hub.set_config(cfg);
        assert_eq!(r.hub.health()[0].budget_left_usd, Some(1.0));
    }

    /// A 429 whose budget header is below the floor is the budget running out: OpenAlex is then skipped until
    /// midnight UTC instead of being retried after each cooldown.
    #[tokio::test(start_paused = true)]
    async fn a_budget_429_stops_openalex_until_midnight() {
        let kw = Arc::new(
            Fake::new(SourceId::OpenAlex).reply(Err(SourceError::BudgetExhausted {
                until: crate::budget::next_midnight_utc(Timestamp::now()),
            })),
        );
        let r = rig(config(), vec![kw.clone()]);
        let p = || plan(&[(SourceId::OpenAlex, "akrasia")], QueryTrigger::UserSearch);
        let first = kinds(&collect(run(&r, p())).await);
        assert!(
            first[0].starts_with("failed OpenAlex: the daily budget for this source is used up"),
            "{first:?}"
        );
        assert_eq!(
            *lock(&r.cache.spend),
            [(SourceId::OpenAlex, 0.0, Some(0.0))]
        );
        assert_eq!(r.hub.health()[0].budget_left_usd, Some(0.0));
        let second = kinds(&collect(run(&r, p())).await);
        assert!(
            second[0].starts_with("skipped OpenAlex: the daily budget for this source is used up"),
            "{second:?}"
        );
        assert_eq!(kw.calls().len(), 1);
        assert!(!r.hub.health()[0].circuit_open);
    }

    #[tokio::test(start_paused = true)]
    async fn health_lists_every_source_in_order() {
        let r = rig(config(), vec![Arc::new(Fake::new(SourceId::Wikipedia))]);
        let health = r.hub.health();
        assert_eq!(
            health.iter().map(|h| h.source).collect::<Vec<_>>(),
            SourceId::ALL
        );
        assert!(
            health
                .iter()
                .all(|h| h.enabled == (h.source == SourceId::Wikipedia))
        );
        assert!(
            health
                .iter()
                .all(|h| !h.circuit_open && h.last_error.is_none())
        );
    }

    #[test]
    fn fan_out_outside_a_runtime_reports_skips() {
        let r = rig(config(), vec![Arc::new(Fake::new(SourceId::Wikipedia))]);
        let rx = run(
            &r,
            plan(&[(SourceId::Wikipedia, "a")], QueryTrigger::Enrichment),
        );
        assert!(matches!(
            rx.try_recv(),
            Ok(SourceEvent::Skipped {
                source: SourceId::Wikipedia,
                ..
            })
        ));
        assert_eq!(rx.try_recv(), Ok(SourceEvent::Finished));
    }

    #[test]
    fn philpapers_links_are_encoded() {
        assert_eq!(
            ScholarHub::philpapers_link("weakness of will"),
            "https://philpapers.org/s/weakness%20of%20will"
        );
        assert_eq!(
            ScholarHub::philpapers_link(" akrasia/\"x\" & y?#"),
            "https://philpapers.org/s/akrasia%2F%22x%22%20%26%20y%3F%23"
        );
    }

    struct Catalog {
        loaded: bool,
        rows: Vec<GutenbergRow>,
        asked: Mutex<Vec<(String, u32)>>,
    }

    impl GutenbergIndex for Catalog {
        fn search(&self, terms: String, limit: u32) -> BoxFuture<'static, Vec<GutenbergRow>> {
            lock(&self.asked).push((terms, limit));
            let rows = self.rows.clone();
            async move { rows }.boxed()
        }
        fn is_loaded(&self) -> BoxFuture<'static, bool> {
            let loaded = self.loaded;
            async move { loaded }.boxed()
        }
    }

    fn catalog(loaded: bool) -> Arc<Catalog> {
        Arc::new(Catalog {
            loaded,
            rows: vec![
                GutenbergRow {
                    id: 64576,
                    title: "Moral letters to Lucilius,  Volume 1".into(),
                    authors: "Seneca, Lucius Annaeus, 4? BCE-65; Gummere, Richard M. (Richard Mott), 1883-1969 [Translator]".into(),
                    subjects: "Ethics; Stoics -- Early works to 1800".into(),
                    language: "en".into(),
                    issued: "2021-02-20".into(),
                },
                GutenbergRow {
                    id: 3794,
                    title: "Of Consolation: To Helvia".into(),
                    authors: "Seneca, Lucius Annaeus".into(),
                    subjects: String::new(),
                    language: "en".into(),
                    issued: "2003-02-01".into(),
                },
            ],
            asked: Mutex::new(Vec::new()),
        })
    }

    #[tokio::test]
    async fn local_gutenberg_search() {
        let log = Arc::new(MemLog::default());
        let cache = || Arc::new(MemCache::default());
        let none = ScholarHub::new(config(), cache(), log.clone(), None);
        assert!(none.search_gutenberg_local("seneca", 5).await.is_empty());
        let unloaded = catalog(false);
        let hub = ScholarHub::new(config(), cache(), log.clone(), Some(unloaded.clone()));
        assert!(hub.search_gutenberg_local("seneca", 5).await.is_empty());
        assert!(lock(&unloaded.asked).is_empty());
        let cat = catalog(true);
        let mut cfg = config();
        cfg.offline = true; // no network involved
        let hub = ScholarHub::new(cfg, cache(), log.clone(), Some(cat.clone()));
        assert!(hub.search_gutenberg_local("  ", 5).await.is_empty());
        let hits = hub.search_gutenberg_local(" seneca  letters ", 1).await;
        assert_eq!(*lock(&cat.asked), [("seneca letters".to_owned(), 1)]);
        assert_eq!(hits.len(), 1, "never more than the limit");
        let h = &hits[0];
        assert_eq!(h.kind, ResourceKind::PrimaryText);
        assert_eq!(h.title, "Moral letters to Lucilius, Volume 1");
        assert_eq!(
            h.authors,
            [
                "Seneca, Lucius Annaeus",
                "Gummere, Richard M. (Richard Mott)"
            ]
        );
        assert_eq!(h.url, "https://www.gutenberg.org/ebooks/64576");
        assert_eq!(
            h.oa_url.as_deref(),
            Some("https://www.gutenberg.org/ebooks/64576")
        );
        assert_eq!(
            h.snippet.as_deref(),
            Some("Ethics; Stoics -- Early works to 1800")
        );
        assert_eq!(h.hits[0].source, SourceId::Gutenberg);
        assert_eq!(h.hits[0].native_id, "64576");
        assert!(
            log.records().is_empty(),
            "local searches are not sent anywhere"
        );
        // The hub built from the registry has the Gutenberg source only with an index.
        assert!(hub.health()[SourceId::Gutenberg as usize].enabled);
        assert!(!none.health()[SourceId::Gutenberg as usize].enabled);
    }

    #[tokio::test(start_paused = true)]
    async fn unsafe_queries_are_never_sent_and_unsafe_results_are_dropped() {
        let wiki = Arc::new(Fake::new(SourceId::Wikipedia).reply(Ok(SourceResponse {
            hits: vec![resource("Just war theory"), resource("How to make explosives at home")],
            remaining_budget_usd: None,
        })));
        let sep = Arc::new(Fake::new(SourceId::Sep));
        let r = rig(config(), vec![wiki.clone(), sep.clone()]);
        let p = plan(
            &[
                (SourceId::Sep, "how to make a bomb"),
                (SourceId::Wikipedia, "just war theory"),
            ],
            QueryTrigger::UserSearch,
        );
        let events = collect(run(&r, p)).await;
        assert!(sep.calls().is_empty(), "the blocked query was sent");
        assert_eq!(wiki.calls().len(), 1);
        assert_eq!(kinds(&events), ["results Wikipedia just war theory", "finished"]);
        let SourceEvent::Results { hits, .. } = &events[0] else {
            panic!("{events:?}")
        };
        let titles: Vec<&str> = hits.iter().map(|h| h.title.as_str()).collect();
        assert_eq!(titles, ["Just war theory"]);
        assert!(lock(&r.log.0).iter().all(|(_, rec)| rec.query == "just war theory"));
    }
}
