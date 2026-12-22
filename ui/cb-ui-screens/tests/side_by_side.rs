//! Two real pages side by side (docs/design/side-by-side.md), with a simulated mouse and keys: writing on one side, and
//! reading, talking or choosing notes on the other.
//!
//! What is open is written as in `Waiting*|Reading the Meno'`: the tabs of the left side, those of the right, the page
//! in use with a star, the one in front on the other side with an apostrophe.

mod common;

use std::time::Duration;

use cb_types::{CourseId, DocId, EntryKind, EntryQuery, LessonRef, SaveReason, SettingsEdit, TurnRole, TurnStatus};
use cb_ui_kit::Screen;
use cb_ui_kit::workspace::DropTarget;
use cb_ui_screens::essay::Pane;
use cb_ui_screens::lessons::{BookPage, Page};
use cb_ui_screens::{BookScreen, DialogueScreen, EssayScreen, HistoryScreen, LessonsScreen, SettingsScreen};
use common::*;
use gpui_kit::base::TextSelection;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AppContext as _, Bounds, ElementId, Entity, EntityId, Focusable as _, Modifiers, MouseButton, Pixels, Point,
    SharedString, VisualTestContext, point, px, size,
};

/// Lessons of two chapters.
const FILE: &str = "---\ncommon-lessons: 1\nid: meno\nwork: Meno\nauthor: Plato\nyear: c. 380 BC\n---\n\
    # Reading the Meno\n\nAbout virtue, and about seeking.\n\n\
    ## What is virtue? {#virtue}\n\n\
    ### Idea: One thing in many {#one}\nText: Socrates asks for the one thing in all the virtues.\n\
    Question: Must there be one?\nA good answer covers:\n- that a swarm is no answer\n\n\
    ## The paradox {#paradox}\n\n\
    ### Idea: How can one seek? {#seek}\nText: One seeks neither what one knows nor what one does not know.\n\
    Question: Where does it go wrong?\n";

const WAITS: &str = "One waits for something.\n";

/// An empty window, like the one of the app.
fn window() -> H {
    let mut script = cb_api::fake::sample_script();
    script.latency = Duration::ZERO;
    script.library.clear();
    let mut h = open_as_the_app(cb_api::fake::start(script), Some(Screen::Welcome));
    h.press("ctrl-w");
    h
}

fn show(h: &mut H, screen: Screen) {
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| ws.open(screen, window, cx));
    h.render();
}

/// An essay called `title` in a tab of its own.
fn essay(h: &mut H, title: &str, text: &str) -> (Entity<EssayScreen>, DocId) {
    let doc = futures_block(h.core.new_doc(None, title.into())).meta.id;
    futures_block(h.core.save_doc(doc, text.into(), SaveReason::Autosave));
    show(h, Screen::Essay { doc: Some(doc) });
    let essay = h.active::<EssayScreen>();
    h.settle("the essay", |cx| !essay.read(cx).editor.read(cx).save_markdown().trim().is_empty());
    (essay, doc)
}

/// The first chapter of the lessons in a tab of its own.
fn lessons(h: &mut H) -> (Entity<LessonsScreen>, Entity<BookPage>, CourseId) {
    let id = futures_block(h.core.add_lessons(FILE.into(), None));
    futures_block(h.core.leave_off(LessonRef { course: id, chapter: "virtue".into(), idea: None }));
    show(h, Screen::Lessons { id: Some(id) });
    let screen = h.active::<LessonsScreen>();
    let book = h.cx.update(|cx| screen.read(cx).book().expect("one book").clone());
    h.settle("the lessons", |cx| book.read(cx).page.is_some());
    (screen, book, id)
}

/// The notes, and the first of that kind open.
fn notes(h: &mut H, kind: EntryKind) -> Entity<BookScreen> {
    show(h, Screen::Book);
    let book = h.active::<BookScreen>();
    h.settle("notes", |cx| book.read(cx).entries.iter().any(|e| e.kind == kind));
    let id = h.cx.update(|cx| book.read(cx).entries.iter().find(|e| e.kind == kind).unwrap().id);
    h.with(&book, |b, _, cx| b.select(id, cx));
    h.settle("the note", |cx| book.read(cx).detail.as_ref().is_some_and(|d| d.summary.id == id));
    book
}

fn text_of(h: &mut H, essay: &Entity<EssayScreen>) -> String {
    h.cx.update(|cx| essay.read(cx).editor.read(cx).save_markdown())
}

fn bounds(h: &mut H, selector: &str) -> Bounds<Pixels> {
    let selector: &'static str = Box::leak(selector.to_owned().into_boxed_str());
    let found = VisualTestContext::from_window(h.any(), &h.cx).debug_bounds(selector);
    found.unwrap_or_else(|| panic!("{selector} is not there"))
}

/// The middle of a control.
fn control(h: &mut H, id: impl Into<ElementId>) -> Point<Pixels> {
    let (any, id) = (h.any(), id.into());
    h.cx.update_window(any, |_, window, _| window.find(id).bounds().center()).unwrap()
}

