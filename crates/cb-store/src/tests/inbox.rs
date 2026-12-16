//! Inbox (reviewed_at) and the Book query filters: visibility, collections by name, has_links and the rest.

use cb_types::{
    AttributionStatus, CollectionKind, CollectionRef, DeleteMode, EntryId, EntryKind, EntryPatch,
    EntryQuery, EntryStatus, HeadlinePref, InsertFormat, InsertPayload, InsertTarget, LinkKind,
    PlacementFilter, RefineStyle, RefinementKind, RefinementStatus, RunId, SourceId,
    SuggestionState, TextAuthor, Visibility,
};

use super::entries::{analysis, ranked, refinement, resource};
use super::{add, capture, store};
use crate::Store;

async fn in_inbox(s: &Store, id: EntryId) -> bool {
    s.entries()
        .summary(id)
        .await
        .expect("summary")
        .expect("entry")
        .in_inbox
}

async fn ids(s: &Store, q: EntryQuery) -> Vec<EntryId> {
    let mut v: Vec<EntryId> = s
        .entries()
        .query(q)
        .await
        .expect("query")
        .items
        .into_iter()
        .map(|e| e.id)
        .collect();
    v.sort();
    v
}

fn sorted(mut v: Vec<EntryId>) -> Vec<EntryId> {
    v.sort();
    v
}

#[tokio::test]
async fn background_work_leaves_entries_in_the_inbox() {
    let (s, _dir) = store();
    let en = s.entries();
    let e = add(&s, "a fresh capture").await;
    let other = add(&s, "other").await;
    assert!(in_inbox(&s, e.id).await);
    en.put_analysis(e.id, analysis(1, EntryKind::Thought, "T", &["x"]))
        .await
        .expect("analysis");
    en.apply_model_metadata(e.id, &analysis(1, EntryKind::Thought, "T", &["x"]))
        .await
        .expect("apply");
    let r = refinement(
        e.id,
        1,
        RefinementKind::Rephrase(RefineStyle::Clarify),
        RefinementStatus::Ok,
        "Clear.",
    );
    en.insert_refinement(r.clone()).await.expect("refine");
    en.set_display_refinement(e.id, Some(r.id))
        .await
        .expect("display");
    en.set_status(e.id, EntryStatus::Ready)
        .await
        .expect("status");
    en.put_links(e.id, vec![(other.id, LinkKind::Semantic, 0.8)])
        .await
        .expect("links");
    en.touch_seen(e.id).await.expect("seen");
    s.resources()
        .upsert_ranked(
            e.id,
            RunId::new(),
            vec![ranked(
                resource("P", &["A"], None, "https://p"),
                SuggestionState::Suggested,
            )],
        )
        .await
        .expect("resources");
    assert!(in_inbox(&s, e.id).await, "none of these is a user action");
    let inbox = ids(
        &s,
        EntryQuery {
            inbox: true,
            ..Default::default()
        },
    )
    .await;
    assert_eq!(inbox, sorted(vec![e.id, other.id]));
}

