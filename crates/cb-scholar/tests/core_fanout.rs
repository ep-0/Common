//! Streaming fan-out against FakeScholar with the hub built from `sources::registry` (§12, §13 scholar-core): one event
//! per planned query and `Finished` last, Wikipedia pages in `index` order, every request in the query log (cached
//! answers too), Offline mode blocks everything, a single 429 opens the breaker, and the OpenAlex budget floor.
//!
//! FakeScholar serves real loopback HTTP, so these tests run on real time (paused time would fire request timeouts
//! while the sockets work); everything here answers in milliseconds.

#[path = "core_support.rs"]
mod support;

use std::collections::BTreeMap;

use cb_scholar::{QueryKind, RetrievalPlan, SourceError, SourceEvent, SourceQuery, plan_retrieval};
use cb_testkit::{FakeScholar, Fault};
use cb_types::{
    Analysis, Domain, Entity, EntityKind, EntryId, EntryKind, ModelProvenance, QueryTrigger,
    ResourceKind, SourceId,
};
use tokio_util::sync::CancellationToken;

use support::{collect, config, of, rig};

fn q(text: &str, kind: QueryKind) -> SourceQuery {
    SourceQuery {
        text: text.into(),
        kind,
        limit: 8,
        lang: "en".into(),
    }
}

fn procrastination_plan(trigger: QueryTrigger) -> RetrievalPlan {
    RetrievalPlan {
        entry: Some(EntryId::new()),
        queries: vec![
            (
                SourceId::Wikipedia,
                q("procrastination", QueryKind::Keyword),
            ),
            (SourceId::OpenAlex, q("procrastination", QueryKind::Keyword)),
            (
                SourceId::OpenAlexSemantic,
                q(
                    "putting off important work until tomorrow",
                    QueryKind::Semantic,
                ),
            ),
        ],
        deadline: std::time::Duration::from_secs(12),
        trigger,
    }
}

