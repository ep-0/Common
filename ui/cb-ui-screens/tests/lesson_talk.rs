//! What is begun from an idea in the lessons for a book: a dialogue, a note and an essay, and the ways back.

mod common;

use cb_types::{Course, CourseId, EntryOrigin, HostState, LessonRef, LessonsFrom, TrashRef, TurnRole, TurnStatus, WorkRef};
use cb_ui_kit::{CommandPalette, Screen};
use cb_ui_screens::{BookScreen, DialogueScreen, EssayScreen, TrashScreen, from_lesson};
use common::*;
use gpui_kit::Entity;

fn example(h: &H) -> String {
    futures_block(h.core.check_lessons(LessonsFrom::Text(cb_text::lessons::INCLUDED[0].text.into()))).text
}

fn add(h: &H, text: String, update: Option<CourseId>) -> CourseId {
    futures_block(h.core.add_lessons(text, update))
}

/// The lessons that come with the app, and an idea in them with another after it, whose question has a hint and points.
fn lessons(h: &H) -> (Course, LessonRef) {
    let id = add(h, example(h), None);
    let course = futures_block(h.core.course(id)).course;
    let at = course.chapters.iter().find_map(|c| {
        let (idea, _) = c.ideas.iter().zip(c.ideas.iter().skip(1)).find(|(i, _)| {
            i.questions.first().is_some_and(|q| q.hint.is_some() && !q.covers.is_empty())
        })?;
        Some(LessonRef { course: id, chapter: c.id.clone(), idea: Some(idea.id.clone()) })
    });
    let at = at.expect("an idea with a hint");
    (course, at)
}

fn question(course: &Course, at: &LessonRef) -> String {
    course.find(at).and_then(|(_, idea)| idea).expect("the idea").questions[0].text.clone()
}

fn discuss(h: &mut H, at: &LessonRef, again: bool) -> Entity<DialogueScreen> {
    let before = tab_count(h);
    let at = at.clone();
    h.with(&h.ws.clone(), |_, window, cx| from_lesson::discuss(at, again, window, cx));
    let ws = h.ws.clone();
    h.settle("the dialogue", move |cx| ws.read(cx).tabs.len() > before);
    let d = h.active::<DialogueScreen>();
    let page = d.clone();
    h.settle("what it begins with", move |cx| page.read(cx).view.is_some());
    d
}

/// What was said, and by whom.
fn said(h: &mut H, d: &Entity<DialogueScreen>) -> Vec<(TurnRole, String)> {
    h.cx.update(|cx| {
        let turns = d.read(cx).view.clone().expect("a dialogue").turns;
        let live = turns.into_iter().filter(|t| t.status != TurnStatus::Superseded && !t.content.trim().is_empty());
        live.map(|t| (t.role, t.content)).collect()
    })
}

