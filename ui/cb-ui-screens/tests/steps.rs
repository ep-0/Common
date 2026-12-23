//! A lesson of a course as steps: something to watch and to read, each with the notes on it beside, and questions. There
//! is no web view here: what YouTube's player tells is put in by hand.

mod common;

use cb_types::settings::SettingsEdit;
use cb_types::{CourseId, CourseView, LessonStep, SessionState, TabState};
use cb_ui_kit::Screen;
use cb_ui_screens::lessons::{BookPage, Page};
use cb_ui_screens::{EssayScreen, LessonsScreen, VideoScreen, WebScreen};
use common::*;
use gpui_kit::{AppContext as _, Entity, px, size};

const FILE: &str = "---\ncommon-lessons: 1\nid: motion\nwork: Motion\nauthor: Somebody\n---\n\n\
    ## The third law {#third}\nPart: Week 1: Forces\nGoal: You find the partner of a force.\n\
    Watch: Look at the arrows.\n\
    - [Pushing](https://youtu.be/aaaaaaaaaaa) (4 min)\n- [Pulling](https://youtu.be/bbbbbbbbbbb?t=30) (2 min)\n\
    Read: Two pages.\n- [The book, page 12](https://example.org/book.pdf#page=12)\n\
    Topics:\n- Pairs of forces\n- Where they act\n\n\
    ### Check yourself\nQuestion: What pushes back?\nHint: Think of the wall.\nAnswer: The wall.\n\n\
    ## Friction {#friction}\nPart: Week 1: Forces\n\
    Read:\n- [The book, page 20](https://example.org/book.pdf#page=20)\n";

const BOOK: &str = "https://example.org/book.pdf#page=12";

/// The first lesson of the course, in a window with room for two pages.
fn lesson() -> (H, CourseId, Entity<BookPage>) {
    let mut h = open(Screen::Welcome);
    h.cx.simulate_window_resize(h.any(), size(px(1500.), px(900.)));
    let id = futures_block(h.core.add_lessons(FILE.into(), None));
    let book = go_to(&mut h, id);
    (h, id, book)
}

fn go_to(h: &mut H, id: CourseId) -> Entity<BookPage> {
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| ws.open(Screen::Lessons { id: Some(id) }, window, cx));
    let screen = h.active::<LessonsScreen>();
    let book = h.cx.update(|cx| screen.read(cx).book().expect("one course").clone());
    h.settle("the lessons", |cx| book.read(cx).page.is_some());
    h.with(&book, |b, window, cx| b.open(Page::Chapter("third".into()), window, cx));
    h.render();
    book
}

fn view(h: &H, id: CourseId) -> CourseView {
    futures_block(h.core.course(id))
}

fn is_there(h: &mut H, name: &str) -> bool {
    control_names(h).iter().any(|n| n == name)
}

fn tab<T: 'static>(h: &mut H) -> Option<Entity<T>> {
    let ws = h.ws.clone();
    h.cx.update(|cx| ws.read(cx).tabs.iter().find_map(|t| t.view.view.clone().downcast::<T>().ok()))
}

/// The notes, once they are open and read.
fn notes(h: &mut H) -> Entity<EssayScreen> {
    let ws = h.ws.clone();
    h.settle("the notes", |cx| {
        let essay = ws.read(cx).tabs.iter().find_map(|t| t.view.view.clone().downcast::<EssayScreen>().ok());
        essay.is_some_and(|e| e.read(cx).editor.read(cx).save_markdown().contains("Pairs of forces"))
    });
    tab(h).expect("the notes")
}

fn text_of(h: &mut H, notes: &Entity<EssayScreen>) -> String {
    h.cx.update(|cx| notes.read(cx).editor.read(cx).save_markdown())
}

fn hear(h: &mut H, video: &Entity<VideoScreen>, state: i32, at: f64, id: &str) {
    let tells = serde_json::json!({
        "state": state, "at": at, "length": 2400, "rate": 1, "volume": 100, "muted": false, "video": id, "title": "",
    });
    h.with(video, |v, _, cx| v.hear(&tells.to_string(), cx));
    h.render();
}