fn press_on(h: &mut H, at: Point<Pixels>) {
    click(h, at.x.into(), at.y.into());
}

/// The middle of the tab of a page.
fn tab(h: &mut H, page: EntityId) -> Point<Pixels> {
    let ws = h.ws.clone();
    let ix = h.cx.update(|cx| ws.read(cx).tabs.iter().position(|t| t.id() == page)).expect("it is open");
    bounds(h, &format!("tab-{ix}")).center()
}

/// Takes hold of what is at `from` and brings it to `to`, without letting go.
fn carry(h: &mut H, from: Point<Pixels>, to: Point<Pixels>) {
    let any = h.any();
    VisualTestContext::from_window(any, &h.cx).simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    for step in 1..=4 {
        let part = step as f32 / 4.;
        let at = point(from.x + (to.x - from.x) * part, from.y + (to.y - from.y) * part);
        VisualTestContext::from_window(any, &h.cx).simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
        h.render();
    }
}

fn drag(h: &mut H, from: Point<Pixels>, to: Point<Pixels>) {
    carry(h, from, to);
    VisualTestContext::from_window(h.any(), &h.cx).simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    h.render();
    h.render();
}

/// Drags the tab of a page to the right half of the window, or to the left.
fn put(h: &mut H, page: EntityId, right: bool) {
    let from = tab(h, page);
    drag(h, from, point(px(if right { 1250. } else { 400. }), px(500.)));
}

fn sides(h: &mut H) -> String {
    let ws = h.ws.clone();
    h.cx.update(|cx| {
        let ws = ws.read(cx);
        let of = |right: bool| {
            let tabs = ws.tabs.iter().enumerate().filter(|(_, t)| t.right == right).map(|(ix, t)| {
                let is_beside = ws.beside == Some(t.id());
                let mark = if ws.active == Some(ix) { "*" } else if is_beside { "'" } else { "" };
                format!("{}{mark}", t.title)
            });
            tabs.collect::<Vec<_>>().join(" ")
        };
        format!("{}|{}", of(false), of(true))
    })
}

/// Types in the moment after a click, before anything was drawn again.
fn click_and_type(h: &mut H, at: Point<Pixels>, text: &str) {
    let any = h.any();
    VisualTestContext::from_window(any, &h.cx).simulate_click(at, Modifiers::none());
    h.cx.update_window(any, |_, window, cx| window.input(text, cx)).unwrap();
    h.render();
}

/// The end of the first line of the essay on the left, which has no title, and its beginning.
fn first_line(h: &mut H) -> (Point<Pixels>, Point<Pixels>) {
    let page = bounds(h, "left-page");
    // The header, the formats and the margin over the text.
    let line = page.top() + px(44. + 42. + 40. + 46.);
    (point(page.right() - px(60.), line), point(page.left() + px(50.), line))
}

#[test]
fn an_essay_is_written_beside_the_lesson_it_is_about() {
    let mut h = window();
    let (one, doc) = essay(&mut h, "Waiting", WAITS);
    let (screen, lesson, _) = lessons(&mut h);
    assert_eq!(sides(&mut h), "Waiting Reading the Meno*|");

    let from = tab(&mut h, screen.entity_id());
    carry(&mut h, from, point(px(1250.), px(500.)));
    let ws = h.ws.clone();
    assert_eq!(h.cx.update(|cx| ws.read(cx).drop_target()), Some(DropTarget::Page { right: true }));
    let half = bounds(&mut h, "drop-tint");
    VisualTestContext::from_window(h.any(), &h.cx).simulate_mouse_up(
        point(px(1250.), px(500.)),
        MouseButton::Left,
        Modifiers::none(),
    );
    h.render();
    h.render();
    assert_eq!(sides(&mut h), "Waiting'|Reading the Meno*");
    let (left, right) = (bounds(&mut h, "left-page"), bounds(&mut h, "right-page"));
    assert!((left.size.width - right.size.width).abs() < px(1.), "{left:?} {right:?}");
    assert!((half.left() - right.left()).abs() < px(8.), "it is where the tint was: {half:?} {right:?}");

    // The first click puts the caret where it is, and what is typed at once goes there.
    let (end, beginning) = first_line(&mut h);
    click_and_type(&mut h, end, " And then");
    assert_eq!(sides(&mut h), "Waiting*|Reading the Meno'");
    assert_eq!(text_of(&mut h, &one), "One waits for something. And then\n");
    // Nothing of it is in the file yet. Reading on loses nothing, and the next words do not go there.
    click_and_type(&mut h, right.center(), "xyz");
    assert_eq!(sides(&mut h), "Waiting'|Reading the Meno*");
    h.press("pagedown");
    h.press("alt-down");
    h.cx.update(|cx| assert_eq!(lesson.read(cx).page, Some(Page::Chapter("paradox".into()))));
    h.settle("saved", |cx| one.read(cx).is_saved());
    let path = path_of(&mut h, doc);
    wait_on_disk(&mut h, &path, "One waits for something. And then");

    click_and_type(&mut h, beginning, "Here ");
    assert_eq!(text_of(&mut h, &one), "Here One waits for something. And then\n");
    h.press("ctrl-z");
    assert_eq!(text_of(&mut h, &one), "One waits for something. And then\n", "its history came along");
}

