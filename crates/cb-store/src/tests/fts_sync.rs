//! Property test of the FTS triggers: after any sequence of edits, every entry_fts row equals its entry_fts_src row,
//! and trashed or purged entries have none. Also the tag-rename re-index trigger and the sanitizer against the real
//! index.

use cb_types::{
    AttributionStatus, DeleteMode, EntryId, EntryPatch, EntryQuery, HeadlinePref, QuoteAttribution,
    RefineStyle, RefinementKind, RefinementStatus, TextAuthor,
};
use futures::executor::block_on;
use proptest::prelude::*;

use super::entries::refinement;
use super::{add, read, store, write};
use crate::Store;
use crate::db::now;

const WORDS: [&str; 8] = [
    "virtue", "Fortune", "time", "ánger", "grief", "leisure", "death", "wisdom",
];

#[derive(Clone, Debug)]
enum Op {
    Title(usize, usize),
    Original(usize, usize),
    Refine(usize, usize, bool, bool),
    Source(usize, Option<usize>),
    TagAdd(usize, usize),
    TagRemove(usize, usize),
    RenameTag(usize, usize),
    Attribute(usize, usize),
    Trash(usize),
    Restore(usize),
    Merge(usize, usize),
    Headline(usize),
}

fn op() -> impl Strategy<Value = Op> {
    let e = 0..4usize;
    let w = 0..WORDS.len();
    prop_oneof![
        (e.clone(), w.clone()).prop_map(|(e, w)| Op::Title(e, w)),
        (e.clone(), w.clone()).prop_map(|(e, w)| Op::Original(e, w)),
        (e.clone(), w.clone(), any::<bool>(), any::<bool>())
            .prop_map(|(e, w, ok, d)| Op::Refine(e, w, ok, d)),
        (e.clone(), proptest::option::of(w.clone())).prop_map(|(e, w)| Op::Source(e, w)),
        (e.clone(), w.clone()).prop_map(|(e, w)| Op::TagAdd(e, w)),
        (e.clone(), w.clone()).prop_map(|(e, w)| Op::TagRemove(e, w)),
        (w.clone(), w.clone()).prop_map(|(a, b)| Op::RenameTag(a, b)),
        (e.clone(), w.clone()).prop_map(|(e, w)| Op::Attribute(e, w)),
        e.clone().prop_map(Op::Trash),
        e.clone().prop_map(Op::Restore),
        (e.clone(), e.clone()).prop_map(|(a, b)| Op::Merge(a, b)),
        e.prop_map(Op::Headline),
    ]
}

async fn apply(s: &Store, ids: &[EntryId], op: &Op) {
    let en = s.entries();
    // Edits of trashed entries may legitimately fail (NotFound or Immutable); the index must stay right either way.
    let _ = match op {
        Op::Title(e, w) => en
            .patch(
                ids[*e],
                EntryPatch {
                    title: Some(format!("{} title", WORDS[*w])),
                    ..Default::default()
                },
            )
            .await
            .map(drop),
        Op::Original(e, w) => en
            .add_original(
                ids[*e],
                format!("now about {}", WORDS[*w]),
                TextAuthor::User,
            )
            .await
            .map(drop),
        Op::Refine(e, w, ok, display) => {
            let v = en
                .originals(ids[*e])
                .await
                .map(|o| o.last().map_or(1, |o| o.version))
                .unwrap_or(1);
            let status = if *ok {
                RefinementStatus::Ok
            } else {
                RefinementStatus::Flagged
            };
            let r = refinement(
                ids[*e],
                v,
                RefinementKind::Rephrase(RefineStyle::Clarify),
                status,
                &format!("refined {}", WORDS[*w]),
            );
            let res = en.insert_refinement(r.clone()).await;
            if *display && res.is_ok() {
                en.set_display_refinement(ids[*e], Some(r.id)).await
            } else {
                res
            }
        }
        Op::Source(e, w) => en
            .patch(
                ids[*e],
                EntryPatch {
                    user_source: Some(w.map(|w| format!("Letters on {}", WORDS[w]))),
                    ..Default::default()
                },
            )
            .await
            .map(drop),
        Op::TagAdd(e, w) => en
            .patch(
                ids[*e],
                EntryPatch {
                    tags_add: vec![WORDS[*w].into()],
                    ..Default::default()
                },
            )
            .await
            .map(drop),
        Op::TagRemove(e, w) => en
            .patch(
                ids[*e],
                EntryPatch {
                    tags_remove: vec![WORDS[*w].into()],
                    ..Default::default()
                },
            )
            .await
            .map(drop),
        Op::RenameTag(a, b) => {
            let (from, to) = (WORDS[*a].to_owned(), format!("{}-renamed", WORDS[*b]));
            write(s, move |c| {
                c.execute(
                    "UPDATE OR IGNORE tags SET name = ?2 WHERE name = ?1",
                    [from, to],
                )
            })
            .await
            .map(drop)
        }
        Op::Attribute(e, w) => {
            en.put_attribution(
                ids[*e],
                QuoteAttribution {
                    claimed_author: None,
                    found_author: Some(format!("{} Author", WORDS[*w])),
                    author_basis: None,
                    work: None,
                    status: AttributionStatus::Verified,
                    similarity: 1.0,
                    evidence_url: None,
                    citation_text: None,
                    wikidata_qid: None,
                    checked_at: now(),
                },
            )
            .await
        }
        Op::Trash(e) => en.delete(ids[*e], DeleteMode::SoftDelete).await,
        Op::Restore(e) => en.delete(ids[*e], DeleteMode::Restore).await,
        Op::Merge(a, b) => en.merge(ids[*a], ids[*b]).await,
        Op::Headline(e) => en.set_headline(ids[*e], HeadlinePref::Original).await,
    };
}