fn results(e: &SourceEvent) -> (&[cb_types::Resource], bool) {
    match e {
        SourceEvent::Results {
            hits, from_cache, ..
        } => (hits, *from_cache),
        other => panic!("expected results, got {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fan_out_streams_fixture_results_and_logs_every_request() {
    let fake = FakeScholar::start().await;
    let r = rig(config(&fake));
    let plan = procrastination_plan(QueryTrigger::Enrichment);
    let entry = plan.entry;
    let events = collect(r.hub.fan_out(plan, CancellationToken::new())).await;
    assert_eq!(events.len(), 4, "{events:?}");
    assert_eq!(events.last(), Some(&SourceEvent::Finished));

    let wp = of(&events, SourceId::Wikipedia);
    let (hits, cached) = results(wp[0]);
    assert!(!cached);
    let titles: Vec<&str> = hits.iter().map(|h| h.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "Procrastination",
            "Bedtime procrastination",
            "National Procrastination Week",
            "The Procrastinator",
            "Stop Procrastinating"
        ],
        "pages sorted by index"
    );
    assert!(hits.iter().all(|h| h.kind == ResourceKind::Encyclopedia));
    assert!(hits.iter().all(|h| h.hits[0].query == "procrastination"));

    let (works, _) = results(of(&events, SourceId::OpenAlex)[0]);
    assert_eq!(works.len(), 8);
    assert_eq!(
        works[0].title,
        "Bedtime procrastination: introducing a new area of procrastination"
    );
    assert!(works.iter().all(|w| w.hits[0].source == SourceId::OpenAlex));
    let (semantic, _) = results(of(&events, SourceId::OpenAlexSemantic)[0]);
    assert!(!semantic.is_empty());
    assert!(
        semantic
            .iter()
            .all(|w| w.hits[0].source == SourceId::OpenAlexSemantic)
    );

    // Every request FakeScholar saw is in the query log, with its result count.
    let sent = fake.hits();
    assert_eq!(sent.len(), 3, "{sent:?}");
    // Both OpenAlex searches ask for 8 works with the same projection, authors and abstracts included.
    for (s, path) in &sent {
        if matches!(s, SourceId::OpenAlex | SourceId::OpenAlexSemantic) {
            assert!(
                path.contains("per-page=8")
                    && path.contains("authorships")
                    && path.contains("abstract_inverted_index"),
                "{s:?}: {path}"
            );
        }
    }
    assert!(
        sent.iter()
            .any(|(s, p)| *s == SourceId::OpenAlexSemantic && p.contains("search.semantic=")),
        "{sent:?}"
    );
    let log = r.log.entries();
    assert_eq!(log.len(), 3);
    for (e, rec) in &log {
        assert_eq!(*e, entry);
        assert_eq!(rec.trigger, QueryTrigger::Enrichment);
        assert!(!rec.from_cache);
    }
    let count = |s: SourceId| {
        log.iter()
            .find(|(_, r)| r.source == s)
            .and_then(|(_, r)| r.results)
    };
    assert_eq!(count(SourceId::Wikipedia), Some(5));
    assert_eq!(count(SourceId::OpenAlex), Some(8));
    let semantic_log = log
        .iter()
        .find(|(_, r)| r.source == SourceId::OpenAlexSemantic)
        .unwrap();
    assert_eq!(
        semantic_log.1.query,
        "putting off important work until tomorrow"
    );
    // The OpenAlex budget header was recorded (both OpenAlex sources draw on one budget).
    let spend = support::lock(&r.cache.spend).clone();
    assert_eq!(spend.len(), 2);
    assert!(
        spend
            .iter()
            .all(|(s, cost, _)| *s == SourceId::OpenAlex && *cost == 0.001)
    );
    assert!(spend.iter().any(|(_, _, rem)| *rem == Some(0.096)));

    // The same plan again: every answer comes from the cache, nothing is sent, and all of it is logged.
    let again = collect(r.hub.fan_out(
        procrastination_plan(QueryTrigger::Enrichment),
        CancellationToken::new(),
    ))
    .await;
    assert_eq!(again.len(), 4);
    assert!(again[..3].iter().all(|e| results(e).1), "{again:?}");
    assert_eq!(fake.hits().len(), 3);
    let log = r.log.records();
    assert_eq!(log.len(), 6);
    assert_eq!(log.iter().filter(|r| r.from_cache).count(), 3);
    assert!(log[3..].iter().all(|r| r.results.is_some()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn offline_mode_blocks_every_request() {
    let fake = FakeScholar::start().await;
    let mut cfg = config(&fake);
    cfg.offline = true;
    let r = rig(cfg.clone());
    let events = collect(r.hub.fan_out(
        procrastination_plan(QueryTrigger::UserSearch),
        CancellationToken::new(),
    ))
    .await;
    assert_eq!(events.len(), 4);
    for e in &events[..3] {
        assert!(
            matches!(e, SourceEvent::Skipped { reason, .. } if reason == "offline mode is on"),
            "{e:?}"
        );
    }
    assert!(fake.hits().is_empty());
    assert!(r.log.records().is_empty());
    // Planning is empty offline, too.
    let a = analysis(&[Domain::Philosophy], &[("Seneca", EntityKind::Person)]);
    assert!(
        plan_retrieval(&a, "x", false, true, &cfg)
            .queries
            .is_empty()
    );
    // Going online again lets requests through.
    cfg.offline = false;
    r.hub.set_config(cfg);
    let events = collect(r.hub.fan_out(
        procrastination_plan(QueryTrigger::UserSearch),
        CancellationToken::new(),
    ))
    .await;
    assert!(
        events[..3]
            .iter()
            .all(|e| matches!(e, SourceEvent::Results { .. }))
    );
    assert_eq!(fake.hits().len(), 3);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_single_429_opens_the_breaker() {
    let fake = FakeScholar::start().await;
    fake.inject(
        SourceId::Wikipedia,
        Fault::RateLimited { retry_after_s: 600 },
    );
    let r = rig(config(&fake));
    let plan = |text: &str| RetrievalPlan {
        entry: None,
        queries: vec![(SourceId::Wikipedia, q(text, QueryKind::Keyword))],
        deadline: std::time::Duration::from_secs(12),
        trigger: QueryTrigger::UserSearch,
    };
    let events = collect(r.hub.fan_out(plan("stoicism"), CancellationToken::new())).await;
    assert_eq!(
        events[0],
        SourceEvent::Failed {
            source: SourceId::Wikipedia,
            error: SourceError::RateLimited {
                retry_after: Some(std::time::Duration::from_secs(600))
            }
        }
    );
    let health = r.hub.health();
    let wp = health
        .iter()
        .find(|h| h.source == SourceId::Wikipedia)
        .unwrap();
    assert!(wp.circuit_open);
    // The next query is not sent at all.
    fake.clear_faults(SourceId::Wikipedia);
    let events = collect(r.hub.fan_out(plan("seneca"), CancellationToken::new())).await;
    assert!(
        matches!(&events[0], SourceEvent::Skipped { source: SourceId::Wikipedia, reason }
            if reason.starts_with("the source is paused after repeated failures until")),
        "{events:?}"
    );
    assert_eq!(fake.hits().len(), 1);
    assert_eq!(r.log.records().len(), 1);
    assert_eq!(r.log.records()[0].results, None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn server_errors_and_malformed_answers_fail_cleanly() {
    let fake = FakeScholar::start().await;
    fake.inject(SourceId::OpenAlex, Fault::ServerError);
    fake.inject(SourceId::Wikipedia, Fault::Malformed);
    let r = rig(config(&fake));
    let events = collect(r.hub.fan_out(
        procrastination_plan(QueryTrigger::UserSearch),
        CancellationToken::new(),
    ))
    .await;
    assert!(matches!(
        of(&events, SourceId::OpenAlex)[0],
        SourceEvent::Failed {
            error: SourceError::Http(500),
            ..
        }
    ));
    assert!(matches!(
        of(&events, SourceId::Wikipedia)[0],
        SourceEvent::Failed {
            error: SourceError::Parse(_),
            ..
        }
    ));
    assert!(matches!(
        of(&events, SourceId::OpenAlexSemantic)[0],
        SourceEvent::Results { .. }
    ));
    // Failures are logged without a result count; nothing failed is cached.
    let log = r.log.records();
    assert_eq!(log.len(), 3);
    assert_eq!(log.iter().filter(|r| r.results.is_none()).count(), 2);
    assert_eq!(support::lock(&r.cache.map).len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn below_the_openalex_floor_nothing_is_sent_until_midnight_utc() {
    let fake = FakeScholar::start().await;
    fake.set_header(SourceId::OpenAlex, "X-RateLimit-Remaining-USD", "0.0045");
    let r = rig(config(&fake));
    let one = |text: &str, trigger| RetrievalPlan {
        entry: None,
        queries: vec![(SourceId::OpenAlex, q(text, QueryKind::Keyword))],
        deadline: std::time::Duration::from_secs(12),
        trigger,
    };
    // The first request learns that $0.0045 is left...
    let events = collect(r.hub.fan_out(
        one("procrastination", QueryTrigger::UserSearch),
        CancellationToken::new(),
    ))
    .await;
    assert!(
        matches!(events[0], SourceEvent::Results { .. }),
        "{events:?}"
    );
    // ...so the next ones are skipped, user-initiated or not, until midnight UTC.
    for trigger in [QueryTrigger::UserSearch, QueryTrigger::Enrichment] {
        let events = collect(
            r.hub
                .fan_out(one("akrasia", trigger), CancellationToken::new()),
        )
        .await;
        assert!(
            matches!(&events[0], SourceEvent::Skipped { source: SourceId::OpenAlex, reason }
                if reason.starts_with("the daily budget for this source is used up until")
                    && reason.ends_with("T00:00:00Z")),
            "{events:?}"
        );
    }
    assert_eq!(fake.hits().len(), 1);
    let health = r.hub.health();
    assert_eq!(health[0].budget_left_usd, Some(0.0045));
    assert_eq!(
        *support::lock(&r.cache.spend),
        [(SourceId::OpenAlex, 0.001, Some(0.0045))]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn background_enrichment_keeps_the_reserve_for_user_searches() {
    let fake = FakeScholar::start().await;
    let r = rig(config(&fake));
    // Today's ledger says $0.015 is left of $0.10: below the 20% reserve.
    *support::lock(&r.cache.today) = Some((0.085, Some(0.015)));
    let events = collect(r.hub.fan_out(
        procrastination_plan(QueryTrigger::Enrichment),
        CancellationToken::new(),
    ))
    .await;
    for s in [SourceId::OpenAlex, SourceId::OpenAlexSemantic] {
        assert!(
            matches!(of(&events, s)[0], SourceEvent::Skipped { reason, .. } if reason.contains("kept for your own searches")),
            "{events:?}"
        );
    }
    assert!(matches!(
        of(&events, SourceId::Wikipedia)[0],
        SourceEvent::Results { .. }
    ));
    let events = collect(r.hub.fan_out(
        procrastination_plan(QueryTrigger::UserSearch),
        CancellationToken::new(),
    ))
    .await;
    for s in [SourceId::OpenAlex, SourceId::OpenAlexSemantic] {
        assert!(
            matches!(of(&events, s)[0], SourceEvent::Results { .. }),
            "{events:?}"
        );
    }
}

fn analysis(domains: &[Domain], entities: &[(&str, EntityKind)]) -> Analysis {
    Analysis {
        original_version: 1,
        language: "en".into(),
        kind: EntryKind::Thought,
        title: "On putting things off".into(),
        quote: None,
        entities: entities
            .iter()
            .map(|(n, k)| Entity {
                name: (*n).into(),
                kind: *k,
            })
            .collect(),
        tags: Vec::new(),
        domains: domains.to_vec(),
        keyword_queries: vec!["procrastination".into(), "weakness of will".into()],
        semantic_query: "putting off important work until tomorrow".into(),
        degraded: false,
        provenance: ModelProvenance {
            model: "fake".into(),
            digest: None,
            prompt_id: "analyze".into(),
            prompt_version: 1,
        },
    }
}

/// A routed plan fanned out over every registered source: each planned query gets exactly one event, every request
/// that reached FakeScholar is in the query log, and nothing leaves for a private entry.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_routed_plan_gets_one_event_per_query() {
    let fake = FakeScholar::start().await;
    let cfg = config(&fake);
    let r = rig(cfg.clone());
    let a = analysis(
        &[Domain::Philosophy, Domain::Psychology],
        &[
            ("Seneca", EntityKind::Person),
            ("Akrasia", EntityKind::Concept),
        ],
    );
    let mut plan = plan_retrieval(&a, "I keep putting things off.", false, false, &cfg);
    assert!(plan.queries.len() <= 8);
    plan.entry = Some(EntryId::new());
    let planned: Vec<SourceId> = plan.queries.iter().map(|(s, _)| *s).collect();
    let events = collect(r.hub.fan_out(plan, CancellationToken::new())).await;
    assert_eq!(events.len(), planned.len() + 1, "{events:?}");
    let mut answered: Vec<SourceId> = events
        .iter()
        .filter_map(|e| match e {
            SourceEvent::Results { source, .. }
            | SourceEvent::Failed { source, .. }
            | SourceEvent::Skipped { source, .. } => Some(*source),
            SourceEvent::Finished => None,
        })
        .collect();
    let mut expected = planned.clone();
    answered.sort();
    expected.sort();
    assert_eq!(answered, expected);
    // Every request FakeScholar saw is logged, one record per query (sources that answered locally, such as an
    // unimplemented stub, send nothing and log nothing). IEP is the one source that sends two HTTP requests for one
    // query (the search, then the excerpts of the posts it found, §8.6); its follow-up carries no user text.
    let mut logged: BTreeMap<SourceId, usize> = BTreeMap::new();
    for rec in r.log.sent() {
        *logged.entry(rec.source).or_default() += 1;
    }
    let mut served: BTreeMap<SourceId, usize> = BTreeMap::new();
    for (source, _) in fake.hits() {
        *served.entry(source).or_default() += 1;
    }
    assert_eq!(
        logged.keys().collect::<Vec<_>>(),
        served.keys().collect::<Vec<_>>()
    );
    for (source, &n) in &served {
        let queries = logged.get(source).copied().unwrap_or_default();
        if *source == SourceId::Iep {
            assert!(
                (queries..=2 * queries).contains(&n),
                "{served:?} {logged:?}"
            );
        } else {
            assert_eq!(n, queries, "{source:?}: {served:?} {logged:?}");
        }
    }
    assert!(
        r.log
            .entries()
            .iter()
            .all(|(e, rec)| e.is_some() && rec.trigger == QueryTrigger::Enrichment)
    );
    // A private entry plans nothing and sends nothing.
    let before = fake.hits().len();
    let private = plan_retrieval(&a, "secret", true, false, &cfg);
    let events = collect(r.hub.fan_out(private, CancellationToken::new())).await;
    assert_eq!(events, [SourceEvent::Finished]);
    assert_eq!(fake.hits().len(), before);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hostile_language_tag_cannot_change_the_host() {
    let fake = FakeScholar::start().await;
    let cfg = config(&fake);
    // A hostile language tag from model output must not change the host.
    let plan = RetrievalPlan {
        entry: None,
        queries: vec![(
            SourceId::Wikipedia,
            SourceQuery {
                text: "procrastination".into(),
                kind: QueryKind::Keyword,
                limit: 5,
                lang: "evil.example/".into(),
            },
        )],
        deadline: std::time::Duration::from_secs(12),
        trigger: QueryTrigger::UserSearch,
    };
    let r = rig(cfg);
    let events = collect(r.hub.fan_out(plan, CancellationToken::new())).await;
    assert!(
        matches!(events[0], SourceEvent::Results { .. }),
        "{events:?}"
    );
    let hits = fake.hits();
    assert_eq!(hits.len(), 1);
    assert!(
        hits[0].1.starts_with("/wikipedia/en/w/api.php?"),
        "{hits:?}"
    );
}
