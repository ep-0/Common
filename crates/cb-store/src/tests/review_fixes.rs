//! Regression tests for the adversarial review's findings: one file, one DocId whatever the separator or the
//! (Unicode) case; a replaced document's text, snapshots and folio; Unicode tags; computed links cleared by an empty
//! re-link; model-authored originals and the Inbox; case-preserving resource URLs; the trash text fallback; and the
//! migration that merges duplicate documents and tags of an older database.

use std::path::PathBuf;

use cb_types::{
    CollectionKind, DeleteMode, DocId, EntryKind, EntryPatch, EntryQuery, LinkKind, Provenance,
    RefinementKind, RefinementStatus, SearchHitKind, SourceId, SuggestionState, TextAuthor,
    Visibility,
};
use rusqlite::Connection;

use super::entries::{analysis, ranked, refinement, resource};
use super::{add, capture, count, read, store};
use crate::db::IdBlob;
use crate::migrate::{HEAD, MIGRATIONS, user_version};
use crate::{Store, StoreOptions};

#[tokio::test]
async fn one_file_is_one_document_whatever_the_separator_or_unicode_case() {
    let (s, _dir) = store();
    let d = s.docs();
    let a = d
        .upsert(r"C:\Été\Essai.md".into(), "Essai".into(), 3)
        .await
        .expect("insert");
    for spelling in [r"c:/été/essai.md", r"C:\ÉTÉ\ESSAI.MD", "C:/Été/Essai.md"] {
        assert_eq!(
            d.by_path(spelling.into())
                .await
                .expect("by_path")
                .map(|m| m.id),
            Some(a.id),
            "{spelling}"
        );
        let again = d
            .upsert(spelling.into(), "Essai".into(), 4)
            .await
            .expect("upsert");
        assert_eq!(again.id, a.id, "{spelling}");
        assert_eq!(
            again.path,
            PathBuf::from(r"C:\Été\Essai.md"),
            "the stored spelling is kept"
        );
    }
    assert_eq!(count(&s, "documents").await, 1);
    // A move keeps the key in step: the old spelling is free, the new one finds the same DocId.
    d.move_path("c:/été".into(), r"C:\Hiver".into())
        .await
        .expect("move");
    assert!(
        d.by_path(r"C:\Été\Essai.md".into())
            .await
            .expect("old")
            .is_none()
    );
    assert_eq!(
        d.by_path("c:/hiver/essai.md".into())
            .await
            .expect("new")
            .map(|m| m.id),
        Some(a.id)
    );
}

#[tokio::test]
async fn a_replaced_document_leaves_no_text_behind_and_keeps_its_history_and_folio_entries() {
    let (s, _dir) = store();
    let d = s.docs();
    let keep = d
        .upsert(r"C:\Lib\draft.md".into(), "Draft".into(), 3)
        .await
        .expect("draft");
    let old = d
        .upsert(r"C:\Lib\old.md".into(), "Old".into(), 3)
        .await
        .expect("old");
    d.index_text(old.id, "Old".into(), "the zanzibar manuscript".into())
        .await
        .expect("index");
    let snap = d
        .snapshot(old.id, "the zanzibar manuscript".into(), "autosave".into())
        .await
        .expect("snapshot");
    let e = add(&s, "housed in the old essay").await;
    let folio = s.collections().folio_for_doc(old.id).await.expect("folio");
    s.collections().add(folio, e.id).await.expect("add");

    d.move_path(r"C:\Lib\draft.md".into(), r"C:\Lib\old.md".into())
        .await
        .expect("save as");
    assert_eq!(
        count(&s, "doc_fts").await,
        0,
        "the replaced document's full-text row is gone"
    );
    // Its version history moved to the document that replaced it.
    assert_eq!(
        d.snapshot_text(keep.id, snap)
            .await
            .expect("text")
            .as_deref(),
        Some("the zanzibar manuscript")
    );
    // Its folio became a manual collection that still holds the entry, and is listed without a sentinel DocId.
    let views = s.collections().list().await.expect("list");
    let v = views.iter().find(|v| v.id == folio).expect("still listed");
    assert_eq!(v.kind, CollectionKind::Manual);
    assert_eq!(v.count, 1);
    s.collections().remove(folio).await.expect("removable now");
    // The next document never inherits the old text.
    let fresh = d
        .upsert(r"C:\Lib\fresh.md".into(), "Fresh".into(), 0)
        .await
        .expect("fresh");
    let hits = s
        .search()
        .everything("zanzibar".into(), 0)
        .await
        .expect("search");
    assert!(
        !hits
            .iter()
            .any(|h| matches!(h.kind, SearchHitKind::Doc(id) if id == fresh.id || id == keep.id)),
        "{hits:?}"
    );
}