#[test]
fn a_button_of_the_other_page_works_at_the_first_click() {
    let mut h = window();
    let (one, _) = essay(&mut h, "Waiting", WAITS);
    let book = notes(&mut h, EntryKind::Quote);
    put(&mut h, book.entity_id(), true);
    assert_eq!(sides(&mut h), "Waiting'|Common Book*");
    let (end, _) = first_line(&mut h);
    press_on(&mut h, end);
    assert_eq!(sides(&mut h), "Waiting*|Common Book'");

    let insert = control(&mut h, "insert-in-essay");
    press_on(&mut h, insert);
    h.settle("the note", |cx| one.read(cx).editor.read(cx).save_markdown().contains("> "));
    assert_eq!(sides(&mut h), "Waiting'|Common Book*");
    // The button itself does not take the keyboard. It must not be left in the essay.
    let before = text_of(&mut h, &one);
    type_text(&mut h, "zz");
    assert_eq!(text_of(&mut h, &one), before);

    // And back, with a button of the essay: the text has the keyboard.
    let end = bounds(&mut h, "left-page").bottom() - px(30.);
    let empty = point(bounds(&mut h, "left-page").center().x, end);
    press_on(&mut h, empty);
    press_on(&mut h, insert);
    let bold = control(&mut h, "tb-bold");
    press_on(&mut h, bold);
    assert_eq!(sides(&mut h), "Waiting*|Common Book'");
    type_text(&mut h, "Loud");
    assert!(text_of(&mut h, &one).contains("**Loud**"), "{}", text_of(&mut h, &one));
}

#[test]
fn a_reply_comes_in_on_the_other_side_while_one_writes() {
    let mut h = window();
    let (one, doc) = essay(&mut h, "Waiting", WAITS);
    show(&mut h, Screen::Dialogue { id: None });
    let talk = h.active::<DialogueScreen>();
    put(&mut h, talk.entity_id(), true);
    type_text(&mut h, "Is waiting a way of doing something?");
    h.press("ctrl-enter");
    let writing = |cx: &mut gpui_kit::App| {
        let view = talk.read(cx).view.as_ref()?;
        let turn = view.turns.last().filter(|t| t.status == TurnStatus::Streaming && !t.content.is_empty())?;
        Some(turn.id)
    };
    h.settle("it is being written", |cx| writing(cx).is_some());
    let turn = h.cx.update(|cx| writing(cx).unwrap());
    // It takes so long that one would be told, if one did not see it.
    let long = |h: &mut H| h.cx.executor().advance_clock(Duration::from_secs(25));
    long(&mut h);

    let (end, _) = first_line(&mut h);
    click_and_type(&mut h, end, " And");
    for word in [" then", " it", " comes."] {
        type_text(&mut h, word);
    }
    h.settle("the reply is over", |cx| !talk.read(cx).is_busy());
    type_text(&mut h, " Or not.");
    assert_eq!(text_of(&mut h, &one), "One waits for something. And then it comes. Or not.\n");
    let ws = h.ws.clone();
    h.cx.update(|cx| {
        assert!(ws.read(cx).told().is_none(), "it was seen: {:?}", ws.read(cx).told());
        let turns = &talk.read(cx).view.as_ref().unwrap().turns;
        let last = turns.iter().rfind(|t| t.status != TurnStatus::Superseded).unwrap();
        assert_eq!((last.role, last.status), (TurnRole::Assistant, TurnStatus::Complete));
        let shown = talk.read(cx).transcript.bounds();
        let at = talk.read(cx).transcript.bounds_for_item(1).expect("the reply is drawn");
        assert!(at.top() < shown.bottom() && shown.left() > px(800.), "{at:?} in {shown:?}");
    });
    h.settle("saved", |cx| one.read(cx).is_saved());
    let path = path_of(&mut h, doc);
    wait_on_disk(&mut h, &path, "it comes. Or not.");

    // Behind another tab nobody sees the next one.
    let composer = h.cx.update(|cx| talk.read(cx).composer_focus(cx));
    h.press("f6");
    assert!(h.with(&ws, |_, window, _| composer.is_focused(window)));
    type_text(&mut h, "And hoping?");
    h.press("ctrl-enter");
    h.settle("it is being written", |cx| writing(cx).is_some_and(|next| next != turn));
    lessons(&mut h);
    long(&mut h);
    h.settle("one is told", |cx| ws.read(cx).told().is_some());
}

