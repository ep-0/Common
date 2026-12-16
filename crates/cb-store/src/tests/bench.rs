//! 10k-entry Book query benchmark: p95 <= 30 ms for every sort in both directions (DESIGN §12, §13).

use std::time::{Duration, Instant};

use cb_types::{
    EntryId, EntryKind, EntryOrigin, EntryQuery, EntrySort, Provenance, SortDir, TextAuthor,
    Visibility,
};

use super::store;
use crate::db::{IdBlob, now};
use crate::repo::shared::{NewEntry, add_tag, insert_entry, refresh_sort_keys};

const N: usize = 10_000;
const RUNS: usize = 20;
const BUDGET: Duration = Duration::from_millis(30);

const WORDS: [&str; 12] = [
    "virtue",
    "death",
    "time",
    "friendship",
    "anger",
    "fortune",
    "reason",
    "nature",
    "habit",
    "grief",
    "leisure",
    "wisdom",
];

fn p95(mut v: Vec<Duration>) -> Duration {
    v.sort();
    let i = (v.len() * 95).div_ceil(100).saturating_sub(1);
    v[i]
}

#[tokio::test]
async fn ten_thousand_entries_query_p95_within_30ms_for_every_sort() {
    let (s, _dir) = store();
    s.write("bench.fill", |tx| {
        let origin = EntryOrigin::QuickCapture;
        let author = TextAuthor::User;
        for i in 0..N {
            let w = |k: usize| WORDS[(i * 7 + k * 5) % WORDS.len()];
            let text = format!(
                "{} and {} in note {i}: on {} and {}",
                w(0),
                w(1),
                w(2),
                w(3)
            );
            let title = if i % 13 == 0 {
                String::new()
            } else {
                format!("{} {}", w(4), i % 97)
            };
            let stated =
                (i % 3 != 0).then(|| ["Seneca", "Epictetus", "Montaigne", "Aurelius"][i % 4]);
            let id = EntryId::new();
            insert_entry(
                tx,
                &NewEntry {
                    id,
                    kind: EntryKind::ALL[i % EntryKind::ALL.len()],
                    kind_prov: Provenance::Heuristic,
                    insight_kind: None,
                    title: &title,
                    title_prov: Provenance::Heuristic,
                    origin: &origin,
                    user_source: None,
                    stated_author: stated,
                    stated_work: None,
                    stated_locator: None,
                    journal_seq: None,
                    text: &text,
                    author: &author,
                    private: i % 17 == 0,
                    reviewed: i % 2 == 0,
                    now: now(),
                },
            )?;
            if i % 5 != 0 {
                add_tag(tx, id, w(5), Provenance::User, now())?;
                add_tag(tx, id, w(6), Provenance::Model, now())?;
                refresh_sort_keys(tx, id)?;
            }
            tx.execute(
                "UPDATE entries SET n_sources = ?2, n_used = ?3, status = ?4,
                   last_seen_at = CASE WHEN ?5 THEN updated_at END,
                   deleted_at = CASE WHEN ?6 THEN updated_at END WHERE id = ?1",
                rusqlite::params![
                    id.blob(),
                    (i % 4) as i64,
                    (i % 3) as i64,
                    ["new", "ready", "partial", "failed", "waiting", "enriching"][i % 6],
                    i % 4 == 0,
                    i % 50 == 0
                ],
            )
            .map_err(crate::db::sql_err)?;
        }
        Ok(())
    })
    .await
    .expect("fill");
    s.maint().optimize().await.expect("optimize");

    let mut report = Vec::new();
    let mut worst = Duration::ZERO;
    let mut cases: Vec<(String, EntryQuery)> = Vec::new();
    for sort in EntrySort::ALL {
        for dir in [SortDir::Asc, SortDir::Desc] {
            cases.push((
                format!("{sort:?} {dir:?}"),
                EntryQuery {
                    sort,
                    dir,
                    ..Default::default()
                },
            ));
        }
    }
    let text = |t: &str, sort, dir| EntryQuery {
        text: Some(t.to_owned()),
        sort,
        dir,
        ..Default::default()
    };
    cases.push((
        "text virtue, Relevance Desc".into(),
        text("virtue", EntrySort::Relevance, SortDir::Desc),
    ));
    cases.push((
        "text death wis, Title Asc".into(),
        text("death wis", EntrySort::Title, SortDir::Asc),
    ));
    cases.push((
        "text virtue, Tags Desc, tag and author filters".into(),
        EntryQuery {
            tags_all: vec!["habit".into()],
            author: Some("montaigne".into()),
            ..text("virtue", EntrySort::Tags, SortDir::Desc)
        },
    ));
    // The trash fallback path (LEFT JOIN plus a direct text match for trashed entries).
    cases.push((
        "text grief, Relevance Desc, trash included".into(),
        EntryQuery {
            trashed: Visibility::Include,
            ..text("grief", EntrySort::Relevance, SortDir::Desc)
        },
    ));
    cases.push((
        "text grief, Created Desc, trash only".into(),
        EntryQuery {
            trashed: Visibility::Only,
            ..text("grief", EntrySort::Created, SortDir::Desc)
        },
    ));
    for (label, q) in cases {
        // Warm the statement cache and the page cache once.
        let first = s.entries().query(q.clone()).await.expect("query");
        assert_eq!(
            first.items.len(),
            100.min(usize::try_from(first.total).expect("total"))
        );
        let mut times = Vec::with_capacity(RUNS);
        for _ in 0..RUNS {
            let t = Instant::now();
            let page = s.entries().query(q.clone()).await.expect("query");
            times.push(t.elapsed());
            assert_eq!(page.items.len(), first.items.len());
        }
        let p = p95(times);
        worst = worst.max(p);
        report.push(format!("{label}: p95 {p:?} ({} matches)", first.total));
        assert!(first.total > 0, "{label}: the fixture has matches");
    }
    for (label, q) in [
        ("facets", EntryQuery::default()),
        (
            "facets with text",
            text("virtue", EntrySort::Relevance, SortDir::Desc),
        ),
    ] {
        let t = Instant::now();
        let f = s.entries().facets(q).await.expect("facets");
        report.push(format!("{label}: {:?}", t.elapsed()));
        assert!(!f.kinds.is_empty() && !f.tags.is_empty() && !f.authors.is_empty());
    }
    println!("{}", report.join("\n"));
    assert!(worst <= BUDGET, "p95 over budget:\n{}", report.join("\n"));
}
