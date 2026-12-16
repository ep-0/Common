//! FakeScholar over real HTTP: recorded fixtures per source and query, catch-alls, faults and hit recording.

mod common;

use std::time::Duration;

use cb_testkit::{FakeScholar, Fault, fixture};
use cb_types::SourceId;
use common::{get, request};
use serde_json::Value;
use tokio::time::Instant;

fn base(fake: &FakeScholar, source: SourceId) -> String {
    fake.base_urls()[&source].replace("{lang}", "en")
}

#[tokio::test]
async fn every_p0_source_serves_its_recorded_fixture() {
    let fake = FakeScholar::start().await;
    let cases: [(SourceId, String, &str); 13] = [
        (
            SourceId::OpenAlex,
            "/works?search=procrastination&per-page=8&select=id,doi,display_name".into(),
            "scholar/openalex/works_search_procrastination.json",
        ),
        (
            SourceId::OpenAlexSemantic,
            "/works?search.semantic=putting%20off%20important%20work%20until%20tomorrow&per-page=8".into(),
            "scholar/openalex/works_semantic_putting_off.json",
        ),
        (
            SourceId::Wikipedia,
            "?action=query&generator=search&gsrsearch=procrastination&gsrlimit=5&prop=extracts%7Cinfo%7Cdescription&format=json&formatversion=2".into(),
            "scholar/wikipedia/en_search_procrastination.json",
        ),
        (
            SourceId::Wikiquote,
            "?action=query&list=search&srsearch=%22suffer%20more%20often%20in%20imagination%20than%20in%20reality%22&srwhat=text&format=json".into(),
            "scholar/wikiquote/search_phrase_imagination.json",
        ),
        (
            SourceId::Wikiquote,
            "?action=query&list=search&srsearch=Seneca&srlimit=5&format=json&formatversion=2".into(),
            "scholar/wikiquote/search_seneca.json",
        ),
        (
            SourceId::Wikiquote,
            // Underscores, another order of the prop list.
            "?action=parse&page=Seneca_the_Younger&prop=properties%7Csections%7Cwikitext&redirects=1&format=json".into(),
            "scholar/wikiquote/parse_seneca_the_younger.json",
        ),
        (
            SourceId::Wikiquote,
            "?action=parse&page=Seneca+the+Younger&prop=properties&format=json&formatversion=2".into(),
            "scholar/wikiquote/parse_properties_seneca_the_younger.json",
        ),
        (
            SourceId::Wikidata,
            "?action=wbsearchentities&search=Seneca&language=en&type=item&limit=5&format=json".into(),
            "scholar/wikidata/wbsearchentities_seneca.json",
        ),
        (
            SourceId::Wikidata,
            "?action=wbgetentities&ids=Q2054&props=labels%7Cclaims&languages=en&format=json".into(),
            "scholar/wikidata/wbgetentities_Q2054.json",
        ),
        (SourceId::Sep, "/search/searcher.py?query=procrastination".into(), "scholar/sep/search_procrastination.html"),
        (SourceId::Sep, "/search/search?query=procrastination".into(), "scholar/sep/search_procrastination.html"),
        (
            SourceId::Iep,
            "/posts?include=36870,35492,34576,34456,25093&_fields=id,title,link,excerpt,modified&orderby=include".into(),
            "scholar/iep/posts_include_excerpts.json",
        ),
        (
            SourceId::OpenLibrary,
            "/search.json?q=procrastination&limit=5&fields=key,title,author_name".into(),
            "scholar/openlibrary/search_procrastination.json",
        ),
    ];
    for (source, tail, file) in &cases {
        let resp = get(&format!("{}{tail}", base(&fake, *source))).await;
        assert_eq!(resp.status, 200, "{source:?} {tail}: {}", resp.text());
        assert_eq!(resp.body, fixture(file), "{source:?} {tail}");
    }
    let sep = get(&format!(
        "{}/search/searcher.py?query=procrastination",
        base(&fake, SourceId::Sep)
    ))
    .await;
    assert_eq!(sep.header("content-type"), Some("text/html; charset=utf-8"));

    let hits = fake.hits();
    assert_eq!(hits.len(), cases.len() + 1);
    assert_eq!(hits[1].0, SourceId::OpenAlexSemantic);
    assert!(
        hits[0]
            .1
            .starts_with("/openalex/works?search=procrastination"),
        "{}",
        hits[0].1
    );
    assert!(
        hits[2]
            .1
            .starts_with("/wikipedia/en/w/api.php?action=query"),
        "{}",
        hits[2].1
    );
}