#[tokio::test]
async fn a_folio_orphaned_by_an_older_build_is_listed_as_manual() {
    let (s, _dir) = store();
    let doc = s
        .docs()
        .upsert(r"C:\a.md".into(), "A".into(), 1)
        .await
        .expect("doc");
    let folio = s.collections().folio_for_doc(doc.id).await.expect("folio");
    // An older build deleted the document row directly (the folio's doc_id became NULL, kind stayed 'folio').
    super::write(&s, move |c| {
        c.execute("DELETE FROM documents WHERE id = ?1", [doc.id.blob()])
    })
    .await
    .expect("delete");
    let views = s.collections().list().await.expect("list");
    let v = views.iter().find(|v| v.id == folio).expect("listed");
    assert_eq!(v.kind, CollectionKind::Manual);
    assert!(!views.iter().any(
        |v| matches!(v.kind, CollectionKind::Folio { doc } if doc == DocId(uuid::Uuid::nil()))
    ));
}

#[tokio::test]
async fn tags_are_one_tag_whatever_the_unicode_case() {
    let (s, _dir) = store();
    let en = s.entries();
    let mut c = capture("feelings");
    c.tags = vec!["Émotion".into()];
    let e = en
        .create(c, EntryKind::Thought, "feelings".into())
        .await
        .expect("create");
    // The model proposes the lowercased spelling: the same tag, still the user's.
    en.apply_model_metadata(
        e.id,
        &analysis(1, EntryKind::Thought, "Feelings", &["émotion", "ÉTÉ"]),
    )
    .await
    .expect("metadata");
    let sm = en.summary(e.id).await.expect("s").expect("e");
    let names: Vec<(&str, Provenance)> = sm
        .tags
        .iter()
        .map(|t| (t.name.as_str(), t.provenance))
        .collect();
    assert_eq!(
        names,
        vec![("Émotion", Provenance::User), ("été", Provenance::Model)]
    );
    assert_eq!(count(&s, "tags").await, 2);
    // Filters and removal find the tag under any case.
    let page = en
        .query(EntryQuery {
            tags_all: vec!["ÉMOTION".into()],
            ..Default::default()
        })
        .await
        .expect("query");
    assert_eq!(page.total, 1);
    // Removing a model tag under another spelling removes it and blocks it for the model.
    en.patch(
        e.id,
        EntryPatch {
            tags_remove: vec!["Été".into()],
            ..Default::default()
        },
    )
    .await
    .expect("remove");
    assert_eq!(
        en.blocked_tags(e.id).await.expect("blocked"),
        vec!["été".to_owned()]
    );
    en.apply_model_metadata(e.id, &analysis(1, EntryKind::Thought, "Feelings", &["été"]))
        .await
        .expect("metadata again");
    let sm = en.summary(e.id).await.expect("s").expect("e");
    assert_eq!(sm.tags.len(), 1, "the blocked tag stays off: {:?}", sm.tags);
    // Adding it back as the user (another spelling) lifts the block.
    en.patch(
        e.id,
        EntryPatch {
            tags_add: vec!["ÉTÉ".into()],
            ..Default::default()
        },
    )
    .await
    .expect("add");
    assert!(en.blocked_tags(e.id).await.expect("blocked").is_empty());
    assert_eq!(count(&s, "tags").await, 2);
}

