//! The scholar-sources sources inside the hub built from `sources::registry` (§13 scholar-sources): SEP sends at
//! most one request per 5 s, opt-in sources are off by default and the keyed ones stay silent without their keys,
//! the Gutenberg source answers from the local index (also in Offline mode, never logged), and the P0 sources of this
//! unit stream results through `fan_out`.

#[path = "sources_support.rs"]
mod support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use cb_scholar::{GutenbergIndex, QueryKind, RetrievalPlan, SourceEvent, SourceQuery};
use cb_testkit::FakeScholar;
use cb_types::{GutenbergRow, QueryTrigger, Secrets, SourceId};
use tokio_util::sync::CancellationToken;

use support::{collect, config, config_all_on, keys, of, q, requests, rig};

fn plan(queries: Vec<(SourceId, SourceQuery)>) -> RetrievalPlan {
    RetrievalPlan {
        entry: None,
        queries,
        deadline: Duration::from_secs(12),
        trigger: QueryTrigger::UserSearch,
    }
}

fn results_of(events: &[SourceEvent], source: SourceId) -> Vec<usize> {
    of(events, source)
        .into_iter()
        .map(|e| match e {
            SourceEvent::Results { hits, .. } => hits.len(),
            other => panic!("{source:?}: {other:?}"),
        })
        .collect()
}