#[tokio::test]
async fn each_user_action_clears_the_inbox() {
    let (s, _dir) = store();
    let en = s.entries();
    let d = s
        .docs()
        .upsert(r"C:\e.md".into(), "E".into(), 1)
        .await
        .expect("doc")
        .id;
    let folio = s.collections().folio_for_doc(d).await.expect("folio");
    let mut cases: Vec<(&str, EntryId)> = Vec::new();
    for name in [
        "patch",
        "reviewed",
        "add_original",
        "set_headline",
        "archive",
        "merge_keep",
        "record_citation",
        "reconcile",
        "collection_add",
    ] {
        cases.push((name, add(&s, name).await.id));
    }
    let absorbed = add(&s, "absorbed").await;
    for (name, id) in cases.clone() {
        assert!(in_inbox(&s, id).await, "{name} starts in the Inbox");
        match name {
            "patch" => drop(
                en.patch(
                    id,
                    EntryPatch {
                        starred: Some(true),
                        ..Default::default()
                    },
                )
                .await
                .expect("patch"),
            ),
            "reviewed" => drop(
                en.patch(
                    id,
                    EntryPatch {
                        reviewed: Some(true),
                        ..Default::default()
                    },
                )
                .await
                .expect("patch"),
            ),
            "add_original" => drop(
                en.add_original(id, "v2".into(), TextAuthor::User)
                    .await
                    .expect("v2"),
            ),
            "set_headline" => en
                .set_headline(id, HeadlinePref::Original)
                .await
                .expect("headline"),
            "archive" => en.delete(id, DeleteMode::Archive).await.expect("archive"),
            "merge_keep" => en.merge(id, absorbed.id).await.expect("merge"),
            "record_citation" => s
                .docs()
                .record_citation(
                    d,
                    InsertPayload {
                        target: InsertTarget::Entry(id),
                        format: InsertFormat::BlockQuote,
                        text: "q".into(),
                        cite_key: None,
                        footnote_definition: None,
                        warning: None,
                    },
                )
                .await
                .expect("cite"),
            "reconcile" => s
                .docs()
                .reconcile_citations(
                    d,
                    vec![crate::CitationRef {
                        entry: id,
                        resource: None,
                        kind: cb_types::InsertKind::Link,
                        cite_key: None,
                    }],
                )
                .await
                .expect("reconcile"),
            "collection_add" => s.collections().add(folio, id).await.expect("add"),
            other => panic!("unknown case {other}"),
        }
        assert!(!in_inbox(&s, id).await, "{name} clears the Inbox");
    }
    // reviewed: Some(false) puts an entry back.
    let back = cases[0].1;
    en.patch(
        back,
        EntryPatch {
            reviewed: Some(false),
            ..Default::default()
        },
    )
    .await
    .expect("unreview");
    assert!(in_inbox(&s, back).await);
    let inbox = ids(
        &s,
        EntryQuery {
            inbox: true,
            archived: Visibility::Include,
            ..Default::default()
        },
    )
    .await;
    assert_eq!(inbox, vec![back]);
}

#[tokio::test]
async fn trashed_and_archived_visibility() {
    let (s, _dir) = store();
    let live = add(&s, "live words").await;
    let arch = add(&s, "archived words").await;
    let gone = add(&s, "trashed words").await;
    s.entries()
        .delete(arch.id, DeleteMode::Archive)
        .await
        .expect("archive");
    s.entries()
        .delete(gone.id, DeleteMode::SoftDelete)
        .await
        .expect("trash");
    let q = |archived, trashed| EntryQuery {
        archived,
        trashed,
        ..Default::default()
    };
    assert_eq!(
        ids(&s, q(Visibility::Exclude, Visibility::Exclude)).await,
        vec![live.id]
    );
    assert_eq!(
        ids(&s, q(Visibility::Only, Visibility::Exclude)).await,
        vec![arch.id]
    );
    assert_eq!(
        ids(&s, q(Visibility::Exclude, Visibility::Only)).await,
        vec![gone.id]
    );
    assert_eq!(
        ids(&s, q(Visibility::Include, Visibility::Exclude)).await,
        sorted(vec![live.id, arch.id])
    );
    assert_eq!(
        ids(&s, q(Visibility::Include, Visibility::Include)).await,
        sorted(vec![live.id, arch.id, gone.id])
    );
    // Text search finds trashed entries in the Trash view (they are not in the FTS index).
    let trash_text = EntryQuery {
        text: Some("trashed".into()),
        trashed: Visibility::Only,
        ..Default::default()
    };
    assert_eq!(ids(&s, trash_text).await, vec![gone.id]);
    let incl_text = EntryQuery {
        text: Some("words".into()),
        trashed: Visibility::Include,
        ..Default::default()
    };
    assert_eq!(ids(&s, incl_text).await, sorted(vec![live.id, gone.id]));
    assert_eq!(
        ids(
            &s,
            EntryQuery {
                text: Some("trashed".into()),
                ..Default::default()
            }
        )
        .await,
        Vec::<EntryId>::new()
    );
}