#[tokio::test]
async fn an_empty_relink_clears_computed_links_but_never_user_links() {
    let (s, _dir) = store();
    let en = s.entries();
    let a = add(&s, "a").await;
    let b = add(&s, "b").await;
    let c = add(&s, "c").await;
    en.put_links(
        a.id,
        vec![
            (b.id, LinkKind::Semantic, 0.9),
            (c.id, LinkKind::Lexical, 0.4),
        ],
    )
    .await
    .expect("links");
    en.put_links(a.id, vec![(c.id, LinkKind::Manual, 1.0)])
        .await
        .expect("manual");
    assert_eq!(
        en.links(a.id).await.expect("links").len(),
        3,
        "a manual link leaves the computed ones alone"
    );
    // Re-linking after an edit finds no neighbours.
    en.put_links(a.id, vec![]).await.expect("relink");
    let got: Vec<(cb_types::EntryId, LinkKind)> = en
        .links(a.id)
        .await
        .expect("links")
        .iter()
        .map(|r| (r.id, r.kind))
        .collect();
    assert_eq!(got, vec![(c.id, LinkKind::Manual)]);
    assert!(
        en.links(b.id).await.expect("backlinks").is_empty(),
        "no stale backlink"
    );
}

#[tokio::test]
async fn a_model_authored_original_keeps_the_entry_in_the_inbox() {
    let (s, _dir) = store();
    let en = s.entries();
    let e = add(&s, "a blurry photo of a page").await;
    assert!(e.in_inbox);
    en.add_original(
        e.id,
        "the transcribed page".into(),
        TextAuthor::Model {
            model: "qwen3.5:9b".into(),
        },
    )
    .await
    .expect("model original");
    assert!(en.summary(e.id).await.expect("s").expect("e").in_inbox);
    en.add_original(e.id, "my correction".into(), TextAuthor::User)
        .await
        .expect("user original");
    assert!(!en.summary(e.id).await.expect("s").expect("e").in_inbox);
}

#[tokio::test]
async fn resources_differing_only_in_url_path_case_stay_apart() {
    let (s, _dir) = store();
    let e = add(&s, "videos").await;
    let res = s.resources();
    let a = resource(
        "Talk A",
        &["X"],
        None,
        "https://www.youtube.com/watch?v=AbCdEf",
    );
    let b = resource("Talk B", &["Y"], None, "https://youtube.com/watch?v=abcdef");
    let a_again = {
        let mut r = resource(
            "Talk A",
            &["X"],
            None,
            "HTTPS://YouTube.com/watch?v=AbCdEf/",
        );
        r.id = cb_types::ResourceId::new();
        r
    };
    let ids = res
        .upsert_ranked(
            e.id,
            cb_types::RunId::new(),
            vec![
                ranked(a.clone(), SuggestionState::Suggested),
                ranked(b.clone(), SuggestionState::Suggested),
                ranked(a_again, SuggestionState::Suggested),
            ],
        )
        .await
        .expect("upsert");
    assert_eq!(
        ids,
        vec![a.id, b.id, a.id],
        "case of the path matters, case of the host and the scheme do not"
    );
    assert_eq!(count(&s, "resources").await, 2);
}

#[tokio::test]
async fn an_encyclopedia_snippet_is_capped_whichever_source_comes_first() {
    let (s, _dir) = store();
    let e = add(&s, "virtue").await;
    let res = s.resources();
    let mut sep = resource(
        "Virtue Ethics",
        &["Hursthouse"],
        None,
        "https://plato.stanford.edu/entries/ethics-virtue/",
    );
    sep.hits[0].source = SourceId::Sep;
    sep.snippet = Some("short".into());
    res.upsert_ranked(
        e.id,
        cb_types::RunId::new(),
        vec![ranked(sep.clone(), SuggestionState::Suggested)],
    )
    .await
    .expect("sep");
    // Found again through another source first, with a long snippet.
    let mut again = sep.clone();
    again.id = cb_types::ResourceId::new();
    again.hits[0].source = SourceId::OpenAlex;
    again.snippet = Some("z".repeat(500));
    res.upsert_ranked(
        e.id,
        cb_types::RunId::new(),
        vec![ranked(again, SuggestionState::Suggested)],
    )
    .await
    .expect("again");
    let got = res.get(sep.id).await.expect("get").expect("exists");
    assert_eq!(got.snippet.map(|s| s.chars().count()), Some(300));
}

