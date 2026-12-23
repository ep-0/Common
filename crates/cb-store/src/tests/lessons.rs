//! Lessons: the files, their way through the trash and through an update, and finding what was made from them.

use std::path::PathBuf;
use std::time::Duration;

use cb_types::{
    Capture, CourseId, DialogueId, EntryKind, EntryOrigin, LessonDone, LessonPlace, LessonQuestion, LessonRef, LessonSeed,
    LessonStep, Seed, TurnId, TurnRole, TurnStatus, WorkRef,
};

use super::dialogues::{new_dialogue, turn};
use super::{add, capture, store, write};
use crate::{Added, Store, StoreOptions, prepare_import};

fn place(course: CourseId, idea: &str) -> LessonPlace {
    LessonPlace {
        at: LessonRef { course, chapter: "doubt".into(), idea: Some(idea.into()) },
        course_title: "Meditations".into(),
        chapter_title: "Doubt".into(),
        idea_title: Some("The dream".into()),
    }
}

fn seed(place: LessonPlace) -> Seed {
    Seed::Lesson(Box::new(LessonSeed {
        next: Some((place.at.clone(), "Next".into())),
        place,
        text: "An idea".into(),
        questions: vec![LessonQuestion { text: "Why doubt?".into(), covers: vec!["one".into()], hint: None }],
    }))
}

fn note(course: CourseId) -> Capture {
    Capture { origin: EntryOrigin::Lesson { place: place(course, "dream") }, ..capture("It may all be a dream.") }
}

async fn keep(s: &Store, c: Capture) -> cb_types::EntryId {
    s.entries().create(c, EntryKind::Thought, "t".into()).await.expect("create").id
}

#[tokio::test]
async fn a_book_is_there_once_and_goes_through_the_trash() {
    let (s, _dir) = store();
    let (a, b) = (CourseId::new(), CourseId::new());
    assert!(s.lessons().add(a, "med".into(), "one".into()).await.expect("add"));
    assert!(!s.lessons().add(b, "med".into(), "two".into()).await.expect("add"), "there are lessons for this book");
    assert_eq!(s.lessons().with_key("med".into()).await.expect("key"), Some(a));

    s.lessons().leave_off(a, "doubt".into(), Some("dream".into())).await.expect("leave off");
    s.lessons().trash(a).await.expect("trash");
    assert!(s.lessons().all().await.expect("all").is_empty());
    let there = s.lessons().trashed().await.expect("trashed");
    assert_eq!(there[0].at, Some(("doubt".into(), Some("dream".into()))));

    // Newer ones take the place, and then the old ones stay in the trash.
    assert!(s.lessons().add(b, "med".into(), "two".into()).await.expect("add"));
    assert!(!s.lessons().restore(a).await.expect("restore"));
    assert_eq!(s.lessons().purge(vec![a, b]).await.expect("purge"), [a], "only what is in the trash");
    assert_eq!(s.lessons().source(b).await.expect("source").expect("there").1, "two");
}

#[tokio::test]
async fn an_update_keeps_the_file_before_it_and_undoes_itself() {
    let (s, _dir) = store();
    let (id, other) = (CourseId::new(), CourseId::new());
    s.lessons().add(id, "med".into(), "old".into()).await.expect("add");
    s.lessons().add(other, "ethics".into(), "x".into()).await.expect("add");
    assert!(!s.lessons().replace(id, "ethics".into(), "new".into(), None, Vec::new()).await.expect("replace"));
    assert_eq!(s.lessons().source_before(id).await.expect("before"), None, "nothing was done");
    for (now, before) in [("new", "old"), ("old", "new")] {
        assert!(s.lessons().replace(id, "med".into(), now.into(), Some(("c".into(), None)), Vec::new()).await.expect("replace"));
        assert_eq!(s.lessons().source_before(id).await.expect("before").as_deref(), Some(before));
        let (row, source) = s.lessons().source(id).await.expect("source").expect("there");
        assert_eq!((source.as_str(), row.has_before, row.at), (now, true, Some(("c".into(), None))));
    }
}

#[tokio::test]
async fn what_is_done_follows_a_chapter_that_is_called_something_else() {
    let (s, _dir) = store();
    let id = CourseId::new();
    s.lessons().add(id, "med".into(), "old".into()).await.expect("add");
    let step = |chapter: &str, step: LessonStep| LessonDone { chapter: chapter.into(), step };
    for done in [step("a", LessonStep::Watch), step("b", LessonStep::Read), step("c", LessonStep::Read)] {
        s.lessons().mark(id, done, true).await.expect("mark");
    }
    // Two that change places, and one that was there already.
    let renamed = [("a", "b"), ("b", "a"), ("d", "c")].map(|(was, now)| (was.to_owned(), now.to_owned())).to_vec();
    s.lessons().replace(id, "med".into(), "new".into(), None, renamed).await.expect("replace");
    let done = s.lessons().done(id).await.expect("done");
    assert_eq!(done, [step("b", LessonStep::Watch), step("a", LessonStep::Read), step("c", LessonStep::Read)]);
}

