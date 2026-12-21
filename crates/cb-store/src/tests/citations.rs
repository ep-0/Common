//! Stable cite keys (one namespace over entries, resources, aliases) and document usage (doc_citations).

use cb_types::{
    CiteTargetView, DeleteMode, DocId, EntryId, EntryKind, EntryPatch, EntryQuery, InsertFormat,
    InsertKind, InsertPayload, InsertTarget, InsightCapture, InsightKind, PlacementFilter,
    ResourceId, RunId, SuggestionState, TextAuthor,
};

use super::entries::{analysis, ranked, resource};
use super::{add, capture, count, store};
use crate::{CitationRef, Store};

fn stated(
    text: &str,
    author: &str,
    work: Option<&str>,
    locator: Option<&str>,
) -> cb_types::Capture {
    let mut c = capture(text);
    c.author = Some(author.into());
    c.work = work.map(str::to_owned);
    c.locator = locator.map(str::to_owned);
    c
}

async fn resolves_to(s: &Store, key: &str) -> Option<EntryId> {
    match s
        .entries()
        .resolve_cite_key(key.to_owned())
        .await
        .expect("resolve")
    {
        Some(CiteTargetView::Entry(e)) => Some(e.id),
        Some(CiteTargetView::Resource { entry, .. }) => Some(entry),
        None => None,
    }
}

#[tokio::test]
async fn keys_are_assigned_on_every_insert_path_and_never_change() {
    let (s, _dir) = store();
    let en = s.entries();
    let a = en
        .create(
            stated("unexamined", "Socrates", Some("Apology"), Some("38a")),
            EntryKind::Quote,
            "t".into(),
        )
        .await
        .expect("create");
    let b = en
        .create_from_capture(
            stated("same source", "Socrates", Some("Apology"), Some("38a")),
            1,
            EntryKind::Quote,
            "t".into(),
        )
        .await
        .expect("replay");
    let c = en
        .create(
            stated("third", "Socrates", Some("Apology"), Some("38a")),
            EntryKind::Quote,
            "t".into(),
        )
        .await
        .expect("create");
    assert_eq!(a.cite_key, "socrates-apology-38");
    assert_eq!(b.cite_key, "socrates-apology-38-2");
    assert_eq!(c.cite_key, "socrates-apology-38-3");
    let i = en
        .create_insights(vec![InsightCapture {
            dialogue: cb_types::DialogueId::new(),
            turns: vec![],
            kind: InsightKind::Claim,
            original: "An insight worth citing".into(),
            author: TextAuthor::User,
            distilled: None,
            tags: vec![],
            seed: None,
            private: false,
        }])
        .await
        .expect("insight")
        .remove(0);
    assert!(!i.cite_key.is_empty());
    for e in [&a, &b, &c, &i] {
        assert_eq!(resolves_to(&s, &e.cite_key).await, Some(e.id));
        assert_eq!(
            resolves_to(&s, &e.cite_key.to_uppercase()).await,
            Some(e.id),
            "case-insensitive"
        );
    }
    // Edits never change a key.
    en.patch(
        a.id,
        EntryPatch {
            title: Some("A new title".into()),
            tags_add: vec!["x".into()],
            ..Default::default()
        },
    )
    .await
    .expect("patch");
    en.add_original(a.id, "a new version".into(), TextAuthor::User)
        .await
        .expect("v2");
    en.put_analysis(a.id, analysis(2, EntryKind::Thought, "Model title", &["y"]))
        .await
        .expect("analysis");
    en.apply_model_metadata(
        a.id,
        &analysis(2, EntryKind::Thought, "Model title", &["y"]),
    )
    .await
    .expect("apply");
    en.patch(
        a.id,
        EntryPatch {
            tags_remove: vec!["y".into(), "x".into()],
            ..Default::default()
        },
    )
    .await
    .expect("tags");
    assert_eq!(
        en.summary(a.id).await.expect("s").expect("a").cite_key,
        "socrates-apology-38"
    );
    // Keys without stated fields come from the title; a key never starts with a digit.
    let n = en
        .create(capture("1984 thoughts"), EntryKind::Thought, "1984".into())
        .await
        .expect("create");
    assert_eq!(n.cite_key, "note-1984");
}