/// Dragging over words selects them on either side, and Ctrl+C copies those, wherever the keyboard was before.
#[test]
fn words_are_copied_from_the_lesson_into_the_essay() {
    let mut h = window();
    let (one, _) = essay(&mut h, "Waiting", WAITS);
    let (screen, ..) = lessons(&mut h);
    put(&mut h, screen.entity_id(), true);
    let (end, _) = first_line(&mut h);
    press_on(&mut h, end);
    assert_eq!(sides(&mut h), "Waiting*|Reading the Meno'");
    let page = bounds(&mut h, "right-page");
    // From over the name of the chapter to below its first question.
    let (from, to) = (point(px(34.), px(90.)), point(page.size.width - px(40.), px(420.)));
    drag(&mut h, page.origin + from, page.origin + to);
    assert_eq!(sides(&mut h), "Waiting'|Reading the Meno*");
    h.press("ctrl-c");
    let copied = h.cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default();
    let idea = ["One thing in many", "Socrates asks for the one thing in all the virtues.", "Must there be one?"];
    assert!(copied.contains(&idea.join("\n\n")), "{copied:?}");
    press_on(&mut h, end);
    type_text(&mut h, " ");
    h.press("ctrl-v");
    assert!(text_of(&mut h, &one).contains("Must there be one?"), "{}", text_of(&mut h, &one));
}

/// What was said is selected from one message over the reply to the next, and every sign of it is what was written.
#[test]
fn words_are_selected_over_several_messages() {
    const SAID: &str = "1. A *thing*, or_not_one?\n\n   # 2 < 3 & 4 > 3; $5 and $6\n- www.example.org, a@b.org: `x` \\ [y](z)\n---";
    let mut h = window();
    show(&mut h, Screen::Dialogue { id: None });
    let talk = h.active::<DialogueScreen>();
    let turns = |cx: &gpui_kit::App| talk.read(cx).view.as_ref().map_or(0, |v| v.turns.len());
    for (said, after) in [(SAID, 2), ("And a hole?", 4)] {
        h.cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(said.into()));
        h.press("ctrl-v");
        h.press("ctrl-enter");
        h.settle("a reply", |cx| !talk.read(cx).is_busy() && turns(cx) == after);
    }
    let (contents, first, last) = h.cx.update(|cx| {
        let talk = talk.read(cx);
        let contents: Vec<_> = talk.view.as_ref().unwrap().turns.iter().map(|t| t.content.trim().to_owned()).collect();
        let at = |ix| talk.transcript.bounds_for_item(ix).expect("it is drawn");
        (contents, at(0), at(2))
    });
    // From the last letter of the one to above the first of the other.
    drag(&mut h, last.bottom_right() - point(px(15.), px(20.)), first.origin + point(px(1.), px(1.)));
    let any = h.any();
    let words = h.cx.update_window(any, |_, window, cx| TextSelection::selected_text(window, cx)).unwrap();
    assert_eq!(contents[0], SAID);
    let words = words.replace('\u{a0}', " ");
    let words = words.trim();
    assert!(words.starts_with(SAID) && words.ends_with("And a hole?"), "{words:?}");
    assert!(words.len() > SAID.len() + contents[1].len() / 2, "the reply is missing: {words:?}");
}

#[test]
fn words_are_selected_in_one_page_only() {
    let mut h = window();
    essay(&mut h, "Waiting", WAITS);
    let (screen, ..) = lessons(&mut h);
    put(&mut h, screen.entity_id(), true);
    let selected = |h: &mut H| {
        let any = h.any();
        h.cx.update_window(any, |_, window, cx| TextSelection::selected_text(window, cx).to_string()).unwrap()
    };
    let (left, right) = (bounds(&mut h, "left-page"), bounds(&mut h, "right-page"));
    // On the name of its idea.
    let in_lesson = right.origin + point(px(200.), px(200.));
    // Out of the text, and out of the empty place under it.
    for from in [first_line(&mut h).1, point(left.center().x, left.bottom() - px(40.))] {
        drag(&mut h, from, in_lesson);
        assert_eq!((selected(&mut h), sides(&mut h)), (String::new(), "Waiting*|Reading the Meno'".into()));
    }

    show(&mut h, Screen::Dialogue { id: None });
    let talk = h.active::<DialogueScreen>();
    type_text(&mut h, "Is waiting a way of doing something?");
    h.press("ctrl-enter");
    let turns = |cx: &gpui_kit::App| talk.read(cx).view.as_ref().map_or(0, |v| v.turns.len());
    h.settle("a reply", |cx| !talk.read(cx).is_busy() && turns(cx) > 1);
    let (said, reply) = h.cx.update(|cx| {
        let talk = talk.read(cx);
        let said: String = talk.view.as_ref().unwrap().turns.iter().map(|t| t.content.clone() + "\n").collect();
        (said, talk.transcript.bounds_for_item(1).expect("the reply is drawn"))
    });
    let in_reply = reply.origin + point(px(120.), px(30.));
    for (from, to, other) in [(in_lesson, in_reply, said.as_str()), (in_reply, in_lesson, FILE)] {
        drag(&mut h, from, to);
        let words = selected(&mut h);
        assert!(!words.trim().is_empty());
        let strange = words.lines().map(str::trim).find(|line| line.len() > 3 && other.contains(line));
        assert_eq!(strange, None, "in {words:?}");
    }
}

