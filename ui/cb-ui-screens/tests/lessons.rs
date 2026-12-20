//! The pages for lessons: adding them, going through a book with the keyboard, and what the person made from it, which
//! stays whatever becomes of the lessons.

mod common;

use cb_types::{
    Capture, CourseId, CourseView, EntryId, EntryOrigin, LessonPlace, LessonRef, LessonsFrom, SessionState, TabState,
    TurnOptions, WorkRef,
};
use cb_ui_kit::{CommandPalette, Screen, Workspace};
use cb_ui_screens::lessons::{self, Adding, BookPage, HowTo, Page, Says};
use cb_ui_screens::{BookScreen, DialogueScreen, LessonsScreen, TrashScreen};
use common::*;
use gpui_kit::base::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, Entity, px};

/// Lessons of two chapters, the first with two ideas.
const FILE: &str = "---\ncommon-lessons: 1\nid: meno\nwork: Meno\nauthor: Plato\nyear: c. 380 BC\n---\n\
    # Reading the Meno\n\nAbout virtue, and about seeking.\n\n\
    ## What is virtue? {#virtue}\n\n\
    ### Idea: One thing in many {#one}\nText: Socrates asks for the one thing in all the virtues.\n\
    Question: Must there be one?\nA good answer covers:\n- that a swarm is no answer\n\n\
    ### Idea: Colour and shape {#shape}\nText: He shows how to define.\nQuestion: Why shape?\n\n\
    ## The paradox {#paradox}\n\n\
    ### Idea: How can one seek? {#seek}\nText: One seeks neither what one knows nor what one does not know.\n\
    Question: Where does it go wrong?\n\n### Essay questions\n- Can one seek what one does not know?\n";

/// The same without its second chapter.
fn newer() -> String {
    FILE.split("## The paradox").next().unwrap().replace("a swarm", "a swarm of bees")
}

fn have(h: &H) -> CourseId {
    futures_block(h.core.add_lessons(FILE.into(), None))
}

fn at(course: CourseId, chapter: &str, idea: &str) -> LessonRef {
    LessonRef { course, chapter: chapter.into(), idea: Some(idea.into()) }
}

/// A note on "How can one seek?".
fn note(h: &H, course: CourseId, text: &str) -> EntryId {
    let place = LessonPlace {
        at: at(course, "paradox", "seek"),
        course_title: "Reading the Meno".into(),
        chapter_title: "The paradox".into(),
        idea_title: Some("How can one seek?".into()),
    };
    let id = EntryId::new();
    futures_block(h.core.capture(Capture {
        id,
        text: text.into(),
        origin: EntryOrigin::Lesson { place },
        kind_hint: None,
        author: None,
        work: None,
        locator: None,
        user_source: None,
        tags: vec![],
        private: false,
        enrich: false,
        context: None,
    }));
    id
}

/// The page of a book that is in front, once it is read.
fn book(h: &mut H) -> Entity<BookPage> {
    let ws = h.ws.clone();
    h.settle("a book", |cx| matches!(ws.read(cx).active_screen(), Some(Screen::Lessons { id: Some(_) })));
    let screen = h.active::<LessonsScreen>();
    let book = h.cx.update(|cx| screen.read(cx).book().expect("one book").clone());
    h.settle("the lessons", |cx| book.read(cx).page.is_some());
    book
}

fn open_book(h: &mut H, id: CourseId) -> Entity<BookPage> {
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| ws.open(Screen::Lessons { id: Some(id) }, window, cx));
    book(h)
}

fn page(h: &mut H, book: &Entity<BookPage>) -> Page {
    h.cx.update(|cx| book.read(cx).page.clone().expect("a page"))
}

fn turn(h: &mut H, book: &Entity<BookPage>, to: &str) {
    h.with(book, |b, window, cx| b.open(Page::Chapter(to.into()), window, cx));
    h.render();
}

fn view(h: &H, id: CourseId) -> CourseView {
    futures_block(h.core.course(id))
}

/// The dialog about lessons that could not simply be added.
fn says(h: &mut H) -> Entity<Adding> {
    let ws = h.ws.clone();
    h.settle("a dialog", |cx| ws.read(cx).overlay_view().is_some_and(|v| v.clone().downcast::<Adding>().is_ok()));
    h.cx.update(|cx| ws.read(cx).overlay_view().unwrap().clone().downcast::<Adding>().ok().unwrap())
}

