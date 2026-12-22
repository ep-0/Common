//! Every EntrySort x SortDir against a naive in-Rust sort on a fixture full of ties and empty values.

use std::cmp::Ordering;

use cb_types::{
    EntryId, EntryKind, EntryQuery, EntrySort, EntryStatus, InsertFormat, InsertPayload,
    InsertTarget, Provenance, RunId, SortDir, SuggestionState,
};

use super::entries::{ranked, resource};
use super::{capture, store, write};
use crate::Store;
use crate::db::IdBlob;

/// What the fixture knows about each entry, in creation (seq) order.
#[derive(Clone, Debug)]
struct Row {
    id: EntryId,
    seq: usize,
    created: String,
    updated: String,
    title: Option<String>,
    kind: usize,
    tag: Option<String>,
    author: Option<String>,
    sources: u32,
    used: u32,
    status: u8,
    seen: String,
}

/// A small deterministic generator (no external RNG needed).
struct Lcg(u64);

impl Lcg {
    fn next(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) % n as u64) as usize
    }
}

const TITLES: [&str; 6] = ["Alpha", "alpha", "beta", "", "Émile", "zeta"];
const TAGS: [&[&str]; 5] = [
    &[],
    &["virtue"],
    &["death", "virtue"],
    &["Ethics"],
    &["death"],
];
const AUTHORS: [Option<&str>; 4] = [None, Some("Seneca"), Some("seneca"), Some("Aurelius")];
const DAYS: [&str; 3] = ["2026-01-01", "2026-01-02", "2026-01-03"];

async fn fixture(s: &Store, n: usize) -> Vec<Row> {
    let mut g = Lcg(42);
    let mut rows = Vec::new();
    let docs: Vec<_> = {
        let mut v = Vec::new();
        for i in 0..2 {
            v.push(
                s.docs()
                    .upsert(format!(r"C:\lib\doc{i}.md").into(), format!("Doc {i}"), 1)
                    .await
                    .expect("doc"),
            );
        }
        v
    };
    for seq in 0..n {
        let title = TITLES[g.next(TITLES.len())];
        let kind = g.next(EntryKind::ALL.len());
        let tags = TAGS[g.next(TAGS.len())];
        let author = AUTHORS[g.next(AUTHORS.len())];
        let mut c = capture(&format!("fixture text {seq}"));
        c.kind_hint = Some((EntryKind::ALL[kind], Provenance::User));
        c.tags = tags.iter().map(|t| (*t).to_owned()).collect();
        c.author = author.map(str::to_owned);
        let e = s
            .entries()
            .create(c, EntryKind::Thought, title.into())
            .await
            .expect("create");
        let sources = g.next(3) as u32;
        let mut list = Vec::new();
        for k in 0..sources {
            list.push(ranked(
                resource(
                    &format!("Paper {seq} {k}"),
                    &["Doe"],
                    Some(2000),
                    &format!("https://p/{seq}/{k}"),
                ),
                if k == 0 {
                    SuggestionState::Saved
                } else {
                    SuggestionState::Suggested
                },
            ));
        }
        if !list.is_empty() {
            s.resources()
                .upsert_ranked(e.id, RunId::new(), list)
                .await
                .expect("resources");
        }
        let used = g.next(3) as u32;
        for d in docs.iter().take(used as usize) {
            s.docs()
                .record_citation(
                    d.id,
                    InsertPayload {
                        target: InsertTarget::Entry(e.id),
                        format: InsertFormat::Link,
                        text: String::new(),
                        cite_key: None,
                        footnote_definition: None,
                        warning: None,
                    },
                )
                .await
                .expect("cite");
        }
        let status = EntryStatus::ALL[g.next(EntryStatus::ALL.len())];
        s.entries().set_status(e.id, status).await.expect("status");
        let created = format!("{}T00:00:00.000000000Z", DAYS[g.next(DAYS.len())]);
        let updated = format!("{}T12:00:00.000000000Z", DAYS[g.next(DAYS.len())]);
        let seen = match g.next(3) {
            0 => None,
            i => Some(format!("{}T08:00:00.000000000Z", DAYS[i])),
        };
        let (c2, u2, s2) = (created.clone(), updated.clone(), seen.clone());
        let id = e.id;
        write(s, move |c| {
            c.execute(
                "UPDATE entries SET created_at = ?2, updated_at = ?3, last_seen_at = ?4 WHERE id = ?1",
                rusqlite::params![id.blob(), c2, u2, s2],
            )
        })
        .await
        .expect("times");
        let fold = |v: &str| v.trim().to_lowercase();
        rows.push(Row {
            id: e.id,
            seq,
            created,
            updated,
            title: Some(fold(title)).filter(|t| !t.is_empty()),
            kind,
            tag: tags.iter().map(|t| fold(t)).min(),
            author: author.map(fold),
            sources,
            used,
            status: status.sort_rank(),
            seen: seen.unwrap_or_default(),
        });
    }
    rows
}