#[test]
fn an_essay_begun_from_a_lesson_opens_beside_it() {
    let mut h = window();
    let (one, _) = essay(&mut h, "Waiting", WAITS);
    let (screen, ..) = lessons(&mut h);
    put(&mut h, screen.entity_id(), true);
    let begin = control(&mut h, ("lesson-essay", 0_usize));
    press_on(&mut h, begin);
    let ws = h.ws.clone();
    h.settle("the essay", |cx| ws.read(cx).tabs.len() == 3);
    h.settle("its name", |cx| !ws.read(cx).tabs.iter().any(|t| t.title == "Untitled"));
    assert_eq!(sides(&mut h), "Waiting Must there be one?*|Reading the Meno'");
    type_text(&mut h, "There may be.");
    let new = h.active::<EssayScreen>();
    assert!(text_of(&mut h, &new).contains("There may be."));
    assert_eq!(text_of(&mut h, &one), WAITS);
}

/// Two essays side by side, with the same part of the side panel open in both.
fn two_essays(h: &mut H, texts: [&str; 2], pane: Pane) -> [Entity<EssayScreen>; 2] {
    let (one, _) = essay(h, "On time", texts[0]);
    let (two, _) = essay(h, "On space", texts[1]);
    put(h, two.entity_id(), true);
    assert_eq!(sides(h), "On time'|On space*");
    for essay in [&one, &two] {
        h.with(essay, |e, _, cx| e.set_pane(pane, cx));
    }
    h.render();
    h.render();
    [one, two]
}

/// Which paragraphs of an essay are dimmed, as it was drawn last.
fn dimmed(h: &mut H, essay: &Entity<EssayScreen>) -> Vec<bool> {
    h.cx.update(|cx| {
        let shared = essay.read(cx).editor.read(cx).shared.clone();
        let drawn = shared.borrow();
        drawn.visible.iter().map(|p| p.layout.dimmed).collect()
    })
}

/// "Dim other paragraphs" is about the essay that is being written. One that is read beside it is all there.
#[test]
fn an_essay_beside_the_one_being_written_is_not_dimmed() {
    const TEXT: &str = "First.\n\nSecond.\n\nThird.\n";
    let mut h = window();
    futures_block(h.core.update_settings(SettingsEdit::set("/editor/dim_other_paragraphs", true.into())));
    let (old, _) = essay(&mut h, "Old", TEXT);
    h.settle("the setting", |cx| old.read(cx).editor.read(cx).dim_inactive);
    assert_eq!(dimmed(&mut h, &old), [false, true, true]);

    let (new, _) = essay(&mut h, "New", TEXT);
    put(&mut h, new.entity_id(), true);
    assert_eq!(sides(&mut h), "Old'|New*");
    assert_eq!(dimmed(&mut h, &old), [false; 3], "it is read");
    assert_eq!(dimmed(&mut h, &new), [false, true, true], "it is written");
    h.press("f6");
    assert_eq!(sides(&mut h), "Old*|New'");
    assert_eq!(dimmed(&mut h, &old), [false, true, true]);
    assert_eq!(dimmed(&mut h, &new), [false; 3]);

    // Beside anything else it stays as it is: it would light up and go dim again with every click there and back.
    lessons(&mut h);
    assert_eq!(sides(&mut h), "Old Reading the Meno*|New'");
    assert_eq!(dimmed(&mut h, &new), [false, true, true]);
}

/// Every essay numbers its headings from one, so a heading of the other one could be taken for one of its own.
#[test]
fn a_section_is_not_moved_by_a_heading_of_the_other_essay() {
    let mut h = window();
    let texts = [
        "# On time\n\nNow.\n\n## Before\n\nFirst.\n\n## After\n\nSecond.\n",
        "# On space\n\nHere.\n\n## Near\n\nFirst.\n\n## Far\n\nSecond.\n",
    ];
    let [one, two] = two_essays(&mut h, texts, Pane::Outline);
    // The row of a heading, `part` of its height below its top.
    let pages = [bounds(&mut h, "left-page"), bounds(&mut h, "right-page")];
    let row = |page: usize, ix: usize, part: f32| {
        point(pages[page].right() - px(160.), pages[page].top() + px(145. + 28. * (ix as f32 + part)))
    };
    drag(&mut h, row(0, 2, 0.5), row(1, 1, 0.2));
    assert_eq!([text_of(&mut h, &one), text_of(&mut h, &two)], texts);
    drag(&mut h, row(1, 2, 0.5), row(1, 1, 0.2));
    assert_eq!(text_of(&mut h, &one), texts[0]);
    assert_eq!(text_of(&mut h, &two), "# On space\n\nHere.\n\n## Far\n\nSecond.\n\n## Near\n\nFirst.\n");
}