#[test]
fn one_step_is_open_and_the_next_follows() {
    let (mut h, id, book) = lesson();
    assert!(is_there(&mut h, "Watch with notes") && !is_there(&mut h, "Read with notes"));
    assert!(is_there(&mut h, "Watch: 2 videos, 6 min. Step 1 of 3"));
    press_named(&mut h, "Done");
    assert!(is_there(&mut h, "Read with notes") && !is_there(&mut h, "Watch with notes"));
    assert!(is_there(&mut h, "Watch: 2 videos, 6 min. Step 1 of 3, done"));
    press_named(&mut h, "Done");
    assert!(is_there(&mut h, "Hint: What pushes back?") && is_there(&mut h, "Answer: What pushes back?"));
    press_named(&mut h, "Done");
    let core = h.core.clone();
    h.settle("it is kept", |_| futures_block(core.course(id)).done.len() == 3);
    let v = view(&h, id);
    assert!(v.is_finished(&v.course.chapters[0]) && !v.is_finished(&v.course.chapters[1]));

    // One that is done can be opened again, and be done no longer.
    press_named(&mut h, "Read: The book, page 12. Step 2 of 3, done");
    press_named(&mut h, "Mark as not done");
    h.settle("it is kept", |_| futures_block(core.course(id)).done.len() == 2);
    assert!(is_there(&mut h, "Read with notes") && is_there(&mut h, "Done"));
    assert!(!view(&h, id).is_done("third", LessonStep::Read));

    // Another lesson begins with its own first step.
    h.with(&book, |b, window, cx| b.open(Page::Chapter("friction".into()), window, cx));
    h.render();
    assert!(is_there(&mut h, "Read: The book, page 20. Step 1 of 1") && is_there(&mut h, "Read with notes"));
}

#[test]
fn a_video_opens_beside_its_notes() {
    let (mut h, id, _) = lesson();
    press_named(&mut h, "Watch with notes");
    let sheet = notes(&mut h);
    let video = tab::<VideoScreen>(&mut h).expect("the video");
    assert_eq!(h.cx.update(|cx| video.read(cx).youtube_id().map(str::to_owned)).as_deref(), Some("aaaaaaaaaaa"));
    let any = h.any();
    let ws = h.ws.clone();
    let both = h.cx.update_window(any, |_, window, cx| ws.read(cx).both_in_sight(window)).unwrap();
    assert!(both, "the notes are beside the video");

    // The keyboard is under the first heading, and what is written there stays there.
    type_text(&mut h, "They come in twos.");
    let text = text_of(&mut h, &sheet);
    assert!(text.starts_with("# The third law\n\nFrom Motion, Week 1: Forces\n"), "{text}");
    assert!(text.contains("## Pairs of forces\n\nThey come in twos.\n\n## Where they act"), "{text}");
    assert!(!text.contains("\n\n\n"), "nothing is left of the empty lines: {text}");
    let core = h.core.clone();
    h.settle("it is saved", |_| {
        let yours = futures_block(core.course(id)).yours;
        yours.iter().any(|w| w.title == "The third law")
    });

    // Asked for again, there are the same notes and the same video.
    let tabs = tab_count(&mut h);
    go_to(&mut h, id);
    press_named(&mut h, "Watch with notes");
    h.settle("the notes again", |cx| {
        let ws = ws.read(cx);
        ws.active.is_some_and(|ix| matches!(ws.tabs[ix].screen, Screen::Essay { doc: Some(_) }))
    });
    assert!(tab_count(&mut h) <= tabs + 1);
    assert!(text_of(&mut h, &sheet).contains("They come in twos."));
}

#[test]
fn notes_without_a_word_leave_nothing_behind() {
    let (mut h, id, _) = lesson();
    press_named(&mut h, "Watch with notes");
    notes(&mut h);
    let core = h.core.clone();
    assert_eq!(futures_block(core.course(id)).yours.len(), 1);
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| {
        let ix = ws.tabs.iter().position(|t| matches!(t.screen, Screen::Essay { .. })).expect("the notes");
        ws.close_tab(ix, window, cx);
    });
    h.settle("they go", |_| futures_block(core.course(id)).yours.is_empty());
}

