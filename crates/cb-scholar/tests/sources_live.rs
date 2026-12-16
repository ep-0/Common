//! Live checks of the scholar-sources sources against the real services (§12 "one live query per scholarly source"),
//! skipped unless `CB_LIVE_NET=1` (or the design's `CB_IT_NET=1`); never run in CI. They catch drift the fixtures
//! cannot: SEP's search-page markup, the IEP WordPress routes, Open Library's `fields=`, and the opt-in APIs' shapes
//! (the opt-in fixtures are synthesized from the documented shapes, not recorded).
//!
//! One request per source, sequentially, with the production endpoints and `cb_settings::user_agent()`; fixed public
//! topics, so nothing about the user leaves the machine. Semantic Scholar and CORE need the user's keys: they run only
//! when `CB_S2_KEY` / `CB_CORE_KEY` are set, and are otherwise checked to refuse without sending anything.

use std::time::Duration;

use cb_scholar::{Endpoints, QueryKind, Source, SourceCtx, SourceError, SourceQuery, sources};
use cb_types::{Resource, Secrets, SourceId};

fn live() -> bool {
    let on = |name: &str| std::env::var(name).is_ok_and(|v| v == "1");
    if on("CB_LIVE_NET") || on("CB_IT_NET") {
        return true;
    }
    eprintln!("skipped: set CB_LIVE_NET=1 to query the real scholarly APIs");
    false
}

fn key(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|k| !k.trim().is_empty())
}

fn ctx() -> SourceCtx {
    SourceCtx {
        http: reqwest::Client::new(),
        endpoints: Endpoints::default(),
        keys: Secrets {
            openalex_key: None,
            semantic_scholar_key: key("CB_S2_KEY"),
            core_key: key("CB_CORE_KEY"),
        },
        user_agent: cb_settings::user_agent(),
    }
}

fn q(text: &str, kind: QueryKind) -> SourceQuery {
    SourceQuery {
        text: text.into(),
        kind,
        limit: 5,
        lang: "en".into(),
    }
}

async fn ask(
    source: &dyn Source,
    query: &SourceQuery,
    cx: &SourceCtx,
) -> Result<Vec<Resource>, SourceError> {
    let limit = source.policy().timeout + Duration::from_secs(5);
    match tokio::time::timeout(limit, source.search(query, cx)).await {
        Ok(r) => r.map(|resp| resp.hits),
        Err(_) => Err(SourceError::Timeout),
    }
}

fn check(source: SourceId, hits: &[Resource]) {
    assert!(!hits.is_empty(), "{source:?} found nothing");
    assert!(hits.len() <= 5, "{source:?}: {}", hits.len());
    for r in hits {
        assert!(!r.title.trim().is_empty(), "{source:?}: {r:?}");
        // Some journals publish over plain http only (DOAJ full-text links).
        assert!(
            r.url.starts_with("https://") || r.url.starts_with("http://"),
            "{source:?}: {}",
            r.url
        );
        assert!(
            r.snippet
                .as_deref()
                .is_none_or(|s| s.chars().count() <= 300),
            "{source:?}: {:?}",
            r.snippet
        );
        assert_eq!(r.hits[0].source, source);
    }
    eprintln!(
        "{source:?}: {:?}",
        hits.iter().map(|r| r.title.as_str()).collect::<Vec<_>>()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_live_query_per_source() {
    if !live() {
        return;
    }
    let cx = ctx();
    let checks: Vec<(std::sync::Arc<dyn Source>, SourceQuery)> = vec![
        (sources::sep::source(), q("stoicism", QueryKind::Keyword)),
        (sources::iep::source(), q("stoicism", QueryKind::Keyword)),
        (
            sources::openlibrary::source(),
            q("Seneca", QueryKind::Entity),
        ),
        (
            sources::crossref::source(),
            q("stoic virtue ethics", QueryKind::Keyword),
        ),
        (sources::doaj::source(), q("stoicism", QueryKind::Keyword)),
        (
            sources::arxiv::source(),
            q("virtue ethics", QueryKind::Keyword),
        ),
        (
            sources::europepmc::source(),
            q("stoicism resilience", QueryKind::Keyword),
        ),
    ];
    for (source, query) in &checks {
        let id = source.id();
        let hits = ask(source.as_ref(), query, &cx)
            .await
            .unwrap_or_else(|e| panic!("{id:?}: {e}"));
        check(id, &hits);
        match id {
            SourceId::Sep => assert!(
                hits.iter()
                    .all(|r| r.url.starts_with("https://plato.stanford.edu/entries/")),
                "{hits:?}"
            ),
            SourceId::Iep => assert!(hits.iter().any(|r| r.snippet.is_some()), "IEP excerpts"),
            SourceId::OpenLibrary => assert!(
                hits.iter()
                    .any(|r| r.authors.iter().any(|a| a.contains("Seneca"))),
                "{hits:?}"
            ),
            SourceId::Crossref => assert!(hits.iter().all(|r| r.doi.is_some())),
            _ => {}
        }
    }

    // A DOI is a single-work lookup.
    let one = ask(
        sources::crossref::source().as_ref(),
        &q("10.1515/9781400822447-007", QueryKind::Entity),
        &cx,
    )
    .await
    .unwrap();
    assert_eq!(one.len(), 1, "{one:?}");
    assert_eq!(one[0].doi.as_deref(), Some("10.1515/9781400822447-007"));

    for (source, env) in [
        (sources::semantic_scholar::source(), "CB_S2_KEY"),
        (sources::core::source(), "CB_CORE_KEY"),
    ] {
        let id = source.id();
        let got = ask(
            source.as_ref(),
            &q("stoicism virtue", QueryKind::Keyword),
            &cx,
        )
        .await;
        if key(env).is_some() {
            check(id, &got.unwrap_or_else(|e| panic!("{id:?}: {e}")));
        } else {
            eprintln!("{id:?} not queried: set {env} to check it");
            assert_eq!(
                got.unwrap_err(),
                SourceError::Disabled,
                "{id:?} refuses without a key"
            );
        }
    }
}