fn wait_for(h: &mut H, d: &Entity<DialogueScreen>, count: usize) -> String {
    for _ in 0..400 {
        h.render();
        let now = said(h, d);
        if now.len() >= count && h.cx.update(|cx| !d.read(cx).is_busy()) {
            return now.last().expect("something was said").1.clone();
        }
        h.cx.executor().advance_clock(std::time::Duration::from_millis(100));
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("{count} turns: {:?}", said(h, d));
}

fn in_the_box(h: &mut H, d: &Entity<DialogueScreen>) -> String {
    h.cx.update(|cx| d.read(cx).composer.read(cx).value().to_string())
}

fn has(h: &mut H, name: &str) -> bool {
    control_names(h).iter().any(|n| n == name)
}

/// Opens the palette, says whether it has `row`, and closes it.
fn palette_has(h: &mut H, row: &str) -> bool {
    h.press("ctrl-p");
    let ws = h.ws.clone();
    let rows = h.cx.update(|cx| {
        let view = ws.read(cx).overlay_view().expect("the palette").clone();
        let palette = view.downcast::<CommandPalette>().ok().expect("the palette");
        palette.read(cx).labels(cx).iter().map(ToString::to_string).collect::<Vec<_>>()
    });
    h.close_overlay();
    rows.iter().any(|r| r == row)
}

#[test]
fn without_the_ai_the_lesson_still_asks_and_helps() {
    let mut h = open_with(Screen::Welcome, |s| s.host = HostState::NotInstalled);
    let (course, at) = lessons(&h);
    let (chapter, idea) = course.find(&at).expect("the idea");
    let (chapter, idea) = (chapter.title.clone(), idea.expect("the idea").clone());
    let d = discuss(&mut h, &at, false);
    assert_eq!(said(&mut h, &d), [(TurnRole::Assistant, idea.questions[0].text.clone())]);
    for name in ["All lessons", &format!("Go to the chapter {chapter}"), &format!("Go to the idea {}", idea.title)] {
        assert!(has(&mut h, name), "{name}");
    }
    assert!(!has(&mut h, "What am I missing?"), "nothing was said yet");
    assert!(!has(&mut h, "The last answer"), "the lesson's words can't be answered again");

    // What is typed stays in the box while the lesson speaks.
    type_text(&mut h, "Half an answer");
    press_named(&mut h, "Give me a hint");
    assert_eq!(wait_for(&mut h, &d, 2), idea.questions[0].hint.clone().expect("a hint"));
    assert!(!has(&mut h, "Give me a hint"), "it was given");
    assert!(!has(&mut h, "The last answer"));
    type_text(&mut h, ", and more");
    assert_eq!(in_the_box(&mut h, &d), "Half an answer, and more", "the keyboard is in the box again");
    for (n, q) in idea.questions.iter().enumerate().skip(1) {
        press_named(&mut h, "Next question");
        assert_eq!(wait_for(&mut h, &d, 2 + n), q.text);
    }
    assert!(!has(&mut h, "Next question"));
    assert_eq!(in_the_box(&mut h, &d), "Half an answer, and more");

    // "Lessons" in the line over it leads to all of them.
    press_named(&mut h, "All lessons");
    h.render();
    let ws = h.ws.clone();
    let front = h.cx.update(|cx| ws.read(cx).active.map(|ix| ws.read(cx).tabs[ix].screen.clone()));
    assert_eq!(front, Some(Screen::Lessons { id: None }));
}

#[test]
fn an_idea_is_talked_over_and_leads_to_the_next() {
    let mut h = open(Screen::Welcome);
    let (course, at) = lessons(&h);
    let d = discuss(&mut h, &at, false);
    type_text(&mut h, "Because he wants something firm.");
    h.press("ctrl-enter");
    wait_for(&mut h, &d, 3);
    assert_eq!(in_the_box(&mut h, &d), "");
    assert!(!has(&mut h, "Give me a hint"), "that is for before an answer");
    let names = control_names(&mut h);
    let moves = h.cx.update(|cx| d.read(cx).view.as_ref().expect("a dialogue").state.moves.clone());
    let lessons = ["What am I missing?", "Next question"];
    let over_the_box = names.iter().filter(|n| {
        lessons.contains(&n.as_str()) || n.starts_with("Next idea: ") || moves.iter().any(|(_, label)| label == *n)
    });
    assert!(over_the_box.count() <= 4, "{names:?}");
    press_named(&mut h, "What am I missing?");
    wait_for(&mut h, &d, 4);
    assert_eq!(said(&mut h, &d)[3].0, TurnRole::Assistant, "only the answer to it is shown");

    while has(&mut h, "Next question") {
        let count = said(&mut h, &d).len();
        press_named(&mut h, "Next question");
        wait_for(&mut h, &d, count + 1);
    }
    let (next, title) =
        h.cx.update(|cx| d.read(cx).view.as_ref()?.lesson.clone()?.next_idea).expect("another idea follows");
    let before = tab_count(&mut h);
    press_named(&mut h, &format!("Next idea: {title}"));
    let ws = h.ws.clone();
    h.settle("the next idea", move |cx| ws.read(cx).tabs.len() > before);
    let after = h.active::<DialogueScreen>();
    wait_for(&mut h, &after, 1);
    assert_eq!(said(&mut h, &after), [(TurnRole::Assistant, question(&course, &next))]);

    // "Start again" begins another one; the one with something in it stays the idea's until something is said there.
    let first = h.cx.update(|cx| d.read(cx).view.as_ref().expect("a dialogue").id);
    let before = tab_count(&mut h);
    h.with(&d, |d, window, cx| d.start_again(window, cx));
    let ws = h.ws.clone();
    h.settle("a new one", move |cx| ws.read(cx).tabs.len() > before);
    let again = h.active::<DialogueScreen>();
    wait_for(&mut h, &again, 1);
    assert_ne!(h.cx.update(|cx| again.read(cx).view.as_ref().expect("a dialogue").id), first);
    assert!(said(&mut h, &d).len() > 3, "nothing is gone from the old one");
}

#[test]
fn a_note_belongs_to_its_idea_and_leads_back() {
    let mut h = open(Screen::Welcome);
    let (course, at) = lessons(&h);
    h.press("ctrl-j");
    type_text(&mut h, "Half a thought");
    h.close_overlay();

    let d = discuss(&mut h, &at, false);
    let write = |h: &mut H| {
        h.with(&d, |d, window, cx| d.write_note(window, cx));
        let ws = h.ws.clone();
        h.settle("the box", move |cx| ws.read(cx).has_overlay());
        capture_box(h)
    };
    let cap = write(&mut h);
    assert_eq!(captured(&mut h), "", "what waits goes on waiting");
    assert!(has(&mut h, &question(&course, &at)), "the question stands in the box");
    let (source, place) = h.cx.update(|cx| (cap.read(cx).source.clone(), cap.read(cx).lesson.clone()));
    assert_eq!((source.expect("a book").work, place.expect("an idea").at), (course.work.clone(), at.clone()));
    // Closed by mistake and opened for the same idea again, it goes on where it was.
    type_text(&mut h, "One needs");
    h.close_overlay();
    let cap = write(&mut h);
    assert!(captured(&mut h).ends_with("One needs"), "{}", captured(&mut h));
    type_text(&mut h, " a firm beginning.");
    h.press("ctrl-enter");
    h.settle("kept", |cx| cap.read(cx).kept);

    let yours = futures_block(h.core.course(at.course)).yours;
    let WorkRef::Note(note) = yours.iter().find(|w| w.at == at).expect("it is under the idea").what else {
        panic!("a note: {yours:?}");
    };
    let detail = futures_block(h.core.entry_detail(note)).expect("the note");
    assert!(matches!(&detail.origin, EntryOrigin::Lesson { place } if place.at == at), "{:?}", detail.origin);
    assert!(detail.summary.display_text.contains("One needs a firm beginning."));

    // Its page leads back, for as long as the lessons are there.
    h.with(&h.ws.clone(), |ws, window, cx| ws.open(Screen::Book, window, cx));
    let book = h.active::<BookScreen>();
    h.with(&book, |b, _, cx| b.select(note, cx));
    h.settle("the note", |cx| book.read(cx).made_from.is_some());
    let line = format!("Lessons: {}", course.find(&at).expect("the chapter").0.title);
    assert!(has(&mut h, &line));
    futures_block(h.core.remove_lessons(at.course));
    futures_block(h.core.delete_for_good(vec![TrashRef::Lessons(at.course)]));
    h.with(&book, |b, _, cx| b.refresh_selected(cx));
    h.settle("the lessons are gone", |cx| book.read(cx).made_from.as_ref().is_some_and(|m| m.course.is_none()));
    assert!(!has(&mut h, &line), "only words are left");
    assert!(futures_block(h.core.entry_detail(note)).is_some(), "the note stays");
}

#[test]
fn two_drafts_that_become_one_stay_about_the_idea() {
    let mut h = open(Screen::Welcome);
    let (_, at) = lessons(&h);
    h.press("ctrl-j");
    type_text(&mut h, "Half a thought");
    h.close_overlay();
    let d = discuss(&mut h, &at, false);
    h.with(&d, |d, window, cx| d.write_note(window, cx));
    let ws = h.ws.clone();
    h.settle("the box", move |cx| ws.read(cx).has_overlay());
    type_text(&mut h, "About the idea");
    h.close_overlay();
    h.press("ctrl-j");
    assert_eq!(captured(&mut h), "Half a thought\n\nAbout the idea", "neither is lost");
    let cap = capture_box(&mut h);
    assert_eq!(h.cx.update(|cx| cap.read(cx).lesson.clone().map(|l| l.at)), Some(at));
}

#[test]
fn an_essay_begun_from_a_question_leads_back_to_its_chapter() {
    let mut h = open(Screen::Welcome);
    let (course, at) = lessons(&h);
    let d = discuss(&mut h, &at, false);
    assert!(palette_has(&mut h, "Go to the chapter"));
    h.with(&d, |d, window, cx| d.begin_essay(window, cx));
    let ws = h.ws.clone();
    h.settle("the essay", move |cx| {
        let ws = ws.read(cx);
        ws.active.is_some_and(|ix| matches!(ws.tabs[ix].screen, Screen::Essay { doc: Some(_) }))
    });
    let essay = h.active::<EssayScreen>();
    h.settle("it opens", |cx| essay.read(cx).doc.is_some());
    let doc = h.cx.update(|cx| essay.read(cx).doc.clone().expect("a file"));
    let begins = question(&course, &at).chars().take(12).collect::<String>();
    assert!(doc.title.starts_with(&begins), "{} is named after the question", doc.title);
    let place = futures_block(h.core.lesson_of(WorkRef::Essay(doc.id))).expect("a chapter");
    assert_eq!(place.at, at);
    for _ in 0..40 {
        h.render();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(palette_has(&mut h, "Go to the chapter"));
    h.with(&h.ws.clone(), |ws, window, cx| ws.open(Screen::Book, window, cx));
    assert!(!palette_has(&mut h, "Go to the chapter"), "that page is from no chapter");
}

#[test]
fn lessons_are_deleted_for_good_only_after_a_question() {
    let mut h = open(Screen::Welcome);
    let text = example(&h);
    let old = add(&h, text.clone(), None);
    futures_block(h.core.remove_lessons(old));
    // Other lessons for the same book have taken their place meanwhile.
    let other = text.replacen("\nid: ", "\nid: new-", 1);
    let new = add(&h, other, None);
    add(&h, text, Some(new));

    h.with(&h.ws.clone(), |ws, window, cx| ws.open(Screen::Trash, window, cx));
    let trash = h.active::<TrashScreen>();
    h.settle("the trash", |cx| trash.read(cx).items.as_ref().is_some_and(|i| !i.is_empty()));
    press_named(&mut h, "Restore");
    let refused = "You already have lessons for this book: Remove those first to bring these back.";
    let mut shown = false;
    for _ in 0..40 {
        shown = shown || has(&mut h, refused);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(shown, "{:?}", control_names(&mut h));

    press_named(&mut h, "Delete for good");
    let question = "Delete these lessons for good? Your notes, dialogues and essays stay. This cannot be undone.";
    assert!(has(&mut h, question), "{:?}", control_names(&mut h));
    h.with(&trash, |t, window, cx| t.delete_for_good(window, cx));
    h.settle("they are gone", |cx| trash.read(cx).items.as_ref().is_some_and(Vec::is_empty));
    assert_eq!(futures_block(h.core.courses()).iter().map(|c| c.id).collect::<Vec<_>>(), [new]);
}
