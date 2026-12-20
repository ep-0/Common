//! Collections: create/list/rename/remove, folios, ordered members with REAL midpoints and renumbering.

use cb_types::{CollectionId, CollectionKind, DeleteMode, DocId, EntryId};

use super::{add, store};
use crate::{Store, StoreError};

/// Member ids in order.
pub(crate) async fn member_ids(s: &Store, c: CollectionId) -> Vec<EntryId> {
    s.read(move |conn| crate::repo::collection_members(conn, c))
        .await
        .expect("members")
        .into_iter()
        .map(|(e, _)| e)
        .collect()
}

async fn positions(s: &Store, c: CollectionId) -> Vec<f64> {
    s.read(move |conn| crate::repo::collection_members(conn, c))
        .await
        .expect("members")
        .into_iter()
        .map(|(_, p)| p)
        .collect()
}

#[tokio::test]
async fn create_list_rename_remove() {
    let (s, _dir) = store();
    let col = s.collections();
    let m = col
        .create("  Reading list ".into(), CollectionKind::Manual)
        .await
        .expect("manual");
    let q = col
        .create(
            "Stoics".into(),
            CollectionKind::Smart {
                query: "#stoic".into(),
            },
        )
        .await
        .expect("smart");
    let a = add(&s, "one").await;
    let b = add(&s, "two").await;
    let mut tagged = super::capture("a stoic idea");
    tagged.tags = vec!["stoic".into()];
    s.entries()
        .create(tagged, cb_types::EntryKind::Thought, "t".into())
        .await
        .expect("tagged");
    col.add(m, a.id).await.expect("add");
    col.add(m, b.id).await.expect("add");
    col.add(m, a.id)
        .await
        .expect("adding twice keeps one membership");
    let list = col.list().await.expect("list");
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].id, m);
    assert_eq!(list[0].name, "Reading list");
    assert_eq!(list[0].kind, CollectionKind::Manual);
    assert_eq!(list[0].count, 2);
    assert_eq!(
        list[1].kind,
        CollectionKind::Smart {
            query: "#stoic".into()
        }
    );
    assert_eq!(list[1].count, 1, "a smart collection counts its matches");
    // Trashed members are not counted.
    s.entries()
        .delete(b.id, DeleteMode::SoftDelete)
        .await
        .expect("trash");
    assert_eq!(col.list().await.expect("list")[0].count, 1);
    col.rename(m, " Renamed ".into()).await.expect("rename");
    assert_eq!(col.list().await.expect("list")[0].name, "Renamed");
    assert_eq!(
        col.rename(CollectionId::new(), "x".into()).await,
        Err(StoreError::NotFound)
    );
    // Smart collections have no members to add.
    assert_eq!(col.add(q, a.id).await, Err(StoreError::Immutable));
    assert_eq!(
        col.add(CollectionId::new(), a.id).await,
        Err(StoreError::NotFound)
    );
    assert_eq!(col.add(m, EntryId::new()).await, Err(StoreError::NotFound));
    col.remove_entry(m, a.id).await.expect("remove entry");
    assert_eq!(member_ids(&s, m).await, vec![b.id]);
    assert!(
        s.entries().summary(a.id).await.expect("s").is_some(),
        "the entry itself stays"
    );
    col.remove(q).await.expect("remove");
    col.remove(m).await.expect("remove");
    assert!(col.list().await.expect("list").is_empty());
    assert_eq!(col.remove(m).await, Err(StoreError::NotFound));
    assert_eq!(
        super::count(&s, "collection_entries").await,
        0,
        "memberships go with the collection"
    );
}

#[tokio::test]
async fn folios_are_one_per_document_and_survive_while_it_exists() {
    let (s, _dir) = store();
    let doc = s
        .docs()
        .upsert(r"C:\lib\On Anger.md".into(), String::new(), 10)
        .await
        .expect("doc");
    let f = s.collections().folio_for_doc(doc.id).await.expect("folio");
    assert_eq!(
        s.collections().folio_for_doc(doc.id).await.expect("again"),
        f
    );
    assert_eq!(
        s.collections()
            .create("Other name".into(), CollectionKind::Folio { doc: doc.id })
            .await
            .expect("create"),
        f,
        "creating a folio for a document that has one returns it"
    );
    let list = s.collections().list().await.expect("list");
    assert_eq!(list.len(), 1);
    assert_eq!(
        list[0].name, "On Anger",
        "named after the file when the document has no title"
    );
    assert_eq!(list[0].kind, CollectionKind::Folio { doc: doc.id });
    assert_eq!(s.collections().remove(f).await, Err(StoreError::Immutable));
    assert_eq!(
        s.collections().folio_for_doc(DocId::new()).await,
        Err(StoreError::NotFound)
    );
    // Once the document row is gone the folio can be removed.
    let id = doc.id;
    super::write(&s, move |c| {
        use crate::db::IdBlob;
        c.execute("DELETE FROM documents WHERE id = ?1", [id.blob()])
    })
    .await
    .expect("delete doc");
    s.collections()
        .remove(f)
        .await
        .expect("remove orphan folio");
}