#[test]
fn notes_set_aside_are_put_in_order_in_their_own_essay() {
    let mut h = window();
    let two = two_essays(&mut h, [WAITS, WAITS], Pane::Related);
    let notes = futures_block(h.core.query_entries(EntryQuery { limit: 2, ..EntryQuery::default() })).items;
    let ids = [notes[0].id, notes[1].id];
    for essay in &two {
        h.with(essay, |e, window, cx| e.set_aside(ids.to_vec(), window, cx));
    }
    let order = |cx: &gpui_kit::App, essay: &Entity<EssayScreen>| -> Vec<_> {
        essay.read(cx).aside().read(cx).notes.iter().map(|n| n.entry.id).collect()
    };
    h.settle("the notes", |cx| two.iter().all(|essay| order(cx, essay) == ids));
    h.render();
    // Left of the button in the row, in each essay.
    let any = h.any();
    let [first, second] = ids.map(|id| {
        let id = ElementId::from(SharedString::from(format!("aside-insert-{id}")));
        let found = h.cx.update_window(any, |_, window, _| window.find_all(id)).unwrap();
        assert_eq!(found.len(), 2, "one in each essay");
        [0, 1].map(|page: usize| point(found[page].bounds().left() - px(60.), found[page].bounds().center().y))
    });
    drag(&mut h, first[0], second[1]);
    h.cx.update(|cx| assert!(two.iter().all(|essay| order(cx, essay) == ids)));
    drag(&mut h, first[0], second[0]);
    h.cx.update(|cx| {
        assert_eq!(order(cx, &two[0]), [ids[1], ids[0]]);
        assert_eq!(order(cx, &two[1]), ids);
    });
}

#[test]
fn a_note_goes_into_the_essay_in_sight() {
    let mut h = window();
    let (one, _) = essay(&mut h, "One", "First.\n");
    let (two, _) = essay(&mut h, "Two", "Second.\n");
    let book = notes(&mut h, EntryKind::Quote);
    put(&mut h, book.entity_id(), true);
    put(&mut h, two.entity_id(), true);
    assert_eq!(sides(&mut h), "One'|Common Book Two*");
    // The second was used last, but goes behind the notes.
    let at = tab(&mut h, book.entity_id());
    press_on(&mut h, at);
    assert_eq!(sides(&mut h), "One'|Common Book* Two");
    let insert = control(&mut h, "insert-in-essay");
    press_on(&mut h, insert);
    h.settle("in the first", |cx| one.read(cx).editor.read(cx).save_markdown().contains("> "));
    assert_eq!(text_of(&mut h, &two), "Second.\n");

    // With no essay in sight it is the one used last.
    show(&mut h, Screen::Settings);
    let settings = h.active::<SettingsScreen>();
    put(&mut h, settings.entity_id(), false);
    let at = tab(&mut h, book.entity_id());
    press_on(&mut h, at);
    assert_eq!(sides(&mut h), "One Settings'|Common Book* Two");
    let (first, count) = (text_of(&mut h, &one), |text: &str| text.matches("> ").count());
    let insert = control(&mut h, "insert-in-essay");
    press_on(&mut h, insert);
    h.settle("once more", |cx| count(&one.read(cx).editor.read(cx).save_markdown()) > count(&first));
    assert_eq!(text_of(&mut h, &two), "Second.\n");
}

#[test]
fn a_version_comes_back_beside_its_history() {
    let mut h = window();
    let (one, doc) = essay(&mut h, "Waiting", WAITS);
    show(&mut h, Screen::History { doc, title: "Waiting".into() });
    let history = h.active::<HistoryScreen>();
    put(&mut h, history.entity_id(), true);
    assert_eq!(sides(&mut h), "Waiting'|History: Waiting*");

    // What is saved beside it is there at once.
    let (end, _) = first_line(&mut h);
    click_and_type(&mut h, end, " Or nothing.");
    h.press("ctrl-s");
    h.settle("two versions", |cx| history.read(cx).snapshots.len() == 2);
    let first = h.cx.update(|cx| history.read(cx).snapshots.last().unwrap().id);
    h.with(&history, |s, window, cx| s.select(first, window, cx));
    h.settle("the first version", |cx| history.read(cx).shown.as_ref().is_some_and(|s| s.0 == first));
    let restore = control(&mut h, "restore");
    press_on(&mut h, restore);
    h.settle("it is back", |cx| one.read(cx).editor.read(cx).save_markdown() == WAITS);
    assert_eq!(sides(&mut h), "Waiting*|History: Waiting'");
    type_text(&mut h, " Or someone.");
    assert_eq!(text_of(&mut h, &one), "One waits for something. Or someone.\n", "the keyboard is in the essay");
    h.press("ctrl-s");
    h.settle("the list goes on", |cx| history.read(cx).snapshots.len() > 2);
}

