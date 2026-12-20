//! Documents: upsert, lookups, move_path (folders, case, DocIds kept), recent ordering, snapshots and doc_fts.

use std::path::PathBuf;

use cb_types::{DocId, InsertFormat, InsertPayload, InsertTarget, SearchHitKind};

use super::{add, store};
use crate::StoreError;

#[tokio::test]
async fn upsert_keeps_the_doc_id_and_falls_back_to_the_file_name() {
    let (s, _dir) = store();
    let d = s.docs();
    let a = d
        .upsert(r"C:\Essays\Anger.md".into(), String::new(), 12)
        .await
        .expect("insert");
    assert_eq!(a.title, "Anger");
    assert_eq!(a.word_count, 12);
    let b = d
        .upsert(r"c:\essays\anger.md".into(), "On Anger".into(), 40)
        .await
        .expect("update");
    assert_eq!(b.id, a.id, "paths compare case-insensitively");
    assert_eq!((b.title.as_str(), b.word_count), ("On Anger", 40));
    assert_eq!(
        b.path,
        PathBuf::from(r"C:\Essays\Anger.md"),
        "the stored path keeps its case"
    );
    assert_eq!(
        d.by_path(r"C:\ESSAYS\ANGER.MD".into())
            .await
            .expect("by path")
            .map(|m| m.id),
        Some(a.id)
    );
    assert_eq!(d.by_id(a.id).await.expect("by id"), Some(b));
    assert!(
        d.by_path(r"C:\nothing.md".into())
            .await
            .expect("none")
            .is_none()
    );
    assert!(d.by_id(DocId::new()).await.expect("none").is_none());
}