#[tokio::test]
async fn entries_resources_and_aliases_share_one_namespace() {
    let (s, _dir) = store();
    let en = s.entries();
    // An entry takes the base a resource will want.
    let e = en
        .create(
            stated("brevity", "Seneca", None, Some("49")),
            EntryKind::Quote,
            "On the Shortness of Life".into(),
        )
        .await
        .expect("create");
    assert_eq!(e.cite_key, "seneca-shortness-life-49");
    let r = resource(
        "On the Shortness of Life",
        &["Seneca"],
        Some(49),
        "https://brevitate",
    );
    let rid = s
        .resources()
        .upsert_ranked(
            e.id,
            RunId::new(),
            vec![ranked(r, SuggestionState::Suggested)],
        )
        .await
        .expect("upsert")[0];
    let rk = s.resources().cite_key(e.id, rid).await.expect("key");
    assert_eq!(rk, "seneca-shortness-life-49-2");
    assert_eq!(
        s.resources().cite_key(e.id, rid).await.expect("again"),
        rk,
        "assigned once"
    );
    let other = add(&s, "another entry citing the same book").await;
    assert_eq!(
        s.resources()
            .cite_key(other.id, rid)
            .await
            .expect("other entry"),
        rk,
        "per resource, not per entry"
    );
    // Citing a resource saves it.
    let saved = s.resources().for_entry(e.id).await.expect("for entry");
    assert_eq!(saved[0].state, SuggestionState::Saved);
    // Now a new entry wanting the same base skips both.
    let e3 = en
        .create(
            stated("again", "Seneca", None, Some("49")),
            EntryKind::Quote,
            "On the Shortness of Life".into(),
        )
        .await
        .expect("create");
    assert_eq!(e3.cite_key, "seneca-shortness-life-49-3");
    // Merge: the absorbed key becomes an alias; after the absorbed row is purged the alias still reserves the key.
    en.merge(e.id, e3.id).await.expect("merge");
    assert_eq!(en.purge_deleted_older_than(0).await.expect("purge"), 1);
    assert_eq!(
        resolves_to(&s, "SENECA-SHORTNESS-LIFE-49-3").await,
        Some(e.id)
    );
    let e4 = en
        .create(
            stated("fourth", "Seneca", None, Some("49")),
            EntryKind::Quote,
            "On the Shortness of Life".into(),
        )
        .await
        .expect("create");
    assert_eq!(e4.cite_key, "seneca-shortness-life-49-4");
    // Every key in the namespace is distinct, ignoring case.
    let keys: Vec<String> = super::read(&s, |c| {
        let mut st = c.prepare(
            "SELECT lower(cite_key) FROM entries UNION ALL SELECT lower(cite_key) FROM resources WHERE cite_key IS NOT NULL
             UNION ALL SELECT lower(key) FROM cite_key_aliases",
        )?;
        let rows = st.query_map([], |r| r.get::<_, String>(0))?;
        rows.collect()
    })
    .await;
    let mut dedup = keys.clone();
    dedup.sort();
    dedup.dedup();
    assert_eq!(dedup.len(), keys.len(), "{keys:?}");
    // Unknown resources.
    assert_eq!(
        s.resources().cite_key(e.id, ResourceId::new()).await,
        Err(crate::StoreError::NotFound)
    );
}

async fn doc(s: &Store, name: &str) -> DocId {
    s.docs()
        .upsert(format!(r"C:\lib\{name}.md").into(), name.into(), 100)
        .await
        .expect("doc")
        .id
}

fn payload(
    target: InsertTarget,
    format: InsertFormat,
    text: &str,
    key: Option<&str>,
) -> InsertPayload {
    InsertPayload {
        target,
        format,
        text: text.into(),
        cite_key: key.map(str::to_owned),
        footnote_definition: None,
        warning: None,
    }
}

async fn rows(s: &Store, d: DocId) -> Vec<(EntryId, Option<ResourceId>, String)> {
    super::read(s, move |c| {
        use crate::db::IdBlob;
        let mut st = c.prepare(
            "SELECT entry_id, resource_id, insert_kind FROM doc_citations WHERE doc_id = ?1 ORDER BY id",
        )?;
        let rows = st.query_map([d.blob()], |r| {
            Ok((crate::db::get_id(r, 0)?, crate::db::get_opt_id(r, 1)?, r.get(2)?))
        })?;
        rows.collect()
    })
    .await
}