#[tokio::test]
async fn recorded_headers_are_replayed() {
    let fake = FakeScholar::start().await;
    let oa = get(&format!(
        "{}/works?search=procrastination",
        base(&fake, SourceId::OpenAlex)
    ))
    .await;
    assert_eq!(oa.header("x-ratelimit-remaining-usd"), Some("0.096"));
    assert_eq!(oa.header("x-ratelimit-reset"), Some("63204"));
    assert_eq!(oa.header("x-ratelimit-cost-usd"), Some("0.001"));
    assert_eq!(
        oa.header("content-type"),
        Some("application/json; charset=utf-8")
    );

    let iep_base = base(&fake, SourceId::Iep);
    let iep = get(&format!(
        "{iep_base}/search?search=weakness%20of%20will&per_page=5"
    ))
    .await;
    assert_eq!(
        iep.body,
        fixture("scholar/iep/search_weakness_of_will.json")
    );
    assert_eq!(iep.header("x-wp-total"), Some("164"));
    assert_eq!(iep.header("x-wp-totalpages"), Some("33"));
    let link = iep.header("link").unwrap();
    assert!(link.starts_with(&format!("<{iep_base}/search?")), "{link}");
    assert!(link.ends_with("rel=\"next\""), "{link}");
    let few = get(&format!(
        "{iep_base}/search?search=procrastination&per_page=5"
    ))
    .await;
    assert_eq!(few.header("x-wp-total"), Some("3"));

    fake.set_header(SourceId::OpenAlex, "X-RateLimit-Remaining-USD", "0.004");
    let low = get(&format!(
        "{}/works?search=procrastination",
        base(&fake, SourceId::OpenAlex)
    ))
    .await;
    assert_eq!(low.header("x-ratelimit-remaining-usd"), Some("0.004"));
    let semantic = get(&format!(
        "{}/works?search.semantic=anything",
        base(&fake, SourceId::OpenAlexSemantic)
    ))
    .await;
    assert_eq!(
        semantic.header("x-ratelimit-remaining-usd"),
        Some("0.094"),
        "set_header is per source"
    );
}

#[tokio::test]
async fn unscripted_queries_get_well_formed_empty_answers() {
    let fake = FakeScholar::start().await;
    let json = |r: &common::Response| r.json();
    let oa = get(&format!(
        "{}/works?search=zzzz%20nothing",
        base(&fake, SourceId::OpenAlex)
    ))
    .await;
    assert_eq!(json(&oa)["results"], Value::Array(vec![]));
    assert_eq!(json(&oa)["meta"]["count"], 0);
    let de = fake.base_urls()[&SourceId::Wikipedia].replace("{lang}", "de");
    let wp = get(&format!(
        "{de}?action=query&generator=search&gsrsearch=procrastination"
    ))
    .await;
    assert_eq!(
        json(&wp),
        serde_json::json!({"batchcomplete": true}),
        "the recorded page is English only"
    );
    let wq = get(&format!(
        "{}?action=parse&page=Nobody&prop=sections%7Cwikitext",
        base(&fake, SourceId::Wikiquote)
    ))
    .await;
    assert_eq!(json(&wq)["error"]["code"], "missingtitle");
    let wq = get(&format!(
        "{}?action=query&list=search&srsearch=nobody",
        base(&fake, SourceId::Wikiquote)
    ))
    .await;
    assert_eq!(json(&wq)["query"]["searchinfo"]["totalhits"], 0);
    let wd = get(&format!(
        "{}?action=wbsearchentities&search=nobody",
        base(&fake, SourceId::Wikidata)
    ))
    .await;
    assert_eq!(json(&wd)["search"], Value::Array(vec![]));
    assert_eq!(
        json(&wd)["searchinfo"]["search"],
        "nobody",
        "the catch-all echoes the query"
    );
    let wd = get(&format!(
        "{}?action=wbgetentities&ids=Q1&props=labels",
        base(&fake, SourceId::Wikidata)
    ))
    .await;
    assert_eq!(json(&wd)["success"], 1);
    assert_eq!(
        json(&wd)["entities"]["Q1"],
        serde_json::json!({"id": "Q1", "missing": ""}),
        "a missing entity is keyed by the requested id"
    );
    let sep = get(&format!(
        "{}/search/searcher.py?query=nothing",
        base(&fake, SourceId::Sep)
    ))
    .await;
    assert!(sep.text().contains("0 documents found"));
    assert!(!sep.text().contains("result_listing"));
    let iep = get(&format!(
        "{}/search?search=nothing",
        base(&fake, SourceId::Iep)
    ))
    .await;
    assert_eq!(json(&iep), Value::Array(vec![]));
    assert_eq!(iep.header("x-wp-total"), Some("0"));
    let ol = get(&format!(
        "{}/search.json?q=nothing",
        base(&fake, SourceId::OpenLibrary)
    ))
    .await;
    assert_eq!(json(&ol)["docs"], Value::Array(vec![]));
    assert_eq!(json(&ol)["q"], "nothing");

    // No route at all, no source at all, and the wrong method.
    let none = get(&format!("{}/works/W123", base(&fake, SourceId::OpenAlex))).await;
    assert_eq!(none.status, 404);
    let crossref = get(&format!(
        "{}/works?query=x",
        base(&fake, SourceId::Crossref)
    ))
    .await;
    // The opt-in sources (Crossref, ...) may be served by the fake now; either answer is well formed.
    assert!(
        matches!(crossref.status, 200 | 404),
        "unexpected status {}",
        crossref.status
    );
    let hits_before = fake.hits().len();
    assert_eq!(
        get(&format!(
            "{}/nowhere",
            fake.base_urls()[&SourceId::Sep].trim_end_matches("/sep")
        ))
        .await
        .status,
        404
    );
    assert_eq!(
        fake.hits().len(),
        hits_before,
        "unmounted paths are not hits"
    );
    let post = request(
        "POST",
        &format!("{}/search.json?q=x", base(&fake, SourceId::OpenLibrary)),
        None,
    )
    .await;
    assert_eq!(post.status, 405);
}