/// Compares two optional keys: values in `dir` order, empty values last in both directions.
fn cmp_opt<T: Ord>(a: &Option<T>, b: &Option<T>, dir: SortDir) -> Ordering {
    match (a, b) {
        (Some(x), Some(y)) => match dir {
            SortDir::Asc => x.cmp(y),
            SortDir::Desc => y.cmp(x),
        },
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

fn naive(rows: &[Row], sort: EntrySort, dir: SortDir) -> Vec<EntryId> {
    let mut v = rows.to_vec();
    v.sort_by(|a, b| {
        let primary = match sort {
            EntrySort::Created | EntrySort::Relevance => {
                cmp_opt(&Some(&a.created), &Some(&b.created), dir)
            }
            EntrySort::Updated => cmp_opt(&Some(&a.updated), &Some(&b.updated), dir),
            EntrySort::Title => cmp_opt(&a.title, &b.title, dir),
            EntrySort::Kind => cmp_opt(&Some(a.kind), &Some(b.kind), dir),
            EntrySort::Tags => cmp_opt(&a.tag, &b.tag, dir),
            EntrySort::Author => cmp_opt(&a.author, &b.author, dir),
            EntrySort::Sources => cmp_opt(&Some(a.sources), &Some(b.sources), dir),
            EntrySort::Used => cmp_opt(&Some(a.used), &Some(b.used), dir),
            EntrySort::Status => cmp_opt(&Some(a.status), &Some(b.status), dir),
            EntrySort::Stale => cmp_opt(&Some(&a.seen), &Some(&b.seen), dir),
        };
        // Ties: newest insert first.
        primary.then(b.seq.cmp(&a.seq))
    });
    v.into_iter().map(|r| r.id).collect()
}

#[tokio::test]
async fn every_sort_and_direction_matches_a_naive_sort() {
    let (s, _dir) = store();
    let rows = fixture(&s, 40).await;
    // The fixture really has ties and empty values for the keys that can be empty.
    assert!(rows.iter().any(|r| r.title.is_none()) && rows.iter().any(|r| r.tag.is_none()));
    assert!(rows.iter().any(|r| r.author.is_none()) && rows.iter().any(|r| r.seen.is_empty()));
    for sort in EntrySort::ALL {
        for dir in [SortDir::Asc, SortDir::Desc] {
            let page = s
                .entries()
                .query(EntryQuery {
                    sort,
                    dir,
                    limit: 1000,
                    ..Default::default()
                })
                .await
                .expect("query");
            let got: Vec<EntryId> = page.items.iter().map(|e| e.id).collect();
            assert_eq!(got, naive(&rows, sort, dir), "{sort:?} {dir:?}");
            assert_eq!(page.total, rows.len() as u64);
            // Paging returns slices of the same order.
            let second = s
                .entries()
                .query(EntryQuery {
                    sort,
                    dir,
                    offset: 10,
                    limit: 7,
                    ..Default::default()
                })
                .await
                .expect("page");
            let ids: Vec<EntryId> = second.items.iter().map(|e| e.id).collect();
            assert_eq!(ids, got[10..17].to_vec(), "{sort:?} {dir:?} page");
            assert_eq!(second.offset, 10);
        }
    }
    // Summaries carry the values the sorts use.
    let page = s
        .entries()
        .query(EntryQuery {
            limit: 1000,
            ..Default::default()
        })
        .await
        .expect("query");
    for e in &page.items {
        let r = rows.iter().find(|r| r.id == e.id).expect("row");
        assert_eq!(e.resources, r.sources);
        assert_eq!(e.placed_in_docs, r.used);
        assert_eq!(e.status.sort_rank(), r.status);
    }
}

#[tokio::test]
async fn relevance_without_text_is_created() {
    let (s, _dir) = store();
    fixture(&s, 15).await;
    for dir in [SortDir::Desc, SortDir::Asc] {
        let q = |sort| EntryQuery {
            sort,
            dir,
            limit: 1000,
            ..Default::default()
        };
        let rel = s
            .entries()
            .query(q(EntrySort::Relevance))
            .await
            .expect("relevance");
        let created = s
            .entries()
            .query(q(EntrySort::Created))
            .await
            .expect("created");
        assert_eq!(rel, created, "{dir:?}");
    }
    // Blank text counts as no text.
    let rel = s
        .entries()
        .query(EntryQuery {
            sort: EntrySort::Relevance,
            text: Some("   ".into()),
            limit: 1000,
            ..Default::default()
        })
        .await
        .expect("blank");
    let created = s
        .entries()
        .query(EntryQuery {
            limit: 1000,
            ..Default::default()
        })
        .await
        .expect("created");
    assert_eq!(rel.items, created.items);
}

#[tokio::test]
async fn relevance_with_text_ranks_by_bm25() {
    let (s, _dir) = store();
    let weak = super::add(
        &s,
        "virtue appears once among many other ordinary words in this note",
    )
    .await;
    let strong = s
        .entries()
        .create(
            capture("virtue virtue virtue"),
            EntryKind::Thought,
            "Virtue".into(),
        )
        .await
        .expect("create");
    super::add(&s, "nothing relevant here").await;
    let page = s
        .entries()
        .query(EntryQuery {
            text: Some("virtue".into()),
            sort: EntrySort::Relevance,
            ..Default::default()
        })
        .await
        .expect("query");
    let ids: Vec<EntryId> = page.items.iter().map(|e| e.id).collect();
    assert_eq!(ids, vec![strong.id, weak.id]);
    let asc = s
        .entries()
        .query(EntryQuery {
            text: Some("virtue".into()),
            sort: EntrySort::Relevance,
            dir: SortDir::Asc,
            ..Default::default()
        })
        .await
        .expect("query");
    assert_eq!(
        asc.items.iter().map(|e| e.id).collect::<Vec<_>>(),
        vec![weak.id, strong.id]
    );
    // Prefix matching on the last term, and other sorts still filter by the text.
    let prefix = s
        .entries()
        .query(EntryQuery {
            text: Some("virt".into()),
            sort: EntrySort::Title,
            ..Default::default()
        })
        .await
        .expect("prefix");
    assert_eq!(prefix.total, 2);
}

#[tokio::test]
async fn pinned_first_floats_pinned_notes_ahead_of_the_rest() {
    let (s, _dir) = store();
    let older = super::add(&s, "older note that will be pinned").await;
    let newer = super::add(&s, "newer unpinned note").await;
    s.entries()
        .patch(
            older.id,
            cb_types::EntryPatch {
                pinned: Some(true),
                ..Default::default()
            },
        )
        .await
        .expect("pin");
    let plain = s
        .entries()
        .query(EntryQuery {
            limit: 10,
            ..Default::default()
        })
        .await
        .expect("plain");
    assert_eq!(
        plain.items.iter().map(|e| e.id).collect::<Vec<_>>(),
        vec![newer.id, older.id]
    );
    let pinned_first = s
        .entries()
        .query(EntryQuery {
            pinned_first: true,
            limit: 10,
            ..Default::default()
        })
        .await
        .expect("pinned_first");
    assert_eq!(
        pinned_first.items.iter().map(|e| e.id).collect::<Vec<_>>(),
        vec![older.id, newer.id]
    );
}