#[test]
fn what_is_deleted_leaves_its_side_and_comes_back() {
    let mut h = window();
    let (_, waiting) = essay(&mut h, "Waiting", WAITS);
    let (screen, ..) = lessons(&mut h);
    put(&mut h, screen.entity_id(), true);
    let ws = h.ws.clone();
    h.settle("it is listed", |cx| ws.read(cx).essays.iter().any(|e| e.id == waiting));

    let row = bounds(&mut h, "essay-0").center();
    VisualTestContext::from_window(h.any(), &h.cx).simulate_mouse_down(row, MouseButton::Right, Modifiers::none());
    h.render();
    h.render();
    // Open beside, Rename, Move to…, Delete.
    for _ in 0..4 {
        h.press("down");
    }
    h.press("enter");
    h.settle("it is gone", |cx| ws.read(cx).tabs.len() == 1);
    assert_eq!(sides(&mut h), "Reading the Meno*|");
    let page = bounds(&mut h, "only-page");
    assert!(page.size.width > px(1100.), "{page:?}");
    h.press("pagedown");

    h.with(&ws, |ws, window, cx| ws.undo_delete(window, cx));
    h.settle("it is back", |cx| ws.read(cx).tabs.len() == 2);
    assert_eq!(sides(&mut h), "Reading the Meno Waiting*|");
    let back = h.active::<EssayScreen>();
    h.settle("with its text", |cx| back.read(cx).editor.read(cx).save_markdown() == WAITS);
}

#[test]
fn the_next_start_has_both_sides() {
    let mut h = window();
    let long = (1..80).map(|n| format!("Paragraph {n} of a long essay.")).collect::<Vec<_>>().join("\n\n");
    let (one, doc) = essay(&mut h, "Waiting", &long);
    essay(&mut h, "Hoping", "One hopes for something.\n");
    show(&mut h, Screen::Book);
    let (screen, lesson, course) = lessons(&mut h);
    let ws = h.ws.clone();
    let book = h.cx.update(|cx| ws.read(cx).tabs.iter().find(|t| t.screen == Screen::Book).unwrap().id());
    put(&mut h, screen.entity_id(), true);
    put(&mut h, book, true);
    let at = tab(&mut h, one.entity_id());
    press_on(&mut h, at);
    let editor = h.cx.update(|cx| one.read(cx).editor.clone());
    h.with(&editor, |v, window, cx| v.go_to_place(900, 20.5, window, cx));
    // The lesson is in use. It is at its second chapter.
    let at = tab(&mut h, screen.entity_id());
    press_on(&mut h, at);
    h.press("alt-down");
    h.cx.update(|cx| assert_eq!(lesson.read(cx).page, Some(Page::Chapter("paradox".into()))));
    let divider = bounds(&mut h, "divider").center();
    drag(&mut h, divider, point(divider.x - px(150.), divider.y));
    let was = "Waiting' Hoping|Reading the Meno* Common Book";
    assert_eq!(sides(&mut h), was);
    let (left, place) = (bounds(&mut h, "left-page"), h.cx.update(|cx| editor.read(cx).place()));
    assert!(left.size.width < px(460.), "{left:?}");
    let core = h.core.clone();
    h.settle("remembered", |_| {
        let kept = futures_block(core.session());
        kept.tabs.len() == 4 && kept.active == 2 && kept.beside == Some(0) && kept.left_share < 0.4
    });

    let mut again = open_as_the_app(h.core.clone(), None);
    let ws = again.ws.clone();
    again.settle("the tabs", |cx| ws.read(cx).tabs.len() == 4);
    let front = |h: &mut H, right: bool| {
        h.cx.update(|cx| {
            let ws = ws.read(cx);
            let tab = ws.tabs.iter().find(|t| t.right == right && ws.in_sight(t.id()));
            tab.expect("a page in sight").view.view.clone()
        })
    };
    let one = front(&mut again, false).downcast::<EssayScreen>().ok().expect("the essay");
    let screen = front(&mut again, true).downcast::<LessonsScreen>().ok().expect("the lessons");
    let lesson = again.cx.update(|cx| screen.read(cx).book().unwrap().clone());
    again.settle("both are read", |cx| one.read(cx).doc.is_some() && lesson.read(cx).page.is_some());
    again.settle("the names", |cx| !ws.read(cx).tabs.iter().any(|t| t.title == "Lessons" || t.title == "Untitled"));
    assert_eq!(sides(&mut again), was);
    assert_eq!(bounds(&mut again, "left-page"), left);
    again.cx.update(|cx| {
        assert_eq!(ws.read(cx).active_screen(), Some(&Screen::Lessons { id: Some(course) }));
        assert_eq!(one.read(cx).doc.as_ref().unwrap().id, doc);
        assert_eq!(lesson.read(cx).page, Some(Page::Chapter("paradox".into())));
        let now = one.read(cx).editor.read(cx).place();
        assert!(now.0 == place.0 && (now.1 - place.1).abs() < 0.5, "{now:?} was {place:?}");
    });
    // The keyboard is in the lesson, and one key away from the essay.
    h.render();
    type_text(&mut again, "x");
    assert!(!text_of(&mut again, &one).contains('x'));
    again.press("f6");
    type_text(&mut again, "x");
    assert!(text_of(&mut again, &one).contains('x'));
}

