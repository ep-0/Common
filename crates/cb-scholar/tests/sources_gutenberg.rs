//! Project Gutenberg end to end (§13 scholar-sources): the gzipped `pg_catalog.csv` imports into `cb_types::GutenbergRow`s
//! (only `Type == Text` rows with a numeric id and a title), those rows feed a `GutenbergIndex`, and the Gutenberg
//! source finds books in it, both directly and through the hub's fan-out. The sample catalog
//! (`testdata/scholar/optin/gutenberg/pg_catalog_sample.csv`) is synthesized in the real catalog's column layout.

#[path = "sources_support.rs"]
mod support;

use std::io::Write as _;
use std::sync::Arc;
use std::time::Duration;

use cb_scholar::{GutenbergIndex, QueryKind, RetrievalPlan, SourceEvent, gutenberg, sources};
use cb_testkit::FakeScholar;
use cb_types::{GutenbergRow, QueryTrigger, ResourceKind, Secrets, SourceId};
use flate2::Compression;
use flate2::write::GzEncoder;
use tokio_util::sync::CancellationToken;

use support::{MemCatalog, collect, config, of, q, rig};

fn imported() -> Vec<GutenbergRow> {
    let sample = cb_testkit::fixture("scholar/optin/gutenberg/pg_catalog_sample.csv");
    let dir = tempfile::tempdir().expect("a temporary directory");
    let path = dir.path().join("pg_catalog.csv.gz");
    let mut gz = GzEncoder::new(Vec::new(), Compression::default());
    gz.write_all(&sample).expect("gzip in memory");
    let compressed = gz.finish().expect("gzip in memory");
    std::fs::write(&path, compressed).expect("the catalog is written");
    let mut rows = Vec::new();
    let n = gutenberg::import_catalog(&path, &mut |r| rows.push(r)).expect("the catalog imports");
    assert_eq!(u32::try_from(rows.len()).ok(), Some(n));
    rows
}

#[test]
fn the_catalog_imports_text_rows_only() {
    let rows = imported();
    let ids: Vec<u32> = rows.iter().map(|r| r.id).collect();
    assert_eq!(
        ids,
        [2680, 3794, 45109, 64576, 10661],
        "Sound, bad-id and untitled rows are dropped"
    );
    let seneca = &rows[1];
    assert_eq!(seneca.title, "L. Annaeus Seneca on Benefits");
    assert_eq!(seneca.language, "en");
    assert!(seneca.subjects.contains("Ethics"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_source_searches_the_imported_catalog() {
    let catalog = MemCatalog::new(true, imported());
    let src = sources::gutenberg::source(catalog.clone());
    let fake = FakeScholar::start().await;
    let cx = support::ctx(&fake, Secrets::default());
    let resp = src
        .search(&q("Seneca", QueryKind::Entity, 5), &cx)
        .await
        .unwrap();
    let ids: Vec<&str> = resp
        .hits
        .iter()
        .map(|r| r.hits[0].native_id.as_str())
        .collect();
    assert_eq!(ids, ["3794", "64576"]);
    for (i, r) in resp.hits.iter().enumerate() {
        assert_eq!(r.kind, ResourceKind::PrimaryText);
        assert_eq!(r.venue.as_deref(), Some("Project Gutenberg"));
        assert!(
            r.authors
                .iter()
                .all(|a| !a.chars().any(|c| c.is_ascii_digit())),
            "{:?}",
            r.authors
        );
        assert_eq!(r.hits[0].rank, u32::try_from(i + 1).unwrap());
    }
    assert!(
        fake.hits().is_empty(),
        "the catalog search never touches the network"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_hub_routes_gutenberg_queries_to_the_index() {
    let fake = FakeScholar::start().await;
    let mut cfg = config(&fake);
    cfg.enabled.insert(SourceId::Gutenberg);
    let catalog = MemCatalog::new(true, imported());
    let index: Arc<dyn GutenbergIndex> = catalog.clone();
    let r = rig(cfg, Some(index));
    let events = collect(r.hub.fan_out(
        RetrievalPlan {
            entry: None,
            queries: vec![(SourceId::Gutenberg, q("Epictetus", QueryKind::Entity, 5))],
            deadline: Duration::from_secs(12),
            trigger: QueryTrigger::UserSearch,
        },
        CancellationToken::new(),
    ))
    .await;
    match of(&events, SourceId::Gutenberg).as_slice() {
        [
            SourceEvent::Results {
                hits, from_cache, ..
            },
        ] => {
            assert!(!from_cache, "Gutenberg is never cached");
            let ids: Vec<&str> = hits.iter().map(|h| h.hits[0].native_id.as_str()).collect();
            assert_eq!(ids, ["45109", "10661"]);
            assert!(hits.iter().all(|h| h.hits[0].query == "Epictetus"));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(
        *support::lock(&catalog.searches),
        [("Epictetus".to_owned(), 5)]
    );
    assert!(r.log.records().is_empty(), "local searches are not logged");
    assert!(fake.hits().is_empty());
}
