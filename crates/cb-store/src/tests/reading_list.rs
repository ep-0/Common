//! The reading list and the notes to come back to.

use std::time::Duration;

use cb_types::{DeleteMode, ReadingFrom, ReadingItem, SuggestionState, Timestamp};

use super::entries::{ranked, resource};
use super::{add, store};
use crate::{Store, StoreOptions, prepare_import};

#[tokio::test]
async fn a_reading_is_kept_once_and_can_be_put_back_as_it_was() {
    let (s, _dir) = store();
    let note = add(&s, "am I the same as before?").await;
    let found = ranked(resource("Personal Identity", &["Olson"], Some(2023), "https://a.example/pi"), SuggestionState::Suggested);
    let from = ReadingFrom { note: note.id, title: note.title.clone() };
    let item = ReadingItem::to_read(found.resource.clone(), Some(from.clone()));
    let id = s.reading_list().put(item.clone()).await.expect("put");
    // Found again somewhere else, so with an id of its own.
    let again = ranked(resource("Personal Identity", &["Olson"], Some(2023), "https://a.example/pi"), SuggestionState::Suggested);
    assert_eq!(s.reading_list().put(ReadingItem::to_read(again.resource, None)).await.expect("put"), id);
    let list = s.reading_list().all().await.expect("list");
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].from, Some(from), "where it came from is not forgotten");

    let read = ReadingItem { read_at: Some(Timestamp::now()), ..list[0].clone() };
    s.reading_list().put(read.clone()).await.expect("read");
    assert_eq!(s.reading_list().all().await.expect("list"), [read.clone()]);
    s.reading_list().remove(id).await.expect("remove");
    assert!(s.reading_list().all().await.expect("list").is_empty());
    s.reading_list().put(read.clone()).await.expect("undo");
    assert_eq!(s.reading_list().all().await.expect("list"), [read]);

    // The reading stays when its note goes.
    s.entries().delete(note.id, DeleteMode::SoftDelete).await.expect("trash");
    assert_eq!(s.reading_list().all().await.expect("list")[0].from, None);
}

#[tokio::test]
async fn the_list_of_an_older_copy_comes_along() {
    let (s, dir) = store();
    let old_db = dir.path().join("old").join("commonbook.sqlite3");
    s.maint().backup_to(old_db.clone()).await.expect("copy");
    let old = Store::open(&old_db, StoreOptions::default()).expect("open old");
    let reading = |title: &str, url: &str| ranked(resource(title, &["Olson"], Some(2023), url), SuggestionState::Suggested).resource;
    let (known, new) = (reading("Known", "https://a.example/known"), reading("New", "https://a.example/new"));
    for r in [&known, &new] {
        old.reading_list().put(ReadingItem::to_read(r.clone(), None)).await.expect("put");
    }
    old.close(Duration::from_secs(10)).await.expect("close");
    // On the list here as well, and read since.
    let here = ReadingItem { read_at: Some(Timestamp::now()), ..ReadingItem::to_read(reading("Known", "https://a.example/known"), None) };
    s.reading_list().put(here.clone()).await.expect("put");

    let work = dir.path().join("work");
    std::fs::create_dir_all(&work).expect("mkdir");
    s.add_from(prepare_import(&old_db, &work).expect("prepare")).await.expect("add");
    let list = s.reading_list().all().await.expect("list");
    assert_eq!(list.len(), 2);
    assert!(list.contains(&here), "what is here stays as it is");
    assert!(list.iter().any(|i| i.resource.title == "New" && i.read_at.is_none()));
}

#[tokio::test]
async fn an_earlier_note_is_an_old_one_that_is_still_there() {
    let (s, _dir) = store();
    let first = add(&s, "the first thought").await;
    let later = Timestamp::now() + Duration::from_secs(60);
    assert!(s.entries().unseen_longest(later, None, 5).await.expect("query").is_empty(), "too few notes");
    for n in 2..=10 {
        add(&s, &format!("thought number {n}")).await;
    }
    let long_ago = Timestamp::now() - Duration::from_secs(14 * 86_400);
    assert!(s.entries().unseen_longest(long_ago, None, 5).await.expect("query").is_empty(), "none is old enough");
    let notes = s.entries().unseen_longest(later, None, 5).await.expect("query");
    assert_eq!((notes.len(), notes[0].id, notes[0].text.as_str()), (5, first.id, "the first thought"));
    s.entries().touch_seen(first.id).await.expect("seen");
    let notes = s.entries().unseen_longest(later, None, 20).await.expect("query");
    assert_eq!(notes.last().map(|n| n.id), Some(first.id), "it was looked at just now");
    assert!(s.entries().unseen_longest(later, Some(first.id), 20).await.expect("query").iter().all(|n| n.id != first.id));
    s.entries().delete(first.id, DeleteMode::SoftDelete).await.expect("trash");
    assert_eq!(s.entries().as_earlier(first.id).await.expect("query"), None);
}