/// SEP's robots.txt crawl-delay: two SEP queries in one plan start at least 5 s apart (real time; FakeScholar is a
/// real loopback server).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sep_sends_at_most_one_request_per_five_seconds() {
    let fake = FakeScholar::start().await;
    let r = rig(config(&fake), None);
    let t0 = Instant::now();
    let events = collect(r.hub.fan_out(
        plan(vec![
            (SourceId::Sep, q("procrastination", QueryKind::Keyword, 5)),
            (SourceId::Sep, q("akrasia", QueryKind::Keyword, 5)),
        ]),
        CancellationToken::new(),
    ))
    .await;
    let elapsed = t0.elapsed();
    assert!(
        elapsed >= Duration::from_millis(4_990),
        "the second SEP request waited for the crawl delay: {elapsed:?}"
    );
    let mut counts = results_of(&events, SourceId::Sep);
    counts.sort_unstable();
    assert_eq!(counts, [0, 5]);
    assert_eq!(requests(&fake, SourceId::Sep).len(), 2);
    // Both requests are in the query log.
    let logged: Vec<String> = r
        .log
        .records()
        .into_iter()
        .filter(|rec| rec.source == SourceId::Sep)
        .map(|rec| rec.query)
        .collect();
    assert_eq!(logged.len(), 2);
    assert!(logged.contains(&"procrastination".to_owned()));
    for e in &events {
        if let SourceEvent::Results { hits, .. } = e {
            for h in hits {
                assert!(
                    h.snippet
                        .as_deref()
                        .is_none_or(|s| s.chars().count() <= 300)
                );
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn opt_in_sources_are_off_by_default() {
    let fake = FakeScholar::start().await;
    // Default settings, but every key set: still nothing is sent.
    let mut cfg = config(&fake);
    cfg.keys = keys(Some("s2-test-key"), Some("core-test-key"));
    let catalog: Arc<dyn GutenbergIndex> = support::MemCatalog::new(true, Vec::new());
    let r = rig(cfg, Some(catalog));
    let opt_in: Vec<SourceId> = SourceId::ALL
        .into_iter()
        .filter(|s| s.is_opt_in())
        .collect();
    assert_eq!(opt_in.len(), 7);
    let queries = opt_in
        .iter()
        .map(|s| (*s, q("stoicism virtue", QueryKind::Keyword, 5)))
        .collect();
    let events = collect(r.hub.fan_out(plan(queries), CancellationToken::new())).await;
    for s in &opt_in {
        let ev = of(&events, *s);
        assert!(
            matches!(ev.as_slice(), [SourceEvent::Skipped { reason, .. }] if reason == "the source is turned off"),
            "{s:?}: {ev:?}"
        );
    }
    assert!(fake.hits().is_empty(), "{:?}", fake.hits());
    assert!(r.log.records().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn turned_on_opt_in_sources_answer_and_keyed_ones_need_keys() {
    let fake = FakeScholar::start().await;
    let queries = || {
        [
            SourceId::Crossref,
            SourceId::SemanticScholar,
            SourceId::Core,
            SourceId::Doaj,
            SourceId::Arxiv,
            SourceId::EuropePmc,
        ]
        .into_iter()
        .map(|s| (s, q("stoicism virtue", QueryKind::Keyword, 5)))
        .collect::<Vec<_>>()
    };

    // Turned on, but no keys: Semantic Scholar and CORE are skipped without a request (and not logged).
    let r = rig(config_all_on(&fake, Secrets::default()), None);
    let events = collect(r.hub.fan_out(plan(queries()), CancellationToken::new())).await;
    for s in [SourceId::SemanticScholar, SourceId::Core] {
        assert!(
            matches!(of(&events, s).as_slice(), [SourceEvent::Skipped { .. }]),
            "{s:?}: {events:?}"
        );
        assert!(requests(&fake, s).is_empty());
    }
    assert_eq!(results_of(&events, SourceId::Crossref), [4]);
    assert_eq!(results_of(&events, SourceId::Doaj), [2]);
    assert_eq!(results_of(&events, SourceId::Arxiv), [2]);
    assert_eq!(results_of(&events, SourceId::EuropePmc), [3]);
    let logged: Vec<SourceId> = r.log.records().iter().map(|rec| rec.source).collect();
    assert_eq!(logged.len(), 4, "{logged:?}");
    assert!(!logged.contains(&SourceId::SemanticScholar) && !logged.contains(&SourceId::Core));

    // With the keys they answer.
    let r = rig(
        config_all_on(&fake, keys(Some("s2-test-key"), Some("core-test-key"))),
        None,
    );
    let events = collect(r.hub.fan_out(
        plan(vec![
            (
                SourceId::SemanticScholar,
                q("stoicism virtue", QueryKind::Keyword, 5),
            ),
            (SourceId::Core, q("stoicism virtue", QueryKind::Keyword, 5)),
        ]),
        CancellationToken::new(),
    ))
    .await;
    assert_eq!(results_of(&events, SourceId::SemanticScholar), [3]);
    assert_eq!(results_of(&events, SourceId::Core), [2]);
    let records = r.log.records();
    assert_eq!(records.len(), 2);
    assert!(records.iter().all(|rec| rec.query == "stoicism virtue"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gutenberg_answers_offline_and_is_never_logged() {
    let fake = FakeScholar::start().await;
    let rows = vec![GutenbergRow {
        id: 2680,
        title: "Meditations".into(),
        authors: "Marcus Aurelius, Emperor of Rome, 121-180".into(),
        subjects: "Stoics; Ethics".into(),
        language: "en".into(),
        issued: "2001-07-01".into(),
    }];
    let catalog: Arc<dyn GutenbergIndex> = support::MemCatalog::new(true, rows);
    let mut cfg = config_all_on(&fake, Secrets::default());
    cfg.offline = true;
    let r = rig(cfg, Some(catalog));
    let events = collect(r.hub.fan_out(
        plan(vec![
            (
                SourceId::Gutenberg,
                q("Marcus Aurelius", QueryKind::Entity, 5),
            ),
            (SourceId::Sep, q("procrastination", QueryKind::Keyword, 5)),
        ]),
        CancellationToken::new(),
    ))
    .await;
    match of(&events, SourceId::Gutenberg).as_slice() {
        [
            SourceEvent::Results {
                hits, from_cache, ..
            },
        ] => {
            assert!(!from_cache);
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].url, "https://www.gutenberg.org/ebooks/2680");
            assert_eq!(
                hits[0].hits[0].query, "Marcus Aurelius",
                "the hub fills in the query"
            );
        }
        other => panic!("{other:?}"),
    }
    // Offline blocks the networked source.
    assert!(matches!(
        of(&events, SourceId::Sep).as_slice(),
        [SourceEvent::Skipped { .. }]
    ));
    assert!(fake.hits().is_empty());
    assert!(r.log.records().is_empty(), "nothing left the machine");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn p0_sources_of_this_unit_stream_through_fan_out() {
    let fake = FakeScholar::start().await;
    let r = rig(config(&fake), None);
    let events = collect(r.hub.fan_out(
        plan(vec![
            (SourceId::Sep, q("procrastination", QueryKind::Keyword, 3)),
            (SourceId::Iep, q("weakness of will", QueryKind::Keyword, 5)),
            (
                SourceId::OpenLibrary,
                q("procrastination", QueryKind::Keyword, 5),
            ),
        ]),
        CancellationToken::new(),
    ))
    .await;
    assert_eq!(results_of(&events, SourceId::Sep), [3]);
    assert_eq!(results_of(&events, SourceId::Iep), [5]);
    assert_eq!(results_of(&events, SourceId::OpenLibrary), [5]);
    // Every result carries its query; the second identical plan is answered from the cache.
    for e in &events {
        if let SourceEvent::Results { query, hits, .. } = e {
            assert!(hits.iter().all(|h| h.hits[0].query == *query));
        }
    }
    let events = collect(r.hub.fan_out(
        plan(vec![(
            SourceId::Iep,
            q("weakness of will", QueryKind::Keyword, 5),
        )]),
        CancellationToken::new(),
    ))
    .await;
    assert!(matches!(
        of(&events, SourceId::Iep).as_slice(),
        [SourceEvent::Results {
            from_cache: true,
            ..
        }]
    ));
    assert_eq!(
        requests(&fake, SourceId::Iep).len(),
        2,
        "search + posts, once"
    );
}