#[tokio::test]
async fn record_citation_stores_resource_and_note_text() {
    let (s, _dir) = store();
    let d = doc(&s, "essay").await;
    let e = add(&s, "a note").await;
    let r = s
        .resources()
        .upsert_ranked(
            e.id,
            RunId::new(),
            vec![ranked(
                resource("Paper", &["Doe"], Some(2001), "https://x"),
                SuggestionState::Suggested,
            )],
        )
        .await
        .expect("res")[0];
    s.docs()
        .record_citation(
            d,
            payload(
                InsertTarget::Entry(e.id),
                InsertFormat::OwnWords {
                    force_original: false,
                },
                "my paragraph",
                None,
            ),
        )
        .await
        .expect("note text");
    s.docs()
        .record_citation(
            d,
            payload(
                InsertTarget::Resource {
                    entry: e.id,
                    resource: r,
                },
                InsertFormat::CitationKey,
                "[@doe]",
                Some("doe-paper-2001"),
            ),
        )
        .await
        .expect("resource citation");
    // Recording the same use again keeps one row.
    s.docs()
        .record_citation(
            d,
            payload(
                InsertTarget::Resource {
                    entry: e.id,
                    resource: r,
                },
                InsertFormat::Footnote,
                "[@doe]",
                Some("doe-paper-2001"),
            ),
        )
        .await
        .expect("again");
    let got = rows(&s, d).await;
    assert_eq!(got.len(), 2, "{got:?}");
    assert_eq!(got[0], (e.id, None, "note_text".into()));
    assert_eq!(got[1].1, Some(r));
    assert_eq!(
        s.docs().note_texts(d).await.expect("notes"),
        vec![(e.id, "my paragraph".to_owned())]
    );
    // "Used" counts only uses of the entry itself.
    let sm = s.entries().summary(e.id).await.expect("s").expect("e");
    assert_eq!(sm.placed_in_docs, 1);
    let other = add(&s, "only its source is cited").await;
    let r2 = s
        .resources()
        .upsert_ranked(
            other.id,
            RunId::new(),
            vec![ranked(
                resource("Book", &["Roe"], Some(1990), "https://y"),
                SuggestionState::Suggested,
            )],
        )
        .await
        .expect("res")[0];
    s.docs()
        .record_citation(
            d,
            payload(
                InsertTarget::Resource {
                    entry: other.id,
                    resource: r2,
                },
                InsertFormat::CitationKey,
                "",
                None,
            ),
        )
        .await
        .expect("cite source");
    let so = s.entries().summary(other.id).await.expect("s").expect("e");
    assert_eq!(
        so.placed_in_docs, 0,
        "citing a source does not house the entry"
    );
    assert!(!so.in_inbox, "but it is a user action");
    let homeless = s
        .entries()
        .query(EntryQuery {
            placement: PlacementFilter::Homeless,
            ..Default::default()
        })
        .await
        .expect("homeless");
    assert_eq!(
        homeless.items.iter().map(|e| e.id).collect::<Vec<_>>(),
        vec![other.id]
    );
    let housed = s
        .entries()
        .query(EntryQuery {
            placement: PlacementFilter::Placed,
            ..Default::default()
        })
        .await
        .expect("housed");
    assert_eq!(
        housed.items.iter().map(|e| e.id).collect::<Vec<_>>(),
        vec![e.id]
    );
    assert_eq!(
        s.entries()
            .facets(EntryQuery::default())
            .await
            .expect("facets")
            .homeless,
        1
    );
    // Unknown targets.
    assert_eq!(
        s.docs()
            .record_citation(
                DocId::new(),
                payload(InsertTarget::Entry(e.id), InsertFormat::Link, "", None)
            )
            .await,
        Err(crate::StoreError::NotFound)
    );
    assert_eq!(
        s.docs()
            .record_citation(
                d,
                payload(
                    InsertTarget::Entry(EntryId::new()),
                    InsertFormat::Link,
                    "",
                    None
                )
            )
            .await,
        Err(crate::StoreError::NotFound)
    );
}