fn add(h: &mut H, text: &str) {
    let (any, from) = (h.any(), LessonsFrom::Text(text.into()));
    h.cx.update_window(any, |_, window, cx| lessons::add(from, window, cx)).unwrap();
}

/// Types into the palette and takes what is found.
fn command(h: &mut H, name: &str) {
    h.press("ctrl-p");
    type_text(h, name);
    h.press("enter");
}

fn has(names: &[String], wanted: &str) -> bool {
    names.iter().any(|n| n == wanted)
}

#[test]
fn the_example_is_read_with_the_keyboard() {
    let mut h = open(Screen::Lessons { id: None });
    let screen = h.active::<LessonsScreen>();
    h.settle("no books", |cx| screen.read(cx).list().unwrap().read(cx).books.as_ref().is_some_and(Vec::is_empty));
    press_named(&mut h, cb_text::lessons::INCLUDED[0].title);
    let book = book(&mut h);
    let id = h.cx.update(|cx| book.read(cx).id);
    let v = view(&h, id);
    let chapters: Vec<_> = v.course.chapters.iter().map(|c| Page::Chapter(c.id.clone())).collect();
    let ws = h.ws.clone();
    h.settle("its name", |cx| ws.read(cx).tabs.iter().any(|t| t.title == v.course.title));
    assert_eq!(page(&mut h, &book), Page::Front);

    h.press("alt-down");
    assert_eq!(page(&mut h, &book), chapters[0]);
    h.press("alt-down");
    assert_eq!(page(&mut h, &book), chapters[1]);
    h.press("alt-up");
    assert_eq!(page(&mut h, &book), chapters[0]);
    h.settle("where they are", |cx| {
        let at = book.read(cx).view.as_ref().and_then(|v| v.at.clone());
        at.is_some_and(|at| Page::Chapter(at.chapter) == chapters[0])
    });

    // The words of the chapter are there, and what helps with an idea only when it is asked for.
    let first = &v.course.chapters[0];
    let names = control_names(&mut h);
    assert!(has(&names, &first.title) && first.ideas.iter().all(|i| has(&names, &i.title)), "{names:?}");
    let covers = format!("{}/{}/looks-for", first.id, first.ideas[0].id);
    press_named(&mut h, &format!("What the lesson looks for: {}", first.ideas[0].title));
    h.with(&book, |b, _, _| assert!(b.is_unfolded(&covers)));

    h.with(&book, |b, window, cx| window.focus(&b.focus, cx));
    h.press("pagedown");
    h.render();
    h.cx.update(|cx| assert!(book.read(cx).scroll.offset().y < px(0.)));
    turn(&mut h, &book, &v.course.chapters[1].id);
    h.cx.update(|cx| assert_eq!(book.read(cx).scroll.offset().y, px(0.), "a chapter begins at its beginning"));

    // At an idea, from elsewhere.
    let idea = v.course.chapters[1].ideas.last().unwrap();
    let to = at(id, &v.course.chapters[1].id, &idea.id);
    h.with(&ws, |ws, window, cx| ws.open(Screen::Book, window, cx));
    let any = h.any();
    h.cx.update_window(any, |_, window, cx| lessons::show(to, window, cx)).unwrap();
    h.render();
    h.render();
    h.cx.update(|cx| assert!(book.read(cx).scroll.offset().y < px(-200.)));
    assert_eq!(tab_count(&mut h), 3, "it is the same tab");
}