#[tokio::test]
async fn collection_filters_by_id_and_case_insensitive_name() {
    let (s, _dir) = store();
    let a = add(&s, "first in folio").await;
    let b = add(&s, "second in folio").await;
    add(&s, "outside").await;
    let c = s
        .collections()
        .create("Essay One".into(), CollectionKind::Manual)
        .await
        .expect("create");
    s.collections().add(c, a.id).await.expect("add");
    s.collections().add(c, b.id).await.expect("add");
    let by_name = |n: &str| EntryQuery {
        collection: Some(CollectionRef::Name(n.into())),
        ..Default::default()
    };
    assert_eq!(
        ids(&s, by_name("essay one")).await,
        sorted(vec![a.id, b.id])
    );
    assert_eq!(
        ids(&s, by_name("  ESSAY ONE ")).await,
        sorted(vec![a.id, b.id])
    );
    assert_eq!(
        ids(&s, by_name("no such folio")).await,
        Vec::<EntryId>::new(),
        "unknown name matches nothing"
    );
    let by_id = EntryQuery {
        collection: Some(CollectionRef::Id(c)),
        ..Default::default()
    };
    assert_eq!(ids(&s, by_id).await, sorted(vec![a.id, b.id]));
    // A smart collection is its saved query.
    let smart = s
        .collections()
        .create(
            "Folio words".into(),
            CollectionKind::Smart {
                query: "folio".into(),
            },
        )
        .await
        .expect("smart");
    let q = EntryQuery {
        collection: Some(CollectionRef::Id(smart)),
        ..Default::default()
    };
    assert_eq!(ids(&s, q).await, sorted(vec![a.id, b.id]));
    assert_eq!(
        ids(&s, by_name("folio words")).await,
        sorted(vec![a.id, b.id])
    );
    // A smart query naming itself does not loop forever.
    let rec = s
        .collections()
        .create(
            "Loop".into(),
            CollectionKind::Smart {
                query: "in:loop".into(),
            },
        )
        .await
        .expect("loop");
    let q = EntryQuery {
        collection: Some(CollectionRef::Id(rec)),
        ..Default::default()
    };
    assert_eq!(ids(&s, q).await, Vec::<EntryId>::new());
}

#[tokio::test]
async fn has_links_ignores_duplicate_links() {
    let (s, _dir) = store();
    let a = add(&s, "a").await;
    let b = add(&s, "b").await;
    let c = add(&s, "c").await;
    let d = add(&s, "d").await;
    s.entries()
        .put_links(a.id, vec![(b.id, LinkKind::Manual, 1.0)])
        .await
        .expect("manual");
    s.entries()
        .put_links(c.id, vec![(d.id, LinkKind::Duplicate, 0.99)])
        .await
        .expect("dupe");
    assert_eq!(
        ids(
            &s,
            EntryQuery {
                has_links: Some(true),
                ..Default::default()
            }
        )
        .await,
        sorted(vec![a.id, b.id])
    );
    assert_eq!(
        ids(
            &s,
            EntryQuery {
                has_links: Some(false),
                ..Default::default()
            }
        )
        .await,
        sorted(vec![c.id, d.id])
    );
}