#[tokio::test]
async fn reconcile_removes_adds_and_tracks_note_text() {
    let (s, _dir) = store();
    let d = doc(&s, "essay").await;
    let quoted = add(&s, "quoted entry").await;
    let linked = add(&s, "linked entry").await;
    let typed = add(&s, "hand typed key").await;
    let own = add(&s, "own words entry").await;
    for (e, f) in [
        (quoted.id, InsertFormat::BlockQuote),
        (linked.id, InsertFormat::Link),
    ] {
        s.docs()
            .record_citation(d, payload(InsertTarget::Entry(e), f, "x", None))
            .await
            .expect("record");
    }
    s.docs()
        .record_citation(
            d,
            payload(
                InsertTarget::Entry(own.id),
                InsertFormat::OwnWords {
                    force_original: false,
                },
                "para",
                None,
            ),
        )
        .await
        .expect("note");
    // Reset the Inbox flag of the typed entry to see that reconcile's addition is a user action.
    assert!(
        s.entries()
            .summary(typed.id)
            .await
            .expect("s")
            .expect("e")
            .in_inbox
    );

    // Save 1: the link was deleted, a key was typed by hand, the own-words paragraph was lightly edited (still aligned).
    let present = vec![
        CitationRef {
            entry: quoted.id,
            resource: None,
            kind: InsertKind::Citation,
            cite_key: Some(quoted.cite_key.clone()),
        },
        CitationRef {
            entry: typed.id,
            resource: None,
            kind: InsertKind::Citation,
            cite_key: Some(typed.cite_key.clone()),
        },
        CitationRef {
            entry: own.id,
            resource: None,
            kind: InsertKind::NoteText,
            cite_key: None,
        },
        // References to things that no longer exist are skipped.
        CitationRef {
            entry: EntryId::new(),
            resource: None,
            kind: InsertKind::Citation,
            cite_key: Some("ghost".into()),
        },
    ];
    s.docs()
        .reconcile_citations(d, present)
        .await
        .expect("reconcile");
    let got: Vec<(EntryId, String)> = rows(&s, d)
        .await
        .into_iter()
        .map(|(e, _, k)| (e, k))
        .collect();
    assert!(
        got.contains(&(quoted.id, "quote".into())),
        "a [@key] matches the quote row: {got:?}"
    );
    assert!(
        got.contains(&(typed.id, "citation".into())),
        "hand-typed key added"
    );
    assert!(
        got.contains(&(own.id, "note_text".into())),
        "lightly edited note text kept"
    );
    assert!(
        !got.iter().any(|(e, _)| *e == linked.id),
        "removed link dropped"
    );
    assert_eq!(got.len(), 3);
    assert_eq!(
        s.docs().note_texts(d).await.expect("notes"),
        vec![(own.id, "para".to_owned())]
    );
    let t = s.entries().summary(typed.id).await.expect("s").expect("e");
    assert_eq!(t.placed_in_docs, 1);
    assert!(!t.in_inbox);
    assert_eq!(
        s.entries()
            .summary(linked.id)
            .await
            .expect("s")
            .expect("e")
            .placed_in_docs,
        0
    );

    // Save 2: the paragraph was rewritten (no longer aligned), so the note_text row goes.
    let present = vec![
        CitationRef {
            entry: quoted.id,
            resource: None,
            kind: InsertKind::Quote,
            cite_key: None,
        },
        CitationRef {
            entry: typed.id,
            resource: None,
            kind: InsertKind::Citation,
            cite_key: None,
        },
    ];
    s.docs()
        .reconcile_citations(d, present.clone())
        .await
        .expect("reconcile");
    assert!(s.docs().note_texts(d).await.expect("notes").is_empty());
    assert_eq!(
        s.entries()
            .summary(own.id)
            .await
            .expect("s")
            .expect("e")
            .placed_in_docs,
        0
    );
    // Idempotent.
    s.docs()
        .reconcile_citations(d, present)
        .await
        .expect("again");
    assert_eq!(rows(&s, d).await.len(), 2);
    // Everything removed.
    s.docs()
        .reconcile_citations(d, vec![])
        .await
        .expect("empty");
    assert_eq!(count(&s, "doc_citations").await, 0);
    assert_eq!(
        s.docs().reconcile_citations(DocId::new(), vec![]).await,
        Err(crate::StoreError::NotFound)
    );
}

#[tokio::test]
async fn trashed_entries_keep_their_keys_resolvable_until_purged() {
    let (s, _dir) = store();
    let e = add(&s, "soon trashed").await;
    s.entries()
        .delete(e.id, DeleteMode::SoftDelete)
        .await
        .expect("trash");
    assert_eq!(resolves_to(&s, &e.cite_key).await, Some(e.id));
}