/// What is found again by is written into the notes and dialogues themselves, so its form may never change.
#[test]
fn the_stored_form_of_where_something_is_from() {
    let course: CourseId = "0190f3a0-0000-7000-8000-000000000001".parse().expect("id");
    let at = r#"{"at":{"course":"0190f3a0-0000-7000-8000-000000000001","chapter":"doubt","idea":"dream"},"course_title":"Meditations","chapter_title":"Doubt","idea_title":"The dream"}"#;
    let origin = EntryOrigin::Lesson { place: place(course, "dream") };
    assert_eq!(serde_json::to_string(&origin).expect("json"), format!(r#"{{"type":"lesson","place":{at}}}"#));
    let next = r#"[{"course":"0190f3a0-0000-7000-8000-000000000001","chapter":"doubt","idea":"dream"},"Next"]"#;
    let questions = r#"[{"text":"Why doubt?","covers":["one"],"hint":null}]"#;
    assert_eq!(
        serde_json::to_string(&seed(place(course, "dream"))).expect("json"),
        format!(r#"{{"lesson":{{"place":{at},"text":"An idea","questions":{questions},"next":{next}}}}}"#)
    );
}

#[tokio::test]
async fn what_was_made_is_found_whatever_else_is_in_the_database() {
    let (s, _dir) = store();
    let (id, other) = (CourseId::new(), CourseId::new());
    // The lessons were deleted for good before the notes were replayed from the journal: they are kept all the same.
    let mine = s.entries().create_from_capture(note(id), 7, EntryKind::Thought, "t".into()).await.expect("stored").id;
    keep(&s, note(other)).await;
    let gone = keep(&s, note(id)).await;
    s.entries().delete(gone, cb_types::DeleteMode::SoftDelete).await.expect("trash");
    let talk = s.dialogues().create(new_dialogue(seed(place(id, "dream")), "The dream")).await.expect("dialogue");
    let kept = Capture {
        origin: EntryOrigin::Dialogue { dialogue: talk, turns: vec![TurnId::new()] },
        ..capture("Kept from it.")
    };
    let kept = keep(&s, kept).await;
    let essay = s.docs().upsert(PathBuf::from(r"C:\e\Doubt.md"), "Doubt".into(), 0).await.expect("essay").id;
    s.lessons().add_essay(essay, place(id, "dream")).await.expect("essay");

    // Old rows with something else in them, some of it with the id of the lessons.
    for (i, junk) in ["not json", "{\"type\":\"lesson\"", "{}", "{\"type\":\"dialogue\",\"dialogue\":3}"].into_iter().enumerate() {
        let (e, d) = (add(&s, &format!("junk {i}")).await.id, DialogueId::new());
        s.dialogues().create(junk_dialogue(d, id)).await.expect("dialogue");
        let junk = format!("{junk}{id}");
        write(&s, move |c| {
            use crate::db::IdBlob as _;
            c.execute("UPDATE entries SET origin = ?2 WHERE id = ?1", rusqlite::params![e.blob(), junk])?;
            c.execute("UPDATE dialogues SET seed = ?2 WHERE id = ?1", rusqlite::params![d.blob(), junk])
        })
        .await
        .expect("junk");
    }

    let found = s.lessons().made_from(id).await.expect("made from");
    let mut what: Vec<WorkRef> = found.iter().map(|w| w.what).collect();
    assert_eq!(what[0], WorkRef::Essay(essay), "the last made first");
    what.sort_by_key(|w| format!("{w:?}"));
    let mut all = vec![WorkRef::Note(mine), WorkRef::Note(kept), WorkRef::Dialogue(talk), WorkRef::Essay(essay)];
    all.sort_by_key(|w| format!("{w:?}"));
    assert_eq!(what, all);
    assert!(found.iter().all(|w| w.place == place(id, "dream")));
    for w in all {
        assert_eq!(s.lessons().place_of(w).await.expect("place"), Some(place(id, "dream")), "{w:?}");
    }

    // Nothing was said in the dialogue, so it is in no list; from the first words on it is.
    let all = || cb_types::DialogueQuery { text: None, include_archived: true, offset: 0, limit: 50 };
    let listed = async || s.dialogues().list(all()).await.expect("list").items.len();
    s.dialogues().append_turn(talk, turn(1, TurnRole::User, "", TurnStatus::Complete)).await.expect("turn");
    s.dialogues().append_turn(talk, turn(2, TurnRole::Assistant, "Why doubt?", TurnStatus::Complete)).await.expect("turn");
    let before = listed().await;
    assert!(!found.iter().find(|w| w.what == WorkRef::Dialogue(talk)).expect("there").said);
    s.dialogues().append_turn(talk, turn(3, TurnRole::User, "To be sure.", TurnStatus::Complete)).await.expect("turn");
    assert_eq!(listed().await, before + 1);

    // The essay keeps its place when its file is saved over another one, and loses it only with the essay.
    let over = s.docs().upsert(PathBuf::from(r"C:\e\Other.md"), "Other".into(), 0).await.expect("essay").id;
    s.docs().move_path(PathBuf::from(r"C:\e\Other.md"), PathBuf::from(r"C:\e\Doubt.md")).await.expect("over it");
    assert!(s.lessons().place_of(WorkRef::Essay(over)).await.expect("place").is_some());
    s.docs().forget_path(PathBuf::from(r"C:\e\Doubt.md")).await.expect("forget");
    assert!(s.lessons().place_of(WorkRef::Essay(over)).await.expect("place").is_none());
}

fn junk_dialogue(id: DialogueId, course: CourseId) -> crate::NewDialogue {
    crate::NewDialogue { id, ..new_dialogue(seed(place(course, "dream")), "junk") }
}

#[tokio::test]
async fn lessons_come_along_from_another_copy() {
    let (s, dir) = store();
    let ours = CourseId::new();
    s.lessons().add(ours, "med".into(), "ours".into()).await.expect("add");
    let old_db = dir.path().join("old").join("commonbook.sqlite3");
    std::fs::create_dir_all(old_db.parent().expect("dir")).expect("mkdir");
    let old = Store::open(&old_db, StoreOptions::default()).expect("open old");
    let (theirs, ethics, binned) = (CourseId::new(), CourseId::new(), CourseId::new());
    old.lessons().add(binned, "ethics".into(), "an older one".into()).await.expect("add");
    old.lessons().trash(binned).await.expect("trash");
    old.lessons().add(theirs, "med".into(), "theirs".into()).await.expect("add");
    old.lessons().add(ethics, "ethics".into(), "ethics".into()).await.expect("add");
    let mine = keep(&old, note(theirs)).await;
    let talk = old.dialogues().create(new_dialogue(seed(place(theirs, "dream")), "The dream")).await.expect("dialogue");
    old.close(Duration::from_secs(10)).await.expect("close");

    for n in 0..2 {
        let work = dir.path().join(format!("work{n}"));
        std::fs::create_dir_all(&work).expect("mkdir");
        let added = s.add_from(prepare_import(&old_db, &work).expect("prepare")).await.expect("add");
        assert_eq!(added, if n == 0 { Added { notes: 1, dialogues: 1 } } else { Added::default() });
        let mut here: Vec<_> = s.lessons().all().await.expect("all").into_iter().map(|c| c.id).collect();
        here.sort();
        let mut all = vec![ours, ethics];
        all.sort();
        assert_eq!(here, all);
        assert_eq!(s.lessons().trashed().await.expect("trashed")[0].id, binned);
        assert_eq!(s.lessons().source(ours).await.expect("source").expect("there").1, "ours", "the ones here stay");
        // What was made from the other copy's lessons for the same book belongs to the ones here.
        let found: Vec<_> = s.lessons().made_from(ours).await.expect("made from").into_iter().map(|w| w.what).collect();
        assert_eq!(found.len(), 2);
        assert!(found.contains(&WorkRef::Note(mine)) && found.contains(&WorkRef::Dialogue(talk)));
    }
}

/// A copy from before there were lessons.
#[tokio::test]
async fn an_older_copy_without_lessons_is_brought_in() {
    let (s, dir) = store();
    let old_db = dir.path().join("old.sqlite3");
    let old = Store::open(&old_db, StoreOptions::default()).expect("open old");
    let theirs = add(&old, "haecceity is thisness").await.id;
    write(&old, |c| {
        // Brought back to version 5: what later versions added goes.
        c.execute_batch("DROP TABLE course_essays; DROP TABLE courses; DROP TABLE beside; DROP TABLE gathered; DROP TABLE book_marks; DROP TABLE books; DROP TABLE where_stopped;")?;
        c.pragma_update(None, "user_version", 5)
    })
    .await
    .expect("back to version 5");
    old.close(Duration::from_secs(10)).await.expect("close");
    let added = s.add_from(prepare_import(&old_db, dir.path()).expect("prepare")).await.expect("add");
    assert_eq!(added, Added { notes: 1, dialogues: 0 });
    assert!(s.entries().summary(theirs).await.expect("summary").is_some());
    assert!(s.lessons().all().await.expect("all").is_empty());
}