type FtsRow = (i64, String, String, String, String, String);

async fn index_matches_view(s: &Store) -> Result<(), String> {
    let (fts, view): (Vec<FtsRow>, Vec<FtsRow>) = read(s, |c| {
        let rows = |sql: &str| -> rusqlite::Result<Vec<FtsRow>> {
            let mut st = c.prepare(sql)?;
            let it = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?;
            it.collect()
        };
        Ok((
            rows("SELECT rowid, title, original, refined, tags, attribution FROM entry_fts ORDER BY rowid")?,
            rows("SELECT rid, title, original, refined, tags, attribution FROM entry_fts_src ORDER BY rid")?,
        ))
    })
    .await;
    if fts == view {
        Ok(())
    } else {
        Err(format!("index {fts:#?}\nview {view:#?}"))
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 24, ..ProptestConfig::default() })]

    #[test]
    fn fts_rows_always_equal_view_rows(ops in proptest::collection::vec(op(), 1..25)) {
        let (s, _dir) = store();
        let result = block_on(async {
            let mut ids = Vec::new();
            for (i, w) in WORDS.iter().take(4).enumerate() {
                let e = add(&s, &format!("entry {i} about {w}")).await;
                ids.push(e.id);
            }
            index_matches_view(&s).await?;
            for op in &ops {
                apply(&s, &ids, op).await;
                index_matches_view(&s).await.map_err(|e| format!("after {op:?}: {e}"))?;
            }
            // Purging trashed entries removes their rows too.
            s.entries().purge_deleted_older_than(0).await.map_err(|e| e.to_string())?;
            index_matches_view(&s).await
        });
        prop_assert!(result.is_ok(), "{}", result.err().unwrap_or_default());
    }
}

#[tokio::test]
async fn renaming_a_tag_reindexes_every_entry_carrying_it() {
    let (s, _dir) = store();
    let mut tagged = Vec::new();
    for i in 0..3 {
        let mut c = super::capture(&format!("note {i}"));
        c.tags = vec!["stoa".into()];
        tagged.push(
            s.entries()
                .create(c, cb_types::EntryKind::Thought, format!("n{i}"))
                .await
                .expect("create")
                .id,
        );
    }
    let search = |t: &str| {
        let s = s.clone();
        let t = t.to_owned();
        async move {
            let mut v: Vec<EntryId> = s
                .entries()
                .query(EntryQuery {
                    text: Some(t),
                    ..Default::default()
                })
                .await
                .expect("query")
                .items
                .into_iter()
                .map(|e| e.id)
                .collect();
            v.sort();
            v
        }
    };
    tagged.sort();
    assert_eq!(search("stoa").await, tagged);
    write(&s, |c| {
        c.execute("UPDATE tags SET name = 'stoicism' WHERE name = 'stoa'", [])
    })
    .await
    .expect("rename");
    assert_eq!(search("stoicism").await, tagged);
    assert!(search("stoa").await.is_empty());
    index_matches_view(&s).await.expect("in sync");
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

    /// Arbitrary user text never makes the Book query fail (sanitized into a valid MATCH or no text filter).
    #[test]
    fn user_text_never_breaks_the_book_query(text in "\\PC{0,40}") {
        let (s, _dir) = store();
        let r = block_on(async {
            add(&s, "virtue and fortune").await;
            let q = s.entries().query(EntryQuery { text: Some(text.clone()), ..Default::default() }).await;
            let f = s.entries().facets(EntryQuery { text: Some(text.clone()), ..Default::default() }).await;
            let e = s.search().everything(text.clone(), 0).await;
            q.and(f.map(drop)).and(e.map(drop))
        });
        prop_assert!(r.is_ok(), "{r:?}");
    }
}
