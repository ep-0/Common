//! Live checks against the real scholarly APIs (§12 "one live query per scholarly source"), skipped unless
//! `CB_LIVE_NET=1` (or the design's `CB_IT_NET=1`); never run in CI. One query per scholar-core source (OpenAlex keyword
//! and `search.semantic`, Wikipedia, Wikiquote, Wikidata) goes through the hub built from `sources::registry`, with the
//! production endpoints and `cb_settings::user_agent()`, plus one quote-provenance check on a quotation whose Wikiquote
//! page is known. They catch API drift the recorded fixtures cannot: request shapes, `select=` fields, `formatversion=2`
//! layouts, Wikiquote's section headings and the OpenAlex budget header.
//!
//! The queries are fixed, public topics; nothing about the user leaves the machine. The two OpenAlex queries spend
//! $0.002 of the shared keyless daily budget. When that budget is already used up (other programs on the same IP spend
//! it too), the OpenAlex checks report it and pass without asserting the response shape.

#[path = "core_support.rs"]
mod support;

use std::time::Duration;

use cb_scholar::{
    Endpoints, ProvenanceInput, QueryKind, RetrievalPlan, ScholarConfig, SourceEvent, SourceQuery,
};
use cb_types::{
    AttributionStatus, NetworkSettings, QueryTrigger, Resource, ResourceKind, Secrets, SourceId,
};
use tokio_util::sync::CancellationToken;

use support::{collect, of, rig};

fn live() -> bool {
    let on = |name: &str| std::env::var(name).is_ok_and(|v| v == "1");
    if on("CB_LIVE_NET") || on("CB_IT_NET") {
        return true;
    }
    eprintln!("skipped: set CB_LIVE_NET=1 to query the real scholarly APIs");
    false
}

/// The production configuration (default sources, keyless).
fn live_config() -> ScholarConfig {
    ScholarConfig::from_settings(
        &NetworkSettings::default(),
        Secrets::default(),
        cb_settings::user_agent(),
        Endpoints::default(),
    )
}

fn q(text: &str, kind: QueryKind, limit: u32) -> SourceQuery {
    SourceQuery {
        text: text.into(),
        kind,
        limit,
        lang: "en".into(),
    }
}

/// The hits of the one event of `source`; `None` when the source was skipped for its budget.
fn hits_of(events: &[SourceEvent], source: SourceId) -> Option<Vec<Resource>> {
    let found = of(events, source);
    assert_eq!(found.len(), 1, "{source:?}: {events:?}");
    match found[0] {
        SourceEvent::Results { hits, .. } => Some(hits.clone()),
        SourceEvent::Skipped { reason, .. } if reason.contains("budget") => {
            eprintln!("{source:?} not checked: {reason}");
            None
        }
        other => panic!("{source:?} did not answer: {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_live_query_per_source() {
    if !live() {
        return;
    }
    let r = rig(live_config());
    let plan = RetrievalPlan {
        entry: None,
        queries: vec![
            (SourceId::Wikipedia, q("Stoicism", QueryKind::Entity, 5)),
            (
                SourceId::OpenAlex,
                q("procrastination", QueryKind::Keyword, 8),
            ),
            (
                SourceId::OpenAlexSemantic,
                q(
                    "Why do people put off important work until tomorrow?",
                    QueryKind::Semantic,
                    8,
                ),
            ),
            (
                SourceId::Wikiquote,
                q(
                    "suffer more often in imagination than in reality",
                    QueryKind::Phrase,
                    5,
                ),
            ),
            (SourceId::Wikidata, q("Seneca", QueryKind::Entity, 5)),
        ],
        deadline: Duration::from_secs(12),
        trigger: QueryTrigger::UserSearch,
    };
    let events = collect(r.hub.fan_out(plan, CancellationToken::new())).await;
    assert_eq!(events.len(), 6, "{events:?}");

    let wp = hits_of(&events, SourceId::Wikipedia).expect("Wikipedia has no budget");
    assert!(!wp.is_empty() && wp.len() <= 5, "{wp:?}");
    assert!(wp[0].title.contains("Stoic"), "{:?}", wp[0].title);
    assert!(wp.iter().all(|h| h.kind == ResourceKind::Encyclopedia
        && h.url.starts_with("https://en.wikipedia.org/wiki/")
        && h.snippet.is_some()));
    let ranks: Vec<u32> = wp.iter().map(|h| h.hits[0].rank).collect();
    assert_eq!(
        ranks,
        (1..=u32::try_from(wp.len()).unwrap()).collect::<Vec<_>>()
    );

    if let Some(works) = hits_of(&events, SourceId::OpenAlex) {
        assert!(!works.is_empty() && works.len() <= 8, "{works:?}");
        assert!(works.iter().any(|w| w.doi.is_some()), "{works:?}");
        assert!(works.iter().any(|w| !w.authors.is_empty()), "{works:?}");
        assert!(
            works.iter().any(|w| w.snippet.is_some()),
            "abstracts rebuilt"
        );
    }
    if let Some(works) = hits_of(&events, SourceId::OpenAlexSemantic) {
        assert!(!works.is_empty() && works.len() <= 8, "{works:?}");
        assert!(
            works.iter().any(|w| !w.authors.is_empty()),
            "semantic search returns the selected authorships: {works:?}"
        );
    }
    // Every OpenAlex answer carried the budget header.
    let spend = support::lock(&r.cache.spend).clone();
    assert!(
        spend
            .iter()
            .all(|(s, _, remaining)| *s == SourceId::OpenAlex && remaining.is_some()),
        "{spend:?}"
    );

    let wq = hits_of(&events, SourceId::Wikiquote).expect("Wikiquote has no budget");
    assert!(wq.iter().any(|h| h.title == "Seneca the Younger"), "{wq:?}");
    let wd = hits_of(&events, SourceId::Wikidata).expect("Wikidata has no budget");
    assert!(wd.iter().any(|h| h.hits[0].native_id == "Q2054"), "{wd:?}");

    // Every request that was sent is in the query log with its result count.
    let log = r.log.records();
    assert_eq!(log.len(), 3 + spend.len(), "{log:?}");
    assert!(log.iter().all(|rec| !rec.from_cache
        && rec.results.is_some()
        && rec.trigger == QueryTrigger::UserSearch));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn live_provenance_of_a_known_quote() {
    if !live() {
        return;
    }
    let r = rig(live_config());
    let a = r
        .hub
        .quote_provenance(
            None,
            ProvenanceInput {
                quote: "\u{201C}We suffer more often in imagination than in reality.\u{201D}",
                claimed_author: Some("Seneca"),
                author_hint: None,
                lang: "en",
            },
            CancellationToken::new(),
        )
        .await
        .expect("the provenance check completes");
    assert_eq!(a.status, AttributionStatus::Verified, "{a:?}");
    assert_eq!(a.found_author.as_deref(), Some("Seneca the Younger"));
    assert_eq!(a.wikidata_qid.as_deref(), Some("Q2054"));
    assert!(
        a.evidence_url
            .as_deref()
            .is_some_and(|u| u.starts_with("https://en.wikiquote.org/wiki/Seneca_the_Younger")),
        "{a:?}"
    );
    assert!(a.similarity >= 0.85);
    let log = r.log.records();
    assert!(!log.is_empty());
    assert!(
        log.iter()
            .all(|rec| rec.trigger == QueryTrigger::Provenance)
    );
}
