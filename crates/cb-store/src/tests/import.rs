//! Adding the notes of another copy of the database: only what is missing, once, and with everything that belongs to it.

use std::time::Duration;

use cb_types::{
    CollectionKind, EntryPatch, EntryQuery, Refinement, RefineStyle, RefinementId, RefinementKind, RefinementStatus,
    RunId, Seed, SuggestionState, TurnRole, TurnStatus,
};

use super::dialogues::{new_dialogue, turn};
use super::entries::{ranked, resource};
use super::{add, count, store};
use crate::{Added, Store, StoreOptions, prepare_import};

fn tagged(name: &str) -> EntryPatch {
    EntryPatch { tags_add: vec![name.into()], ..EntryPatch::default() }
}

#[tokio::test]
async fn adds_what_is_missing_once_and_leaves_the_rest_alone() {
    let (s, dir) = store();
    let both = add(&s, "in both copies").await;
    s.entries().patch(both.id, tagged("Time")).await.expect("tag");
    let old_db = dir.path().join("old").join("commonbook.sqlite3");
    s.maint().backup_to(old_db.clone()).await.expect("copy");

    // The old copy went on by itself.
    let old = Store::open(&old_db, StoreOptions::default()).expect("open old");
    let theirs = add(&old, "haecceity is thisness").await;
    let reworded = Refinement {
        id: RefinementId::new(),
        entry: theirs.id,
        original_version: 1,
        kind: RefinementKind::Rephrase(RefineStyle::Clarify),
        text: "Thisness is what makes a thing this very thing.".into(),
        provenance: None,
        faith: None,
        status: RefinementStatus::Ok,
        created_at: crate::db::now(),
    };
    old.entries().insert_refinement(reworded.clone()).await.expect("reworded");
    old.entries().patch(theirs.id, tagged("time")).await.expect("tag");
    old.entries().patch(both.id, tagged("changed over there")).await.expect("tag");
    let url = "https://plato.stanford.edu/entries/haecceity/";
    let source = ranked(resource("Haecceity", &["Cowling"], Some(2023), url), SuggestionState::Saved);
    old.resources().upsert_ranked(theirs.id, RunId::new(), vec![source]).await.expect("source");
    let shelf = old.collections().create("Being".into(), CollectionKind::Manual).await.expect("collection");
    old.collections().add(shelf, theirs.id).await.expect("in it");
    let talk = new_dialogue(Seed::Entry(theirs.id), "On thisness");
    let talk_id = old.dialogues().create(talk).await.expect("dialogue");
    old.dialogues().append_turn(talk_id, turn(0, TurnRole::User, "what is it?", TurnStatus::Complete)).await.expect("turn");
    old.dialogues().append_turn(talk_id, turn(1, TurnRole::Assistant, "well", TurnStatus::Streaming)).await.expect("turn");
    old.close(Duration::from_secs(10)).await.expect("close");
    let before = std::fs::read(&old_db).expect("read");

    // Meanwhile a note here got the same citation key, and one here has the same source.
    let ours = add(&s, "haecceity is thisness").await;
    assert_eq!(ours.cite_key, theirs.cite_key);
    let source = ranked(resource("Haecceity", &["Cowling"], Some(2023), url), SuggestionState::Suggested);
    s.resources().upsert_ranked(ours.id, RunId::new(), vec![source]).await.expect("source");

    let bring_in = async |n: u32| {
        let work = dir.path().join(format!("work{n}"));
        std::fs::create_dir_all(&work).expect("mkdir");
        let copy = prepare_import(&old_db, &work).expect("prepare");
        s.add_from(copy).await.expect("add")
    };
    assert_eq!(bring_in(1).await, Added { notes: 1, dialogues: 1 });
    assert_eq!(std::fs::read(&old_db).expect("read"), before, "the old copy is only read");

    let got = s.entries().detail(theirs.id).await.expect("detail").expect("the note");
    assert_eq!(got.originals[0].text, "haecceity is thisness");
    assert_eq!(got.refinements, [reworded]);
    assert_eq!(got.summary.tags.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["Time"], "one tag, not two spellings");
    assert_eq!(got.resources.len(), 1);
    assert_eq!(got.resources[0].state, SuggestionState::Saved);
    assert_eq!(got.summary.resources, 1);
    assert_ne!(got.summary.cite_key, ours.cite_key, "a key names one note");
    assert_eq!(got.summary.created_at, theirs.created_at);
    assert!(s.entries().resolve_cite_key(got.summary.cite_key.clone()).await.expect("key").is_some());
    let mine = s.entries().detail(both.id).await.expect("detail").expect("note");
    assert_eq!(mine.summary.tags.len(), 1, "a note that was here stays as it was here");

    // It is found, listed in its collection, and its dialogue is whole.
    let q = EntryQuery { text: Some("thisness".into()), ..EntryQuery::default() };
    assert_eq!(s.entries().query(q).await.expect("query").items.len(), 2);
    let shelves = s.collections().list().await.expect("collections");
    assert!(shelves.iter().any(|c| c.id == shelf && c.name == "Being" && c.count == 1), "{shelves:?}");
    let talk = s.dialogues().load(talk_id).await.expect("load").expect("dialogue");
    assert_eq!(talk.turns.len(), 2);
    assert_eq!(talk.turns[1].0.status, TurnStatus::Partial, "it is not being written any more");
    assert_eq!(count(&s, "pragma_foreign_key_check").await, 0);

    // Again: nothing new.
    assert_eq!(bring_in(2).await, Added::default());
    assert_eq!(s.entries().detail(theirs.id).await.expect("detail").expect("note"), got);

    // And the database goes on working.
    let next = add(&s, "a note after that").await;
    assert_eq!(s.entries().summary(next.id).await.expect("summary").expect("note").id, next.id);
}