#[tokio::test]
async fn reorder_uses_midpoints_and_renumbers_when_gaps_run_out() {
    let (s, _dir) = store();
    let c = s
        .collections()
        .create("Order".into(), CollectionKind::Manual)
        .await
        .expect("create");
    let mut e = Vec::new();
    for i in 0..4 {
        let x = add(&s, &format!("member {i}")).await;
        s.collections().add(c, x.id).await.expect("add");
        e.push(x.id);
    }
    assert_eq!(
        positions(&s, c).await,
        vec![1.0, 2.0, 3.0, 4.0],
        "appended at max + 1"
    );
    let col = s.collections();
    col.reorder(c, e[3], None).await.expect("to front");
    assert_eq!(member_ids(&s, c).await, vec![e[3], e[0], e[1], e[2]]);
    col.reorder(c, e[3], Some(e[0])).await.expect("after first");
    assert_eq!(member_ids(&s, c).await, vec![e[0], e[3], e[1], e[2]]);
    assert_eq!(positions(&s, c).await[1], 1.5, "a REAL midpoint");
    col.reorder(c, e[0], Some(e[2])).await.expect("to end");
    assert_eq!(member_ids(&s, c).await, vec![e[3], e[1], e[2], e[0]]);
    col.reorder(c, e[1], Some(e[1]))
        .await
        .expect("after itself is a no-op");
    assert_eq!(
        col.reorder(c, EntryId::new(), None).await,
        Err(StoreError::NotFound)
    );
    assert_eq!(
        col.reorder(c, e[0], Some(EntryId::new())).await,
        Err(StoreError::NotFound)
    );
    // Repeatedly moving an entry between the same two neighbours halves the gap until it is exhausted, then the
    // collection is renumbered 1.0, 2.0, ... in the requested order.
    let (x, y, z) = (e[3], e[1], e[2]);
    let mut renumbered = false;
    for i in 0..80 {
        let (mover, after) = if i % 2 == 0 { (z, x) } else { (y, x) };
        col.reorder(c, mover, Some(after)).await.expect("reorder");
        let order = member_ids(&s, c).await;
        let ix = |id| order.iter().position(|m| *m == id).expect("member");
        assert_eq!(ix(mover), ix(after) + 1, "step {i}");
        let pos = positions(&s, c).await;
        assert!(
            pos.windows(2).all(|w| w[0] < w[1]),
            "strictly increasing at step {i}: {pos:?}"
        );
        if pos.iter().all(|p| p.fract() == 0.0) && i > 0 {
            renumbered = true;
        }
    }
    assert!(renumbered, "the gap ran out and positions were renumbered");
}

#[tokio::test]
async fn a_folio_keeps_its_order_and_the_place_of_a_note_in_the_trash() {
    let (s, _dir) = store();
    let doc = s.docs().upsert(r"C:\lib\On Time.md".into(), String::new(), 10).await.expect("doc").id;
    let col = s.collections();
    assert_eq!(col.folio(doc).await.expect("none yet"), cb_types::Folio::default());
    let f = col.folio_for_doc(doc).await.expect("folio");
    let (a, b, c) = (add(&s, "one").await.id, add(&s, "two").await.id, add(&s, "three").await.id);
    for id in [a, b, c] {
        col.add(f, id).await.expect("add");
    }
    col.reorder(f, c, Some(a)).await.expect("move");
    let payload = cb_types::InsertPayload {
        target: cb_types::InsertTarget::Entry(b),
        format: cb_types::InsertFormat::OwnWords { force_original: false },
        text: "two".into(),
        cite_key: None,
        footnote_definition: None,
        warning: None,
    };
    s.docs().record_citation(doc, payload).await.expect("used");
    let notes = async || -> Vec<(EntryId, bool)> {
        col.folio(doc).await.expect("folio").notes.iter().map(|n| (n.entry.id, n.in_text)).collect()
    };
    assert_eq!(notes().await, [(a, false), (c, false), (b, true)]);
    s.entries().delete(c, DeleteMode::SoftDelete).await.expect("trash");
    assert_eq!(notes().await, [(a, false), (b, true)]);
    s.entries().delete(c, DeleteMode::Restore).await.expect("restore");
    assert_eq!(notes().await, [(a, false), (c, false), (b, true)]);
}