#[test]
fn focus_mode_shows_the_essay_alone_and_then_both() {
    let mut h = window();
    let (one, _) = essay(&mut h, "Waiting", WAITS);
    show(&mut h, Screen::Dialogue { id: None });
    let talk = h.active::<DialogueScreen>();
    put(&mut h, talk.entity_id(), true);
    type_text(&mut h, "Is waiting");
    let (end, _) = first_line(&mut h);
    click_and_type(&mut h, end, " Now");
    let left = bounds(&mut h, "left-page");
    assert_eq!(sides(&mut h), "Waiting*|Dialogue'");

    h.press("f11");
    type_text(&mut h, " and then");
    let ws = h.ws.clone();
    let width = |h: &mut H| {
        let (ws, one) = (ws.clone(), one.entity_id());
        h.with(&ws, move |ws, window, _| ws.page_width(one, window))
    };
    assert_eq!(width(&mut h), 1440.);
    let names = control_names(&mut h);
    assert!(!names.iter().any(|n| n.starts_with("Tabs on the") || n == "Send"), "{names:?}");
    h.press("escape");
    assert_eq!(sides(&mut h), "Waiting*|Dialogue'");
    assert_eq!(bounds(&mut h, "left-page"), left);
    type_text(&mut h, ".");
    assert_eq!(text_of(&mut h, &one), "One waits for something. Now and then.\n");
    assert_eq!(h.cx.update(|cx| talk.read(cx).composer.read(cx).value().to_string()), "Is waiting");

    // The dialogue alone, and back.
    h.press("f6");
    h.press("f11");
    type_text(&mut h, " doing");
    h.press("f11");
    assert_eq!(h.cx.update(|cx| talk.read(cx).composer.read(cx).value().to_string()), "Is waiting doing");
    assert_eq!(sides(&mut h), "Waiting'|Dialogue*");
}

/// Settings and the like have no place for the keyboard of their own.
#[test]
fn every_page_can_be_reached_and_left_with_the_keyboard() {
    let mut h = window();
    let (one, _) = essay(&mut h, "Waiting", WAITS);
    show(&mut h, Screen::Settings);
    let settings = h.active::<SettingsScreen>();
    h.settle("the settings", |cx| settings.read(cx).ui.is_some());
    h.press("ctrl-alt-right");
    assert_eq!(sides(&mut h), "Waiting'|Settings*");
    h.press("f6");
    type_text(&mut h, "Now ");
    assert!(text_of(&mut h, &one).contains("Now "));
    h.press("f6");
    let before = text_of(&mut h, &one);
    type_text(&mut h, "no");
    assert_eq!(text_of(&mut h, &one), before);
    // Tab goes on in the page, not from the beginning of the window.
    h.press("tab");
    assert_eq!(sides(&mut h), "Waiting'|Settings*");
    let any = h.any();
    let focused = h.cx.update_window(any, |_, window, cx| window.focused(cx).is_some()).unwrap();
    assert!(focused);
    h.press("f6");
    let text = h.cx.update(|cx| one.read(cx).editor.focus_handle(cx));
    assert!(h.with(&one, |_, window, _| text.is_focused(window)), "{}", sides(&mut h));
    // With one page only, the tabs are in one row again.
    h.press("ctrl-p");
    type_text(&mut h, "Show one page only");
    h.press("enter");
    assert_eq!(sides(&mut h), "Waiting* Settings|");
}

#[test]
fn a_window_without_room_shows_one_page_until_there_is_room() {
    let mut h = window();
    let (one, _) = essay(&mut h, "Waiting", WAITS);
    let (screen, ..) = lessons(&mut h);
    put(&mut h, screen.entity_id(), true);
    let wide = |h: &mut H, width: f32| {
        h.cx.simulate_window_resize(h.any(), size(px(width), px(900.)));
        h.render();
        h.render();
    };
    wide(&mut h, 700.);
    assert!(bounds(&mut h, "only-page").size.width > px(680.));
    let at = tab(&mut h, one.entity_id());
    press_on(&mut h, at);
    type_text(&mut h, "Still ");
    assert_eq!(sides(&mut h), "Waiting*|Reading the Meno'");
    assert!(text_of(&mut h, &one).contains("Still "));
    wide(&mut h, 1440.);
    assert!(bounds(&mut h, "right-page").left() > px(800.));
    assert_eq!(sides(&mut h), "Waiting*|Reading the Meno'");
}
