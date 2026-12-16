//! Every scholar-sources source against FakeScholar's fixtures (§13 scholar-sources: fixture parsers for each source,
//! SEP 300-character snippets, Open Library fields, opt-in sources gated on keys). Each test calls `Source::search`
//! directly, so it checks the request each source sends (path and query, as FakeScholar received them) as well as the
//! parsed answer and the error mapping. The P0 fixtures (SEP, IEP, Open Library) are recordings; the opt-in ones
//! under `testdata/scholar/optin/` are synthesized in the documented response shapes.

#[path = "sources_support.rs"]
mod support;

use std::sync::Arc;

use cb_scholar::{QueryKind, Source, SourceError, sources};
use cb_testkit::{FakeScholar, Fault};
use cb_types::{GutenbergRow, ResourceKind, Secrets, SourceId};

use support::{ctx, keys, q, requests};

const SNIPPET_MAX: usize = 300;

fn assert_well_formed(source: SourceId, hits: &[cb_types::Resource]) {
    for (i, r) in hits.iter().enumerate() {
        assert!(!r.title.is_empty(), "{source:?}: empty title");
        assert!(
            r.url.starts_with("https://") || r.url.starts_with("http://"),
            "{source:?}: {}",
            r.url
        );
        if let Some(s) = &r.snippet {
            assert!(s.chars().count() <= SNIPPET_MAX, "{source:?}: {s}");
            assert!(!s.contains('<'), "{source:?}: markup left in {s}");
        }
        assert_eq!(r.hits.len(), 1, "{source:?}");
        assert_eq!(r.hits[0].source, source);
        assert_eq!(r.hits[0].rank, u32::try_from(i + 1).expect("a small rank"));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sep_scrapes_the_search_page() {
    let fake = FakeScholar::start().await;
    let cx = ctx(&fake, Secrets::default());
    let sep = sources::sep::source();
    let resp = sep
        .search(&q("procrastination", QueryKind::Keyword, 5), &cx)
        .await
        .unwrap();
    assert_eq!(resp.hits.len(), 5, "cut to the query limit");
    assert_eq!(resp.remaining_budget_usd, None);
    assert_well_formed(SourceId::Sep, &resp.hits);
    let first = &resp.hits[0];
    assert_eq!(first.title, "Dynamic Choice");
    assert_eq!(
        first.url,
        "https://plato.stanford.edu/entries/dynamic-choice/"
    );
    assert_eq!(first.kind, ResourceKind::Encyclopedia);
    assert_eq!(first.authors, ["Chrisoula Andreou"]);
    assert!(
        first
            .snippet
            .as_deref()
            .unwrap()
            .contains("procrastination")
    );
    assert_eq!(
        requests(&fake, SourceId::Sep),
        ["/sep/search/searcher.py?query=procrastination"]
    );

    // A query with no results is the real "0 documents" page: an empty answer.
    let none = sep
        .search(&q("zzzz qqqq", QueryKind::Keyword, 5), &cx)
        .await
        .unwrap();
    assert!(none.hits.is_empty());
    // An empty query sends nothing.
    assert!(
        sep.search(&q("   ", QueryKind::Keyword, 5), &cx)
            .await
            .unwrap()
            .hits
            .is_empty()
    );
    assert_eq!(requests(&fake, SourceId::Sep).len(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn iep_joins_the_ranking_with_excerpts() {
    let fake = FakeScholar::start().await;
    let cx = ctx(&fake, Secrets::default());
    let iep = sources::iep::source();
    let resp = iep
        .search(&q("weakness of will", QueryKind::Keyword, 5), &cx)
        .await
        .unwrap();
    assert_well_formed(SourceId::Iep, &resp.hits);
    let titles: Vec<&str> = resp.hits.iter().map(|r| r.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "History of Utilitarianism",
            "Spinoza on Free Will and Freedom",
            "Epistemic Conditions of Moral Responsibility",
            "Paradox of Hedonism",
            "Plato: The Laws"
        ]
    );
    assert!(resp.hits.iter().all(|r| r.snippet.is_some()));
    let sent = requests(&fake, SourceId::Iep);
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert!(sent[0].starts_with("/iep/wp-json/wp/v2/search?search=weakness+of+will&per_page=5"));
    assert!(
        sent[1]
            .starts_with("/iep/wp-json/wp/v2/posts?include=36870%2C35492%2C34576%2C34456%2C25093"),
        "{}",
        sent[1]
    );
    assert!(sent[1].contains("orderby=include"));

    // Search hits whose posts are not found keep their place, without a snippet.
    let resp = iep
        .search(&q("procrastination", QueryKind::Keyword, 5), &cx)
        .await
        .unwrap();
    assert_eq!(resp.hits.len(), 3);
    assert!(resp.hits.iter().all(|r| r.snippet.is_none()));
    // No hits: no excerpt request.
    let before = requests(&fake, SourceId::Iep).len();
    let resp = iep
        .search(&q("zzzz", QueryKind::Keyword, 5), &cx)
        .await
        .unwrap();
    assert!(resp.hits.is_empty());
    assert_eq!(requests(&fake, SourceId::Iep).len(), before + 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn open_library_reads_the_requested_fields() {
    let fake = FakeScholar::start().await;
    let cx = ctx(&fake, Secrets::default());
    let ol = sources::openlibrary::source();
    let resp = ol
        .search(&q("procrastination", QueryKind::Keyword, 5), &cx)
        .await
        .unwrap();
    assert_well_formed(SourceId::OpenLibrary, &resp.hits);
    assert_eq!(resp.hits.len(), 5);
    let burka = &resp.hits[1];
    assert_eq!(burka.title, "Procrastination");
    assert_eq!(
        burka.authors,
        ["Jane B. Burka", "Lenora M. Yuen", "Sandra Burr"]
    );
    assert_eq!(burka.year, Some(1983));
    assert_eq!(burka.url, "https://openlibrary.org/works/OL5604201W");
    assert_eq!(burka.kind, ResourceKind::Book);
    assert!(
        burka
            .snippet
            .as_deref()
            .unwrap()
            .starts_with("Subjects: Procrastination")
    );
    let sent = requests(&fake, SourceId::OpenLibrary);
    assert_eq!(sent.len(), 1);
    assert!(sent[0].starts_with("/openlibrary/search.json?q=procrastination&limit=5&fields="));
    assert!(
        !sent[0].contains("isbn"),
        "isbn is not requested: {}",
        sent[0]
    );
    // The catch-all echoes the query and has no docs.
    assert!(
        ol.search(&q("Nobody Atall", QueryKind::Entity, 5), &cx)
            .await
            .unwrap()
            .hits
            .is_empty()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn crossref_searches_and_looks_up_dois() {
    let fake = FakeScholar::start().await;
    let cx = ctx(&fake, Secrets::default());
    let cr = sources::crossref::source();
    let resp = cr
        .search(&q("stoicism virtue", QueryKind::Keyword, 5), &cx)
        .await
        .unwrap();
    assert_well_formed(SourceId::Crossref, &resp.hits);
    assert_eq!(resp.hits.len(), 4);
    assert_eq!(
        resp.hits[0].doi.as_deref(),
        Some("10.1515/9781400822447-007")
    );
    // A DOI query is a single-work lookup; prefixes are stripped.
    let one = cr
        .search(
            &q(
                "https://doi.org/10.1515/9781400822447-007",
                QueryKind::Entity,
                5,
            ),
            &cx,
        )
        .await
        .unwrap();
    assert_eq!(one.hits.len(), 1);
    assert_eq!(one.hits[0].venue.as_deref(), Some("A New Stoicism"));
    // An unknown DOI (Crossref answers 404) is an empty answer, not a failure.
    let unknown = cr
        .search(&q("10.5555/not.registered", QueryKind::Entity, 5), &cx)
        .await
        .unwrap();
    assert!(unknown.hits.is_empty());
    let sent = requests(&fake, SourceId::Crossref);
    assert_eq!(sent.len(), 3);
    assert!(
        sent[0].starts_with("/crossref/works?query.bibliographic=stoicism+virtue&rows=5&select=")
    );
    assert_eq!(sent[1], "/crossref/works/10.1515/9781400822447-007");
    assert_eq!(sent[2], "/crossref/works/10.5555/not.registered");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn semantic_scholar_needs_the_users_key() {
    let fake = FakeScholar::start().await;
    let s2 = sources::semantic_scholar::source();
    let query = q("stoicism virtue", QueryKind::Keyword, 5);
    for missing in [keys(None, None), keys(Some("   "), None)] {
        let err = s2.search(&query, &ctx(&fake, missing)).await.unwrap_err();
        assert_eq!(err, SourceError::Disabled);
    }
    assert!(
        requests(&fake, SourceId::SemanticScholar).is_empty(),
        "nothing sent without a key"
    );

    let resp = s2
        .search(&query, &ctx(&fake, keys(Some("s2-test-key"), None)))
        .await
        .unwrap();
    assert_well_formed(SourceId::SemanticScholar, &resp.hits);
    assert_eq!(resp.hits.len(), 3);
    assert_eq!(resp.hits[0].citations, Some(398));
    let sent = requests(&fake, SourceId::SemanticScholar);
    assert_eq!(sent.len(), 1);
    assert!(
        sent[0]
            .starts_with("/semantic_scholar/graph/v1/paper/search?query=stoicism+virtue&limit=5")
    );
    assert!(
        !sent[0].contains("s2-test-key"),
        "the key never goes in the URL"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn core_needs_the_users_key_and_the_trailing_slash() {
    let fake = FakeScholar::start().await;
    let core = sources::core::source();
    let query = q("stoicism virtue", QueryKind::Keyword, 5);
    assert_eq!(
        core.search(&query, &ctx(&fake, Secrets::default()))
            .await
            .unwrap_err(),
        SourceError::Disabled
    );
    // A Semantic Scholar key does not unlock CORE.
    assert_eq!(
        core.search(&query, &ctx(&fake, keys(Some("s2"), None)))
            .await
            .unwrap_err(),
        SourceError::Disabled
    );
    assert!(requests(&fake, SourceId::Core).is_empty());

    let resp = core
        .search(&query, &ctx(&fake, keys(None, Some("core-test-key"))))
        .await
        .unwrap();
    assert_well_formed(SourceId::Core, &resp.hits);
    assert_eq!(resp.hits.len(), 2);
    assert_eq!(
        resp.hits[0].oa_url.as_deref(),
        Some("https://core.ac.uk/download/334119.pdf")
    );
    let sent = requests(&fake, SourceId::Core);
    assert_eq!(sent, ["/core/v3/search/works/?q=stoicism+virtue&limit=5"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn doaj_sends_plain_terms_in_the_path() {
    let fake = FakeScholar::start().await;
    let cx = ctx(&fake, Secrets::default());
    let doaj = sources::doaj::source();
    let resp = doaj
        .search(&q("stoicism virtue", QueryKind::Keyword, 5), &cx)
        .await
        .unwrap();
    assert_well_formed(SourceId::Doaj, &resp.hits);
    assert_eq!(resp.hits.len(), 2);
    assert_eq!(resp.hits[0].doi.as_deref(), Some("10.4000/aitia.161"));
    // Query syntax is reduced to plain terms, so a crafted query cannot select fields.
    let resp = doaj
        .search(&q("bibjson.title:\"x\" OR (y)", QueryKind::Keyword, 5), &cx)
        .await
        .unwrap();
    assert!(resp.hits.is_empty());
    let sent = requests(&fake, SourceId::Doaj);
    assert_eq!(
        sent,
        [
            "/doaj/api/search/articles/stoicism%20virtue?pageSize=5&page=1",
            "/doaj/api/search/articles/bibjson%20title%20x%20y?pageSize=5&page=1",
        ]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn arxiv_builds_an_all_fields_query() {
    let fake = FakeScholar::start().await;
    let cx = ctx(&fake, Secrets::default());
    let arxiv = sources::arxiv::source();
    let resp = arxiv
        .search(&q("stoicism virtue", QueryKind::Keyword, 5), &cx)
        .await
        .unwrap();
    assert_well_formed(SourceId::Arxiv, &resp.hits);
    assert_eq!(resp.hits.len(), 2);
    assert_eq!(resp.hits[0].url, "https://arxiv.org/abs/2605.11483v1");
    let sent = requests(&fake, SourceId::Arxiv);
    assert!(
        sent[0].starts_with(
            "/arxiv/api/query?search_query=all%3Astoicism+AND+all%3Avirtue&start=0&max_results=5"
        ),
        "{}",
        sent[0]
    );
    // arXiv's error feed is a parse error carrying arXiv's message.
    match arxiv
        .search(&q("malformedquery", QueryKind::Keyword, 5), &cx)
        .await
    {
        Err(SourceError::Parse(msg)) => assert!(msg.contains("malformed query"), "{msg}"),
        other => panic!("{other:?}"),
    }
    assert!(
        arxiv
            .search(&q("nothing here", QueryKind::Keyword, 5), &cx)
            .await
            .unwrap()
            .hits
            .is_empty()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn europepmc_asks_for_core_json() {
    let fake = FakeScholar::start().await;
    let cx = ctx(&fake, Secrets::default());
    let epmc = sources::europepmc::source();
    let resp = epmc
        .search(&q("stoicism virtue", QueryKind::Keyword, 5), &cx)
        .await
        .unwrap();
    assert_well_formed(SourceId::EuropePmc, &resp.hits);
    assert_eq!(resp.hits.len(), 3);
    assert_eq!(
        resp.hits[0].doi.as_deref(),
        Some("10.1177/00243639261456070")
    );
    let sent = requests(&fake, SourceId::EuropePmc);
    assert_eq!(
        sent,
        [
            "/europepmc/webservices/rest/search?query=stoicism+virtue&format=json&pageSize=5&resultType=core"
        ]
    );
    assert!(
        epmc.search(&q("nothing", QueryKind::Keyword, 5), &cx)
            .await
            .unwrap()
            .hits
            .is_empty()
    );
}

/// Every networked source of this unit maps faults the same way: a 200 that does not parse is `Parse`, a 500 is
/// `Http(500)`, a 429 is `RateLimited` with the parsed `Retry-After`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn faults_map_to_source_errors() {
    let fake = FakeScholar::start().await;
    let cx = ctx(&fake, keys(Some("s2-test-key"), Some("core-test-key")));
    let all: Vec<(Arc<dyn Source>, &str)> = vec![
        (sources::sep::source(), "procrastination"),
        (sources::iep::source(), "weakness of will"),
        (sources::openlibrary::source(), "procrastination"),
        (sources::crossref::source(), "stoicism virtue"),
        (sources::semantic_scholar::source(), "stoicism virtue"),
        (sources::core::source(), "stoicism virtue"),
        (sources::doaj::source(), "stoicism virtue"),
        (sources::arxiv::source(), "stoicism virtue"),
        (sources::europepmc::source(), "stoicism virtue"),
    ];
    for (source, text) in &all {
        let id = source.id();
        let query = q(text, QueryKind::Keyword, 5);
        fake.inject(id, Fault::Malformed);
        assert!(
            matches!(source.search(&query, &cx).await, Err(SourceError::Parse(_))),
            "{id:?} malformed"
        );
        fake.inject(id, Fault::ServerError);
        assert_eq!(
            source.search(&query, &cx).await.unwrap_err(),
            SourceError::Http(500),
            "{id:?} server error"
        );
        fake.inject(id, Fault::RateLimited { retry_after_s: 42 });
        assert_eq!(
            source.search(&query, &cx).await.unwrap_err(),
            SourceError::RateLimited {
                retry_after: Some(std::time::Duration::from_secs(42))
            },
            "{id:?} rate limited"
        );
        fake.clear_faults(id);
        assert!(
            !source.search(&query, &cx).await.unwrap().hits.is_empty(),
            "{id:?} recovers"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gutenberg_searches_the_local_index_only() {
    let row = |id: u32, title: &str, authors: &str| GutenbergRow {
        id,
        title: title.into(),
        authors: authors.into(),
        subjects: "Stoics; Ethics".into(),
        language: "en".into(),
        issued: "2001-01-01".into(),
    };
    let rows = vec![
        row(
            2680,
            "Meditations",
            "Marcus Aurelius, Emperor of Rome, 121-180",
        ),
        row(
            3794,
            "L. Annaeus Seneca on Benefits",
            "Seneca, Lucius Annaeus, 4? BCE-65",
        ),
        row(
            64576,
            "Moral letters to Lucilius",
            "Seneca, Lucius Annaeus, 4? BCE-65",
        ),
    ];
    // The context points nowhere: Gutenberg must never use it.
    let cx = cb_scholar::SourceCtx {
        http: reqwest::Client::new(),
        endpoints: support::endpoints_at(""),
        keys: Secrets::default(),
        user_agent: String::new(),
    };

    let not_loaded = support::MemCatalog::new(false, rows.clone());
    let src = sources::gutenberg::source(not_loaded.clone());
    assert_eq!(src.id(), SourceId::Gutenberg);
    let resp = src
        .search(&q("seneca", QueryKind::Entity, 5), &cx)
        .await
        .unwrap();
    assert!(resp.hits.is_empty());
    assert!(
        support::lock(&not_loaded.searches).is_empty(),
        "no search before the catalog is imported"
    );

    let catalog = support::MemCatalog::new(true, rows);
    let src = sources::gutenberg::source(catalog.clone());
    let resp = src
        .search(&q("  Seneca \n Lucius ", QueryKind::Entity, 1), &cx)
        .await
        .unwrap();
    assert_eq!(resp.hits.len(), 1, "cut to the limit");
    let hit = &resp.hits[0];
    assert_well_formed(SourceId::Gutenberg, &resp.hits);
    assert_eq!(hit.title, "L. Annaeus Seneca on Benefits");
    assert_eq!(hit.authors, ["Seneca, Lucius Annaeus"]);
    assert_eq!(hit.url, "https://www.gutenberg.org/ebooks/3794");
    assert_eq!(
        hit.oa_url.as_deref(),
        Some("https://www.gutenberg.org/ebooks/3794")
    );
    assert_eq!(hit.kind, ResourceKind::PrimaryText);
    assert_eq!(hit.hits[0].native_id, "3794");
    assert_eq!(
        *support::lock(&catalog.searches),
        [("Seneca Lucius".to_owned(), 1)]
    );
    assert!(
        src.search(&q("  ", QueryKind::Entity, 5), &cx)
            .await
            .unwrap()
            .hits
            .is_empty()
    );
    assert!(
        src.search(&q("seneca", QueryKind::Entity, 0), &cx)
            .await
            .unwrap()
            .hits
            .is_empty()
    );
}