#[test]
fn the_videos_of_a_lesson_follow_one_another() {
    let (mut h, id, _) = lesson();
    press_named(&mut h, "Watch with notes");
    notes(&mut h);
    let video = tab::<VideoScreen>(&mut h).expect("the video");
    h.settle("its lesson", |cx| video.read(cx).in_lesson().is_some());
    h.with(&video, |v, _, cx| v.hear(r#"{"here":true}"#, cx));
    hear(&mut h, &video, 1, 5., "aaaaaaaaaaa");
    let tabs = tab_count(&mut h);
    let before = h.cx.update(|cx| video.read(cx).page_now());
    press_named(&mut h, "Next: Pulling");
    let now = h.cx.update(|cx| {
        let v = video.read(cx);
        (v.youtube_id().map(str::to_owned), v.title.to_string(), v.snapshot.position_secs)
    });
    assert_eq!(now, (Some("bbbbbbbbbbb".to_owned()), "Pulling".to_owned(), 30.));
    assert_eq!(tab_count(&mut h), tabs, "it plays in the same tab");
    assert!(h.cx.update(|cx| video.read(cx).is_playing()));
    // The page of the one before may still tell something.
    let late = r#"{"state":1,"at":6,"length":240,"rate":1,"volume":100,"muted":false,"video":"aaaaaaaaaaa","title":"Pushing"}"#;
    h.with(&video, |v, _, cx| {
        v.hear_from(before, late, cx);
        v.hear_from(before, r#"{"error":150}"#, cx);
    });
    let now = h.cx.update(|cx| {
        let v = video.read(cx);
        (v.youtube_id().map(str::to_owned), v.title.to_string(), v.snapshot.error.is_some())
    });
    assert_eq!(now, (Some("bbbbbbbbbbb".to_owned()), "Pulling".to_owned(), false));
    hear(&mut h, &video, 1, 31., "bbbbbbbbbbb");

    press_named(&mut h, "Back to the lesson");
    let screen = h.active::<LessonsScreen>();
    let book = h.cx.update(|cx| screen.read(cx).book().expect("the course").clone());
    h.settle("the lesson", |cx| book.read(cx).page == Some(Page::Chapter("third".into())));
    assert_eq!(h.cx.update(|cx| book.read(cx).id), id);
}

/// One long video that the lesson has in three parts.
#[test]
fn the_parts_of_one_video_follow_one_another() {
    let mut h = open(Screen::Welcome);
    h.cx.simulate_window_resize(h.any(), size(px(1500.), px(900.)));
    let long = |at: u32| format!("https://youtu.be/aaaaaaaaaaa?t={at}");
    let file = FILE.replace("https://youtu.be/aaaaaaaaaaa", &long(0)).replace("https://youtu.be/bbbbbbbbbbb?t=30", &long(600));
    let file = file.replace("(2 min)\n", &format!("(2 min)\n- [Resting]({}) (1 min)\n", long(1200)));
    let id = futures_block(h.core.add_lessons(file, None));
    go_to(&mut h, id);
    press_named(&mut h, "Watch with notes");
    notes(&mut h);
    let video = tab::<VideoScreen>(&mut h).expect("the video");
    let which = |h: &mut H| h.cx.update(|cx| video.read(cx).in_lesson().map(|(n, all, _)| (n, all)));
    h.settle("its lesson", |cx| video.read(cx).in_lesson().is_some());
    assert_eq!(which(&mut h), Some((1, 3)));
    for (n, next, begins) in [(2, "Next: Pulling", 600.), (3, "Next: Resting", 1200.)] {
        press_named(&mut h, next);
        assert_eq!(which(&mut h), Some((n, 3)));
        // It goes by the time in the video, also when that plays on into the next part or is moved back.
        for (secs, part) in [(begins, n), (1500., 3), (100., 1), (700., 2), (begins, n)] {
            hear(&mut h, &video, 1, secs, "aaaaaaaaaaa");
            h.settle("it is there", |cx| video.read(cx).snapshot.position_secs == secs);
            assert_eq!(which(&mut h), Some((part, 3)));
        }
    }
    assert!(is_there(&mut h, "Back to the lesson"));

    // Clicked in the lesson, the video that is open goes to that part.
    go_to(&mut h, id);
    let name = control_names(&mut h).into_iter().find(|n| n.starts_with("Pulling")).expect("the second part");
    press_named(&mut h, &name);
    h.settle("it is there", |cx| video.read(cx).snapshot.position_secs == 600.);
    assert_eq!(which(&mut h), Some((2, 3)));

    // But it keeps its place if it is in that part already.
    for secs in [600., 1100.] {
        hear(&mut h, &video, 1, secs, "aaaaaaaaaaa");
        h.settle("it is there", |cx| video.read(cx).snapshot.position_secs == secs);
    }
    go_to(&mut h, id);
    press_named(&mut h, &name);
    let ws = h.ws.clone();
    h.settle("the video is in front", |cx| ws.read(cx).in_sight(video.entity_id()));
    assert_eq!(h.cx.update(|cx| video.read(cx).snapshot.position_secs), 1100.);
}

#[test]
fn a_text_opens_beside_its_notes_and_is_there_the_next_time() {
    let (mut h, _, _) = lesson();
    press_named(&mut h, "Done");
    press_named(&mut h, "Read with notes");
    notes(&mut h);
    let page = tab::<WebScreen>(&mut h).expect("the text");
    assert_eq!(h.cx.update(|cx| page.read(cx).at.clone()), BOOK);
    let core = h.core.clone();
    let kept = |core: &std::sync::Arc<dyn cb_api::CoreApi>| {
        futures_block(core.session()).tabs.into_iter().find(|t| t.kind == TabState::WEB).map(|t| t.target)
    };
    let expected = Some(format!("{BOOK} The book, page 12"));
    h.settle("it is kept", |_| kept(&core) == expected);

    let mut h = open_on(core, None);
    let ws = h.ws.clone();
    h.settle("the text", |cx| ws.read(cx).tabs.iter().any(|t| matches!(t.screen, Screen::Web { .. })));
    let titles: Vec<_> = h.cx.update(|cx| ws.read(cx).tabs.iter().map(|t| t.title.to_string()).collect());
    assert!(titles.iter().any(|t| t == "The book, page 12"), "{titles:?}");
}

#[test]
fn a_damaged_session_opens_no_page() {
    let h = open(Screen::Welcome);
    let tab = |target: &str| TabState { kind: TabState::WEB.into(), target: target.into(), ..TabState::default() };
    let tabs = ["", "file:///C:/secret.txt x", "http://example.org/ x", "javascript:alert(1)", "https://example.org/a"];
    let tabs = tabs.map(tab).to_vec();
    futures_block(h.core.save_session(SessionState { tabs, ..SessionState::default() }));
    let mut h = open_on(h.core.clone(), None);
    let ws = h.ws.clone();
    h.settle("the page", |cx| ws.read(cx).tabs.iter().any(|t| matches!(t.screen, Screen::Web { .. })));
    let titles: Vec<_> = h.cx.update(|cx| ws.read(cx).tabs.iter().map(|t| t.title.to_string()).collect());
    assert_eq!(titles, ["Web page"]);
}

#[test]
fn offline_mode_asks_before_a_page_is_reached() {
    let (mut h, _, _) = lesson();
    futures_block(h.core.update_settings(SettingsEdit::set("/network/offline", true.into())));
    h.settle("the setting", |cx| cb_ui_screens::online::is_offline(cx));
    press_named(&mut h, "Done");
    press_named(&mut h, "Read with notes");
    notes(&mut h);
    let ws = h.ws.clone();
    h.settle("the page says it", |cx| {
        let page = ws.read(cx).tabs.iter().find_map(|t| t.view.view.clone().downcast::<WebScreen>().ok());
        page.is_some_and(|p| p.read(cx).is_waiting_for_leave())
    });
    press_named(&mut h, "Open it anyway");
    let page = tab::<WebScreen>(&mut h).expect("the text");
    h.settle("it opens", |cx| !page.read(cx).is_waiting_for_leave());
}

/// Where only one page has room, the video is in front and the notes are a tab behind it.
#[test]
fn in_a_narrow_window_the_notes_wait_behind_the_video() {
    let (mut h, _, _) = lesson();
    h.cx.simulate_window_resize(h.any(), size(px(900.), px(900.)));
    h.render();
    press_named(&mut h, "Watch with notes");
    let sheet = notes(&mut h);
    let ws = h.ws.clone();
    let front = h.cx.update(|cx| {
        let ws = ws.read(cx);
        ws.active.is_some_and(|ix| ws.tabs[ix].screen.is_video())
    });
    assert!(front, "the video is in front");
    assert!(text_of(&mut h, &sheet).contains("## Where they act"));
}