#[tokio::test]
async fn the_other_filters_and_facets() {
    let (s, _dir) = store();
    let en = s.entries();
    let mut q1 = capture("\"Fortune favours\" said Seneca");
    q1.kind_hint = Some((EntryKind::Quote, cb_types::Provenance::User));
    q1.tags = vec!["fortune".into(), "stoics".into()];
    q1.author = Some("Seneca".into());
    let quote = en
        .create(q1, EntryKind::Quote, "Fortune".into())
        .await
        .expect("quote");
    let mut t = capture("my own thought about fortune");
    t.tags = vec!["fortune".into()];
    t.private = true;
    let thought = en
        .create(t, EntryKind::Thought, "Thought".into())
        .await
        .expect("thought");
    let bare = add(&s, "an untagged question?").await;
    en.patch(
        bare.id,
        EntryPatch {
            starred: Some(true),
            kind: Some(EntryKind::Question),
            ..Default::default()
        },
    )
    .await
    .expect("patch");
    en.set_status(thought.id, EntryStatus::Failed)
        .await
        .expect("status");
    s.resources()
        .upsert_ranked(
            quote.id,
            RunId::new(),
            vec![ranked(
                resource("Letters", &["Seneca"], Some(65), "https://l"),
                SuggestionState::Suggested,
            )],
        )
        .await
        .expect("resources");
    en.put_attribution(
        quote.id,
        cb_types::QuoteAttribution {
            claimed_author: Some("Seneca".into()),
            found_author: None,
            author_basis: Some(cb_types::AuthorBasis::UserStated),
            work: None,
            status: AttributionStatus::AttributedOnly,
            similarity: 0.5,
            evidence_url: None,
            citation_text: None,
            wikidata_qid: None,
            checked_at: crate::db::now(),
        },
    )
    .await
    .expect("attr");
    let flagged = refinement(
        thought.id,
        1,
        RefinementKind::Rephrase(RefineStyle::Clarify),
        RefinementStatus::Flagged,
        "x",
    );
    en.insert_refinement(flagged).await.expect("flagged");

    let q = |f: fn(&mut EntryQuery)| {
        let mut q = EntryQuery::default();
        f(&mut q);
        q
    };
    assert_eq!(
        ids(
            &s,
            q(|q| q.kinds = vec![EntryKind::Quote, EntryKind::Question])
        )
        .await,
        sorted(vec![quote.id, bare.id])
    );
    assert_eq!(
        ids(
            &s,
            q(|q| q.tags_all = vec!["Fortune".into(), "#stoics".into()])
        )
        .await,
        vec![quote.id]
    );
    assert_eq!(
        ids(&s, q(|q| q.tags_none = vec!["stoics".into()])).await,
        sorted(vec![thought.id, bare.id])
    );
    assert_eq!(ids(&s, q(|q| q.untagged = true)).await, vec![bare.id]);
    assert_eq!(
        ids(&s, q(|q| q.author = Some("sene".into()))).await,
        vec![quote.id]
    );
    assert_eq!(
        ids(&s, q(|q| q.source = Some(SourceId::OpenAlex))).await,
        vec![quote.id]
    );
    assert_eq!(
        ids(&s, q(|q| q.source = Some(SourceId::Sep))).await,
        Vec::<EntryId>::new()
    );
    assert_eq!(
        ids(&s, q(|q| q.statuses = vec![EntryStatus::Failed])).await,
        vec![thought.id]
    );
    assert_eq!(
        ids(
            &s,
            q(|q| q.attribution = Some(AttributionStatus::AttributedOnly))
        )
        .await,
        vec![quote.id]
    );
    assert_eq!(
        ids(&s, q(|q| q.flagged_only = true)).await,
        vec![thought.id]
    );
    assert_eq!(ids(&s, q(|q| q.starred = Some(true))).await, vec![bare.id]);
    assert_eq!(
        ids(&s, q(|q| q.private = Some(true))).await,
        vec![thought.id]
    );
    assert_eq!(
        ids(&s, q(|q| q.private = Some(false))).await,
        sorted(vec![quote.id, bare.id])
    );
    assert_eq!(
        ids(&s, q(|q| q.has_sources = Some(true))).await,
        vec![quote.id]
    );
    assert_eq!(
        ids(&s, q(|q| q.placement = PlacementFilter::Placed)).await,
        Vec::<EntryId>::new()
    );
    let now = crate::db::now();
    let hour = jiff::SignedDuration::from_hours(1);
    let range = (
        now.checked_sub(hour).expect("ts"),
        now.checked_add(hour).expect("ts"),
    );
    let in_range = EntryQuery {
        created: Some(range),
        ..Default::default()
    };
    assert_eq!(ids(&s, in_range).await.len(), 3);
    let past = EntryQuery {
        created: Some((range.0.checked_sub(hour).expect("ts"), range.0)),
        ..Default::default()
    };
    assert_eq!(ids(&s, past).await, Vec::<EntryId>::new());
    // Text combined with filters.
    assert_eq!(
        ids(
            &s,
            q(|q| {
                q.text = Some("fortune".into());
                q.private = Some(false);
            })
        )
        .await,
        vec![quote.id]
    );

    let f = en.facets(EntryQuery::default()).await.expect("facets");
    assert!(f.kinds.contains(&(EntryKind::Quote, 1)));
    assert_eq!(f.tags.first(), Some(&("fortune".to_owned(), 2)));
    assert_eq!(f.authors, vec![("Seneca".to_owned(), 1)]);
    assert!(f.statuses.contains(&(EntryStatus::Failed, 1)));
    assert_eq!(f.homeless, 3);
    let f = en
        .facets(EntryQuery {
            kinds: vec![EntryKind::Thought],
            ..Default::default()
        })
        .await
        .expect("facets");
    assert_eq!(f.kinds, vec![(EntryKind::Thought, 1)]);
    assert_eq!(f.tags, vec![("fortune".to_owned(), 1)]);
}