#[tokio::test]
async fn move_path_rewrites_files_and_folder_prefixes_keeping_ids() {
    let (s, _dir) = store();
    let d = s.docs();
    let one = d
        .upsert(r"C:\Book\Part 1\one.md".into(), "One".into(), 1)
        .await
        .expect("one");
    let two = d
        .upsert(r"C:\Book\Part 1\sub\two.md".into(), "Two".into(), 1)
        .await
        .expect("two");
    let near = d
        .upsert(r"C:\Book\Part 10\near.md".into(), "Near".into(), 1)
        .await
        .expect("near");
    let e = add(&s, "cited in one").await;
    s.docs()
        .record_citation(
            one.id,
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
    let folio = s.collections().folio_for_doc(one.id).await.expect("folio");

    // A folder rename (different case and separators in the request).
    let mut moved = d
        .move_path(r"c:/book/part 1".into(), r"C:\Book\Chapter 1".into())
        .await
        .expect("move folder");
    moved.sort_by_key(|(_, old, _)| old.clone());
    assert_eq!(
        moved,
        vec![
            (
                one.id,
                PathBuf::from(r"C:\Book\Part 1\one.md"),
                PathBuf::from(r"C:\Book\Chapter 1\one.md")
            ),
            (
                two.id,
                PathBuf::from(r"C:\Book\Part 1\sub\two.md"),
                PathBuf::from(r"C:\Book\Chapter 1\sub\two.md")
            ),
        ]
    );
    assert_eq!(
        d.by_path(r"C:\Book\Chapter 1\one.md".into())
            .await
            .expect("moved")
            .map(|m| m.id),
        Some(one.id)
    );
    assert_eq!(
        d.by_path(r"C:\Book\Part 10\near.md".into())
            .await
            .expect("near")
            .map(|m| m.id),
        Some(near.id),
        "prefix match is per folder"
    );
    assert!(
        d.by_path(r"C:\Book\Part 1\one.md".into())
            .await
            .expect("old")
            .is_none()
    );
    // Usage and folio stay attached.
    assert_eq!(
        s.entries()
            .summary(e.id)
            .await
            .expect("s")
            .expect("e")
            .placed_in_docs,
        1
    );
    assert_eq!(
        s.collections().folio_for_doc(one.id).await.expect("folio"),
        folio
    );

    // A file rename.
    let moved = d
        .move_path(
            r"C:\Book\Chapter 1\one.md".into(),
            r"C:\Book\Chapter 1\uno.md".into(),
        )
        .await
        .expect("rename");
    assert_eq!(
        moved,
        vec![(
            one.id,
            PathBuf::from(r"C:\Book\Chapter 1\one.md"),
            PathBuf::from(r"C:\Book\Chapter 1\uno.md")
        )]
    );
    // Save As over another known document replaces that row.
    let moved = d
        .move_path(
            r"C:\Book\Chapter 1\uno.md".into(),
            r"C:\Book\Part 10\near.md".into(),
        )
        .await
        .expect("save as");
    assert_eq!(moved.len(), 1);
    assert_eq!(
        d.by_path(r"C:\Book\Part 10\near.md".into())
            .await
            .expect("target")
            .map(|m| m.id),
        Some(one.id)
    );
    assert!(d.by_id(near.id).await.expect("replaced").is_none());
    // Moving something unknown changes nothing.
    assert!(
        d.move_path(r"C:\none".into(), r"C:\other".into())
            .await
            .expect("none")
            .is_empty()
    );
}

#[tokio::test]
async fn recent_orders_by_last_opened_and_forgets() {
    let (s, _dir) = store();
    let d = s.docs();
    let mut ids = Vec::new();
    for i in 0..4 {
        ids.push(
            d.upsert(format!(r"C:\r\{i}.md").into(), format!("R{i}"), 1)
                .await
                .expect("doc")
                .id,
        );
    }
    assert!(
        d.recent(0).await.expect("recent").is_empty(),
        "never opened"
    );
    for &i in &[0, 2, 1, 2] {
        d.touch_opened(ids[i]).await.expect("open");
    }
    let order: Vec<DocId> = d
        .recent(0)
        .await
        .expect("recent")
        .into_iter()
        .map(|(m, _)| m.id)
        .collect();
    assert_eq!(order, vec![ids[2], ids[1], ids[0]]);
    let two: Vec<DocId> = d
        .recent(2)
        .await
        .expect("recent")
        .into_iter()
        .map(|(m, _)| m.id)
        .collect();
    assert_eq!(two, vec![ids[2], ids[1]]);
    let (_, at) = d.recent(1).await.expect("recent").remove(0);
    assert!(at <= crate::db::now());
    d.forget_recent(ids[2]).await.expect("forget");
    let order: Vec<DocId> = d
        .recent(0)
        .await
        .expect("recent")
        .into_iter()
        .map(|(m, _)| m.id)
        .collect();
    assert_eq!(order, vec![ids[1], ids[0]]);
    assert!(
        d.by_id(ids[2]).await.expect("kept").is_some(),
        "forgetting keeps the document"
    );
    assert_eq!(
        d.touch_opened(DocId::new()).await,
        Err(StoreError::NotFound)
    );
}

#[tokio::test]
async fn snapshots_and_full_text_index() {
    let (s, _dir) = store();
    let d = s.docs();
    let doc = d
        .upsert(r"C:\s\essay.md".into(), "Essay".into(), 3)
        .await
        .expect("doc");
    let first = d
        .snapshot(doc.id, "the first draft".into(), "explicit".into())
        .await
        .expect("snap");
    let second = d
        .snapshot(
            doc.id,
            "the second, longer draft of it".into(),
            "autosave".into(),
        )
        .await
        .expect("snap");
    let snaps = d.snapshots(doc.id).await.expect("list");
    assert_eq!(
        snaps.iter().map(|m| m.id).collect::<Vec<_>>(),
        vec![second, first],
        "newest first"
    );
    assert_eq!((snaps[0].reason.as_str(), snaps[0].words), ("autosave", 6));
    assert_eq!(
        d.snapshot_text(doc.id, first)
            .await
            .expect("text")
            .as_deref(),
        Some("the first draft")
    );
    assert_eq!(
        d.snapshot_text(DocId::new(), first)
            .await
            .expect("other doc"),
        None
    );

    d.index_text(
        doc.id,
        "Essay".into(),
        "Montaigne on experience and solitude".into(),
    )
    .await
    .expect("index");
    d.index_text(doc.id, "Essay".into(), "Montaigne on friendship".into())
        .await
        .expect("re-index replaces");
    assert_eq!(
        d.index_text(DocId::new(), "x".into(), "y".into()).await,
        Err(StoreError::NotFound)
    );
    let hits = s
        .search()
        .everything("friendship".into(), 0)
        .await
        .expect("search");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].kind, SearchHitKind::Doc(doc.id));
    assert!(hits[0].snippet.contains(crate::fts::SNIPPET_START));
    assert!(
        s.search()
            .everything("solitude".into(), 0)
            .await
            .expect("search")
            .is_empty(),
        "old text is gone"
    );
}

#[tokio::test]
async fn only_versions_nobody_asked_for_are_thinned_out() {
    let (s, _dir) = store();
    let d = s.docs();
    let doc = d.upsert(r"C:\s\essay.md".into(), "Essay".into(), 3).await.expect("doc").id;
    for (n, why) in [(1, "auto"), (2, "save"), (3, "auto"), (4, "elsewhere"), (5, "auto")] {
        let added = d.keep_version(doc, format!("version {n}"), why.into()).await.expect("kept");
        assert!(added.is_some());
    }
    let a_month_ago = crate::db::ts(crate::db::now() - jiff::SignedDuration::from_hours(30 * 24));
    s.write("age", move |tx| {
        let aged = tx.execute("UPDATE doc_snapshots SET created_at = ?1", [a_month_ago]);
        aged.map(|_| ()).map_err(crate::db::sql_err)
    })
    .await
    .expect("aged");
    d.keep_version(doc, "today".into(), "auto".into()).await.expect("kept");
    let left: Vec<String> = d.snapshots(doc).await.expect("list").into_iter().map(|m| m.reason).collect();
    assert_eq!(left, ["auto", "auto", "elsewhere", "save"], "the last automatic one of that day stays");

    // The same text is not added again, but it is worth more once the person saves it.
    assert_eq!(d.keep_version(doc, "today".into(), "save".into()).await.expect("there"), None);
    assert_eq!(d.snapshots(doc).await.expect("list")[0].reason, "save");
}