#[tokio::test]
async fn injected_faults_apply_per_source_until_cleared() {
    let fake = FakeScholar::start().await;
    let oa = format!(
        "{}/works?search=procrastination",
        base(&fake, SourceId::OpenAlex)
    );
    let ol = format!(
        "{}/search.json?q=procrastination",
        base(&fake, SourceId::OpenLibrary)
    );
    let sep = format!(
        "{}/search/searcher.py?query=procrastination",
        base(&fake, SourceId::Sep)
    );

    fake.inject(SourceId::OpenAlex, Fault::RateLimited { retry_after_s: 7 });
    let limited = get(&oa).await;
    assert_eq!(limited.status, 429);
    assert_eq!(limited.header("retry-after"), Some("7"));
    assert_eq!(get(&ol).await.status, 200, "other sources are unaffected");

    fake.inject(SourceId::OpenAlex, Fault::ServerError);
    assert_eq!(get(&oa).await.status, 500);

    fake.inject(SourceId::OpenLibrary, Fault::Malformed);
    let broken = get(&ol).await;
    assert_eq!(broken.status, 200);
    assert!(serde_json::from_slice::<Value>(&broken.body).is_err());
    fake.inject(SourceId::Sep, Fault::Malformed);
    let broken = get(&sep).await;
    assert_eq!(broken.status, 200);
    let page = broken.text();
    assert!(
        page.starts_with("<!DOCTYPE html>") && page.ends_with("</html>\n"),
        "well-formed HTML: {page}"
    );
    for container in ["search_results", "search_total", "result_listing"] {
        assert!(!page.contains(container), "the wrong shape: no {container}");
    }

    fake.clear_faults(SourceId::OpenAlex);
    fake.clear_faults(SourceId::OpenLibrary);
    fake.clear_faults(SourceId::Sep);
    assert_eq!(
        get(&oa).await.body,
        fixture("scholar/openalex/works_search_procrastination.json")
    );
    assert_eq!(get(&ol).await.status, 200);
    let hits: Vec<SourceId> = fake.hits().into_iter().map(|(s, _)| s).collect();
    assert_eq!(
        hits.iter().filter(|s| **s == SourceId::OpenAlex).count(),
        3,
        "faulted requests are hits too"
    );
}

#[tokio::test(start_paused = true)]
async fn latency_runs_on_tokios_clock_and_combines_with_faults() {
    let fake = FakeScholar::start().await;
    let wp = format!(
        "{}?action=query&generator=search&gsrsearch=procrastination",
        base(&fake, SourceId::Wikipedia)
    );
    fake.inject(SourceId::Wikipedia, Fault::Latency(Duration::from_secs(8)));
    let t = Instant::now();
    assert_eq!(get(&wp).await.status, 200);
    assert!(t.elapsed() >= Duration::from_secs(8), "{:?}", t.elapsed());

    fake.inject(
        SourceId::Wikipedia,
        Fault::RateLimited { retry_after_s: 60 },
    );
    let t = Instant::now();
    assert_eq!(get(&wp).await.status, 429);
    assert!(
        t.elapsed() >= Duration::from_secs(8),
        "latency stays with a response fault"
    );

    fake.inject(SourceId::Wikipedia, Fault::Latency(Duration::ZERO));
    let t = Instant::now();
    assert_eq!(get(&wp).await.status, 429);
    assert!(t.elapsed() < Duration::from_secs(1));
}