#[tokio::test]
async fn trashed_entries_match_unicode_text_in_every_searchable_column() {
    let (s, _dir) = store();
    let en = s.entries();
    let e = add(&s, "Un ÉTÉ à Paris").await;
    let r = refinement(
        e.id,
        1,
        RefinementKind::Gloss,
        RefinementStatus::Ok,
        "A summer in the capital",
    );
    en.insert_refinement(r).await.expect("refinement");
    en.patch(
        e.id,
        EntryPatch {
            tags_add: vec!["Voyage".into()],
            ..Default::default()
        },
    )
    .await
    .expect("tag");
    en.delete(e.id, DeleteMode::SoftDelete)
        .await
        .expect("trash");
    for q in ["été", "\"été,\"", "capital", "voyage", "paris!"] {
        let page = en
            .query(EntryQuery {
                text: Some(q.into()),
                trashed: Visibility::Only,
                ..Default::default()
            })
            .await
            .expect("query");
        assert_eq!(page.total, 1, "{q}");
    }
    let none = en
        .query(EntryQuery {
            text: Some("winter".into()),
            trashed: Visibility::Only,
            ..Default::default()
        })
        .await
        .expect("query");
    assert_eq!(none.total, 0);
}

/// A version-2 database (the previous build) with the same file recorded twice and the same tag in two cases.
fn v2_fixture(path: &std::path::Path) -> (DocId, DocId, cb_types::EntryId) {
    let mut c = Connection::open(path).expect("open");
    for m in &MIGRATIONS[..2] {
        let tx = c.transaction().expect("tx");
        tx.execute_batch(m.sql).expect("schema");
        if m.version == 2 {
            crate::repo::shared::refresh_all_sort_keys(&tx).expect("post");
        }
        tx.pragma_update(None, "user_version", m.version)
            .expect("version");
        tx.commit().expect("commit");
    }
    let now = "2026-12-01T10:00:00.000000000Z";
    let later = "2026-12-02T10:00:00.000000000Z";
    let (d1, d2) = (DocId::new(), DocId::new());
    c.execute(
        "INSERT INTO documents(id, path, title, created_at, updated_at, last_opened_at)
         VALUES (?1, 'C:/Essays/On Anger.md', 'On Anger', ?2, ?2, ?2)",
        rusqlite::params![d1.blob(), now],
    )
    .expect("doc 1");
    c.execute(
        "INSERT INTO documents(id, path, title, created_at, updated_at, last_opened_at)
         VALUES (?1, 'C:\\Essays\\On Anger.md', 'On Anger', ?2, ?2, ?2)",
        rusqlite::params![d2.blob(), later],
    )
    .expect("doc 2");
    c.execute(
        "INSERT INTO doc_fts(rowid, title, body) SELECT seq, 'On Anger', 'text' FROM documents",
        [],
    )
    .expect("fts");
    let e = cb_types::EntryId::new();
    c.execute(
        "INSERT INTO entries(id, kind, kind_prov, title, origin, cite_key, created_at, updated_at)
         VALUES (?1, 'thought', 'heuristic', 't', '{\"type\":\"quick_capture\"}', 'k', ?2, ?2)",
        rusqlite::params![e.blob(), now],
    )
    .expect("entry");
    c.execute(
        "INSERT INTO entry_originals(entry_id, version, text, created_at) VALUES (?1, 1, 'anger', ?2)",
        rusqlite::params![e.blob(), now],
    )
    .expect("original");
    for d in [d1, d2] {
        c.execute(
            "INSERT INTO doc_citations(doc_id, entry_id, insert_kind, inserted_at) VALUES (?1, ?2, 'link', ?3)",
            rusqlite::params![d.blob(), e.blob(), now],
        )
        .expect("citation");
        c.execute(
            "INSERT INTO doc_snapshots(doc_id, content, reason, words, created_at) VALUES (?1, 'v', 'autosave', 1, ?2)",
            rusqlite::params![d.blob(), now],
        )
        .expect("snapshot");
    }
    c.execute(
        "INSERT INTO collections(id, name, kind, doc_id, created_at) VALUES (?1, 'On Anger', 'folio', ?2, ?3)",
        rusqlite::params![cb_types::CollectionId::new().blob(), d2.blob(), now],
    )
    .expect("folio");
    for (id, name, prov) in [(1, "Émotion", "user"), (2, "émotion", "model")] {
        c.execute(
            "INSERT INTO tags(id, name, created_at) VALUES (?1, ?2, ?3)",
            rusqlite::params![id, name, now],
        )
        .expect("tag");
        c.execute(
            "INSERT INTO entry_tags(entry_id, tag_id, prov) VALUES (?1, ?2, ?3)",
            rusqlite::params![e.blob(), id, prov],
        )
        .expect("entry tag");
    }
    c.execute(
        "INSERT INTO resources(id, dedupe_key, kind, title, url, first_seen, refreshed_at, primary_source)
         VALUES (?1, 'url:youtube.com/watch?v=abcdef', 'video', 'Talk', 'https://youtube.com/watch?v=AbCdEf', ?2, ?2, 'open_alex')",
        rusqlite::params![cb_types::ResourceId::new().blob(), now],
    )
    .expect("resource");
    (d1, d2, e)
}