#[test]
fn tab_scrolls_to_what_it_reaches() {
    let h = open(Screen::Book);
    let check = futures_block(h.core.check_lessons(LessonsFrom::Text(cb_text::lessons::INCLUDED[0].text.into())));
    let id = futures_block(h.core.add_lessons(check.text, None));
    let chapter = view(&h, id).course.chapters[0].id.clone();
    futures_block(h.core.leave_off(LessonRef { course: id, chapter, idea: None }));

    // A window like the one of the app: its outermost part is the kit's, which follows the keyboard.
    let mut cx = gpui_kit::TestAppContext::single();
    cx.update(|cx| {
        cb_ui_kit::init(cx, h.core.clone());
        cb_ui_screens::register(cx);
    });
    let win = cx.open_window(gpui_kit::size(px(1440.), px(900.)), |window, cx| {
        let ws = cx.new(|cx| Workspace::new(Screen::Lessons { id: Some(id) }, window, cx));
        Root::new(ws, window, cx)
    });
    let any = win.into();
    let frame = |cx: &mut gpui_kit::TestAppContext| {
        cx.run_until_parked();
        cx.update_window(any, |_, window, cx| window.render_frame(cx)).unwrap();
    };
    let mut scroll = None;
    for _ in 0..200 {
        frame(&mut cx);
        let found = cx.update(|cx| {
            let ws = Workspace::global(cx)?;
            let front = ws.read(cx).tabs.first()?.view.view.clone().downcast::<LessonsScreen>().ok()?;
            let book = front.read(cx).book()?.clone();
            matches!(book.read(cx).page, Some(Page::Chapter(_))).then(|| book.read(cx).scroll.clone())
        });
        if found.is_some() {
            scroll = found;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let scroll = scroll.expect("the chapter");
    let followed = (0..80).any(|_| {
        cx.update_window(any, |_, window, cx| window.press("tab", cx)).unwrap();
        frame(&mut cx);
        scroll.offset().y < px(-100.)
    });
    assert!(followed);
}

#[test]
fn what_was_made_from_an_idea_stands_under_it() {
    let mut h = open(Screen::Book);
    let id = have(&h);
    let text = "Seeking is remembering.";
    let mine = note(&h, id, text);
    let talk = futures_block(h.core.discuss_idea(at(id, "paradox", "seek"), false)).id;
    futures_block(h.core.send_turn(talk, "It confuses two kinds of knowing.".into(), TurnOptions::default()));
    let question = "Can one seek what one does not know?";
    let chapter = LessonRef { idea: None, ..at(id, "paradox", "seek") };
    let essay = futures_block(h.core.begin_lesson_essay(chapter, question.into()));
    futures_block(h.core.open_essay(essay));

    let book = open_book(&mut h, id);
    turn(&mut h, &book, "paradox");
    h.settle("all of it", |cx| book.read(cx).view.as_ref().is_some_and(|v| v.yours.len() == 3));
    let title_of = |v: &CourseView, what| v.yours.iter().find(|w| w.what == what).map(|w| w.title.clone()).unwrap();
    let v = view(&h, id);
    let (a, b) = (title_of(&v, WorkRef::Note(mine)), title_of(&v, WorkRef::Essay(essay)));
    let names = control_names(&mut h);
    assert!(has(&names, &format!("Note: {a}")) && has(&names, &format!("Essay: {b}")), "{names:?}");
    assert!(has(&names, "Go on with the dialogue: How can one seek?"), "{names:?}");
    assert!(!has(&names, "Discuss: How can one seek?"));
    h.with(&book, |b, _, _| {
        assert_eq!(b.place("seek").map(|p| (p.chapter_title, p.idea_title.unwrap())), Some(("The paradox".into(), "How can one seek?".into())));
        let source = b.source().unwrap();
        assert_eq!((source.author.as_deref(), source.work.as_str(), source.year), (Some("Plato"), "Meno", None));
    });

    press_named(&mut h, &format!("Note: {a}"));
    let notes = h.active::<BookScreen>();
    h.cx.update(|cx| assert_eq!(notes.read(cx).selected, Some(mine)));
    futures_block(h.core.delete_entry(mine, cb_types::DeleteMode::SoftDelete));
    h.settle("a note in the trash is not listed", |cx| book.read(cx).view.as_ref().is_some_and(|v| v.yours.len() == 2));
}

#[test]
fn newer_lessons_never_take_what_was_made_from_the_older_ones() {
    let mut h = open(Screen::Book);
    let id = have(&h);
    note(&h, id, "Seeking is remembering.");
    let page_ = open_book(&mut h, id);
    turn(&mut h, &page_, "paradox");

    add(&mut h, &newer());
    let asks = says(&mut h);
    h.cx.update(|cx| {
        let Says::Known(known, _) = &asks.read(cx).says else { panic!("a question") };
        assert_eq!((known.id, known.changed, known.gone), (id, 1, 1));
    });
    assert_eq!(view(&h, id).course.chapters.len(), 2, "nothing changes before the answer");
    press_named(&mut h, "Update");
    h.settle("the newer ones", |cx| page_.read(cx).view.as_ref().is_some_and(|v| v.course.chapters.len() == 1));
    // Their chapter is gone, so the page is another one; the last of them holds the note.
    let pages = h.cx.update(|cx| page_.read(cx).pages());
    assert_eq!(pages, [Page::Front, Page::Chapter("virtue".into()), Page::Gone]);
    assert!(pages.contains(&page(&mut h, &page_)));
    h.with(&page_, |b, window, cx| b.open(Page::Gone, window, cx));
    let names = control_names(&mut h);
    assert!(has(&names, "How can one seek?") && names.iter().any(|n| n.starts_with("Note: ")), "{names:?}");

    h.with(&page_, |b, window, cx| b.back_to_before(window, cx));
    h.settle("the older ones", |cx| page_.read(cx).view.as_ref().is_some_and(|v| v.course.chapters.len() == 2));
    assert!(!h.cx.update(|cx| page_.read(cx).pages()).contains(&Page::Gone), "the note is under its idea again");
}

#[test]
fn mistakes_are_listed_to_be_copied_and_nothing_is_added() {
    let mut h = open(Screen::Book);
    h.cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(FILE.replace("Question: Why shape?", "Why shape?")));
    command(&mut h, "from the clipboard");
    let list = says(&mut h);
    let mistakes = h.cx.update(|cx| match &list.read(cx).says {
        Says::Mistakes(m) => m.clone(),
        other => panic!("{other:?}"),
    });
    assert!(mistakes.len() == 1 && mistakes[0].starts_with("Line ") && mistakes[0].contains("no question"), "{mistakes:?}");
    press_named(&mut h, "Copy the list");
    let copied = h.cx.read_from_clipboard().and_then(|c| c.text()).unwrap();
    assert!(copied.contains(&mistakes[0]), "{copied}");
    h.press("escape");
    assert!(!h.has_overlay() && futures_block(h.core.courses()).is_empty());

    command(&mut h, "how to write");
    press_named(&mut h, "Copy");
    let copied = h.cx.read_from_clipboard().and_then(|c| c.text()).unwrap();
    assert_eq!(copied, cb_text::lessons::HOW_TO);
    let ws = h.ws.clone();
    h.cx.update(|cx| assert!(ws.read(cx).overlay_view().unwrap().clone().downcast::<HowTo>().is_ok()));
}

#[test]
fn lessons_come_from_a_file_and_a_copy_goes_to_one() {
    let mut h = open(Screen::Book);
    let id = have(&h);
    let page_ = open_book(&mut h, id);
    h.with(&page_, |b, window, cx| b.save_copy(window, cx));
    let to = futures_block(h.core.essays_folder()).now.join("copy.md");
    h.cx.simulate_new_path_selection(|_| Some(to.clone()));
    let ws = h.ws.clone();
    h.settle("saved", |cx| ws.read(cx).told().is_some_and(|t| t == "Copy saved"));
    h.with(&ws, |ws, window, cx| ws.open(Screen::Book, window, cx));

    command(&mut h, "from a file");
    h.settle("the file dialog", |_| true);
    assert!(h.cx.did_prompt_for_paths());
    h.cx.simulate_path_prompt_response(|_| Some(vec![to]));
    // They are the same: the book opens, and nothing is asked.
    book(&mut h);
    h.settle("said", |cx| ws.read(cx).told().is_some_and(|t| t.contains("already")));
    assert!(!h.has_overlay() && futures_block(h.core.courses()).len() == 1);

    h.with(&ws, |ws, window, cx| ws.open(Screen::Book, window, cx));
    h.press("ctrl-p");
    type_text(&mut h, "reading the m");
    let palette = h.cx.update(|cx| ws.read(cx).overlay_view().unwrap().clone().downcast::<CommandPalette>().ok().unwrap());
    h.settle("the book by its title", |cx| palette.read(cx).labels(cx).iter().any(|l| l == "Reading the Meno"));
    h.press("enter");
    book(&mut h);
}

#[test]
fn lessons_in_the_trash_are_brought_back_from_their_tab() {
    let mut h = open(Screen::Book);
    let id = have(&h);
    note(&h, id, "Seeking is remembering.");
    let page_ = open_book(&mut h, id);
    turn(&mut h, &page_, "paradox");
    h.with(&page_, |b, window, cx| b.remove(window, cx));
    h.settle("in the trash", |cx| page_.read(cx).view.as_ref().is_some_and(|v| v.deleted));

    // Also at the next start.
    let tab = TabState { kind: TabState::LESSONS.into(), target: id.to_string(), ..TabState::default() };
    futures_block(h.core.save_session(SessionState { tabs: vec![tab], ..SessionState::default() }));
    let mut h = open_on(h.core.clone(), None);
    let ws = h.ws.clone();
    h.settle("the tab", |cx| ws.read(cx).active.is_some());
    let screen = h.active::<LessonsScreen>();
    let again = h.cx.update(|cx| screen.read(cx).book().unwrap().clone());
    h.settle("read", |cx| again.read(cx).view.is_some());
    press_named(&mut h, "Bring back");
    h.settle("back", |cx| again.read(cx).view.as_ref().is_some_and(|v| !v.deleted && v.yours.len() == 1));
    assert_eq!(page(&mut h, &again), Page::Chapter("paradox".into()), "where they were");
    assert_eq!(futures_block(h.core.courses()).len(), 1);
}

/// From the page of a chapter into a dialogue, a note and an essay, and from each of them back to the idea.
#[test]
fn from_an_idea_and_back() {
    let mut h = open(Screen::Welcome);
    let id = have(&h);
    let shape = at(id, "virtue", "shape");
    let ws = h.ws.clone();
    let front = |h: &mut H| {
        let ws = h.ws.clone();
        h.cx.update(|cx| ws.read(cx).active_screen().cloned())
    };
    let b = open_book(&mut h, id);
    turn(&mut h, &b, "virtue");

    press_named(&mut h, "Discuss: Colour and shape");
    h.settle("the dialogue", |cx| matches!(ws.read(cx).active_screen(), Some(Screen::Dialogue { id: Some(_) })));
    let d = h.active::<DialogueScreen>();
    h.settle("its question", |cx| d.read(cx).view.is_some());
    let said: Vec<_> = h.cx.update(|cx| d.read(cx).view.as_ref().unwrap().turns.iter().map(|t| t.content.clone()).collect());
    assert!(said.iter().any(|s| s == "Why shape?"), "{said:?}");
    type_text(&mut h, "Because everybody knows it.");
    h.press("ctrl-enter");
    h.settle("an answer", |cx| d.read(cx).view.as_ref().unwrap().turns.len() > 2 && !d.read(cx).is_busy());
    // From another chapter's page the line over the dialogue leads back to the idea.
    turn(&mut h, &b, "paradox");
    press_named(&mut h, "Go to the idea Colour and shape");
    assert_eq!(front(&mut h), Some(Screen::Lessons { id: Some(id) }));
    h.settle("the idea's chapter", |cx| b.read(cx).page == Some(Page::Chapter("virtue".into())));
    let goes_on = "Go on with the dialogue: Colour and shape";
    for _ in 0..60 {
        if has(&control_names(&mut h), goes_on) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    press_named(&mut h, goes_on);
    h.settle("the same dialogue", |cx| matches!(ws.read(cx).active_screen(), Some(Screen::Dialogue { .. })));
    assert!(h.active::<DialogueScreen>() == d, "it is the one that was begun");

    open_book(&mut h, id);
    press_named(&mut h, "Write a note: Colour and shape");
    h.settle("the box", |cx| ws.read(cx).has_overlay());
    let cap = capture_box(&mut h);
    assert_eq!(h.cx.update(|cx| cap.read(cx).lesson.clone().map(|l| l.at)), Some(shape.clone()));
    type_text(&mut h, "Shape is known before it is defined.");
    h.press("ctrl-enter");
    h.settle("kept", |cx| !ws.read(cx).has_overlay());

    press_named(&mut h, "Begin an essay: Colour and shape");
    h.settle("the essay", |cx| matches!(ws.read(cx).active_screen(), Some(Screen::Essay { doc: Some(_) })));
    let made = view(&h, id).yours;
    assert_eq!(made.iter().filter(|w| w.at == shape).count(), 3, "{made:?}");
}

/// Lessons that come back from the trash are there again in a page that was left open.
#[test]
fn an_open_page_follows_the_trash() {
    let mut h = open(Screen::Welcome);
    let id = have(&h);
    let b = open_book(&mut h, id);
    let gone = |h: &mut H, b: &Entity<BookPage>| h.cx.update(|cx| b.read(cx).view.as_ref().unwrap().deleted);
    assert!(!gone(&mut h, &b));
    futures_block(h.core.remove_lessons(id));
    h.settle("in the trash", |cx| b.read(cx).view.as_ref().unwrap().deleted);
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| ws.open(Screen::Trash, window, cx));
    let trash = h.active::<TrashScreen>();
    h.settle("the trash", |cx| trash.read(cx).items.as_ref().is_some_and(|i| !i.is_empty()));
    press_named(&mut h, "Restore");
    h.settle("back", |cx| !b.read(cx).view.as_ref().unwrap().deleted);
}