#[tokio::test]
async fn migrating_a_version_2_database_merges_duplicate_documents_and_tags() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("commonbook.sqlite3");
    let (d1, d2, e) = v2_fixture(&path);
    let s = Store::open(&path, StoreOptions::default()).expect("migrate v2");
    assert_eq!(s.read(user_version).await.expect("version"), HEAD);
    assert!(
        dir.path()
            .join("backups")
            .join("pre-migration-v2.sqlite3")
            .exists()
    );
    // One document, the oldest DocId, with both rows' citations (one per kind), snapshots, folio and fts row.
    assert_eq!(count(&s, "documents").await, 1);
    assert!(s.docs().by_id(d2).await.expect("by id").is_none());
    assert_eq!(
        s.docs()
            .by_path(r"c:\essays\on anger.md".into())
            .await
            .expect("by path")
            .map(|m| m.id),
        Some(d1)
    );
    assert_eq!(s.docs().snapshots(d1).await.expect("snapshots").len(), 2);
    assert_eq!(count(&s, "doc_citations").await, 1);
    assert_eq!(count(&s, "doc_fts").await, 1);
    let folio = s.collections().folio_for_doc(d1).await.expect("folio");
    assert_eq!(
        count(&s, "collections").await,
        1,
        "the existing folio moved over"
    );
    let views = s.collections().list().await.expect("list");
    assert_eq!(views[0].id, folio);
    let sm = s.entries().summary(e).await.expect("s").expect("e");
    assert_eq!(sm.placed_in_docs, 1);
    let opened: Option<String> = read(&s, move |c| {
        c.query_row(
            "SELECT last_opened_at FROM documents WHERE id = ?1",
            [d1.blob()],
            |r| r.get(0),
        )
    })
    .await;
    assert_eq!(opened.as_deref(), Some("2026-12-02T10:00:00.000000000Z"));
    // One tag, the user's spelling and provenance.
    assert_eq!(count(&s, "tags").await, 1);
    let tags: Vec<(String, Provenance)> = sm
        .tags
        .iter()
        .map(|t| (t.name.clone(), t.provenance))
        .collect();
    assert_eq!(tags, vec![("Émotion".to_owned(), Provenance::User)]);
    // The resource key keeps the case of the URL path.
    let key: String = read(&s, |c| {
        c.query_row("SELECT dedupe_key FROM resources", [], |r| r.get(0))
    })
    .await;
    assert_eq!(key, "url:youtube.com/watch?v=AbCdEf");
    // New writes use the keys.
    let again = s
        .docs()
        .upsert("C:/ESSAYS/ON ANGER.MD".into(), "On Anger".into(), 9)
        .await
        .expect("upsert");
    assert_eq!(again.id, d1);
    s.close(std::time::Duration::from_secs(10))
        .await
        .expect("close");
}

#[tokio::test]
async fn dialogue_titles_match_unicode_case() {
    let (s, _dir) = store();
    let dl = s.dialogues();
    dl.create(crate::NewDialogue {
        id: cb_types::DialogueId::new(),
        mode: cb_types::DialogueMode::Socratic,
        title: "Été indien".into(),
        seed: cb_types::Seed::None,
        seed_text: String::new(),
        system_prompt: "sys".into(),
        context_block: None,
        challenge: cb_types::Challenge::Firm,
        use_book: false,
        model: None,
        state_json: "{}".into(),
    })
    .await
    .expect("create");
    let page = dl
        .list(cb_types::DialogueQuery {
            text: Some("ÉTÉ IND".into()),
            include_archived: false,
            offset: 0,
            limit: 0,
        })
        .await
        .expect("list");
    assert_eq!(page.total, 1);
}
