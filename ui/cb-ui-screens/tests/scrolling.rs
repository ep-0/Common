//! The bar at the edge of what scrolls, and scrolling with the middle button of the mouse, on the pages themselves.

mod common;

use std::time::{Duration, Instant};

use cb_types::SaveReason;
use cb_ui_kit::Screen;
use cb_ui_richtext::RichTextView;
use cb_ui_screens::{BookScreen, DialogueScreen, EssayScreen, LessonsScreen, SettingsScreen};
use common::*;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    App, AppContext as _, Bounds, ElementId, Entity, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point, ScrollDelta, ScrollEvent,
    VisualTestContext, point, px,
};

const MIDDLE: MouseButton = MouseButton::Middle;

fn show(h: &mut H, screen: Screen) {
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| ws.open(screen, window, cx));
    h.render();
}

/// An essay of many pages, at its beginning.
fn long_essay(h: &mut H) -> Entity<RichTextView> {
    let part = |n| format!("## Part {n}\n\n{}\n\n", format!("Waiting has {n} sides to it, and none of them is long. ").repeat(14));
    let doc = futures_block(h.core.new_doc(None, "On waiting".into())).meta.id;
    futures_block(h.core.save_doc(doc, (1..=60).map(part).collect(), SaveReason::Autosave));
    show(h, Screen::Essay { doc: Some(doc) });
    let essay = h.active::<EssayScreen>();
    h.settle("the essay", |cx| essay.read(cx).editor.read(cx).save_markdown().contains("Part 60"));
    h.render();
    h.cx.update(|cx| essay.read(cx).editor.clone())
}

/// How far down the text is, in parts of it that are above the page.
fn down(h: &mut H, text: &Entity<RichTextView>) -> f32 {
    h.cx.update(|cx| text.read(cx).place().1)
}

/// The same in pixels: a heading and a long paragraph are one part each.
fn pixels_down(h: &mut H, text: &Entity<RichTextView>) -> f32 {
    h.cx.update(|cx| {
        let text = text.read(cx);
        let shared = text.shared.borrow();
        let Some(at) = shared.scroll else { return 0. };
        let width = shared.column_width.unwrap();
        let above = text.editor.doc.blocks.iter().take_while(|b| b.id != at.block);
        above.map(|b| f32::from(shared.height(b, width, &text.typography))).sum::<f32>() + f32::from(at.offset)
    })
}

fn page_of(h: &mut H, text: &Entity<RichTextView>) -> Bounds<Pixels> {
    h.cx.update(|cx| text.read(cx).shared.borrow().bounds.unwrap())
}

/// Where the page with the text ends, in the window of the tests: it has a margin of 8 px.
fn edge(h: &mut H) -> Pixels {
    let any = h.any();
    h.cx.update_window(any, |_, window, _| window.viewport_size().width).unwrap() - px(9.)
}

fn down_at(h: &mut H, at: Point<Pixels>, button: MouseButton) {
    let e = MouseDownEvent { button, position: at, click_count: 1, ..Default::default() };
    VisualTestContext::from_window(h.any(), &h.cx).simulate_event(e);
    h.render();
}

fn up_at(h: &mut H, at: Point<Pixels>, button: MouseButton) {
    let e = MouseUpEvent { button, position: at, click_count: 1, ..Default::default() };
    VisualTestContext::from_window(h.any(), &h.cx).simulate_event(e);
    h.render();
}

fn go(h: &mut H, to: Point<Pixels>, held: Option<MouseButton>) {
    VisualTestContext::from_window(h.any(), &h.cx).simulate_mouse_move(to, held, Modifiers::none());
    h.render();
}

/// Lets time pass, with the window being drawn.
/// Returns the seconds that count for moving: a frame may take longer on a busy PC, and one never counts for more than 50 ms.
fn pass(h: &mut H, millis: u64) -> f32 {
    let (mut counted, mut last) = (Duration::ZERO, Instant::now());
    for _ in 0..millis / 10 {
        std::thread::sleep(Duration::from_millis(10));
        let any = h.any();
        h.cx.update_window(any, |_, window, cx| window.simulate_next_frame(cx)).unwrap();
        counted += last.elapsed().min(Duration::from_millis(50));
        last = Instant::now();
        h.render();
    }
    counted.as_secs_f32()
}

fn no_selection(text: &RichTextView) -> bool {
    let s = text.editor.selection();
    s.anchor == s.head
}

fn down_by(y: f32) -> Point<Pixels> {
    point(px(0.), px(y))
}

#[test]
fn the_bar_of_an_essay_goes_to_its_end_and_back() {
    let mut h = open(Screen::Welcome);
    let text = long_essay(&mut h);
    let (page, right) = (page_of(&mut h, &text), edge(&mut h));
    assert_eq!(down(&mut h, &text), 0.);
    // Its thumb is at the top of the page, 40 px above where the text begins to scroll.
    let thumb = point(right - px(5.), page.top() - px(24.));
    down_at(&mut h, thumb, MouseButton::Left);
    let mut last = 0.;
    for part in 1..=20 {
        go(&mut h, point(thumb.x, thumb.y + (page.size.height + px(20.)) * (part as f32 / 20.)), Some(MouseButton::Left));
        pass(&mut h, 20);
        let now = down(&mut h, &text);
        assert!(now > last || part > 18, "it goes on downwards: {last} to {now}");
        last = now;
    }
    up_at(&mut h, point(thumb.x, page.bottom()), MouseButton::Left);
    assert!(last > 115., "of 120 paragraphs: {last}");
    let end = h.cx.update(|cx| {
        let text = text.read(cx);
        let shared = text.shared.borrow();
        let placed = shared.visible.last().unwrap();
        (placed.ix, placed.origin.y + placed.layout.height)
    });
    assert_eq!(end.0, 119);
    assert!((end.1 - page.center().y).abs() < px(2.), "the last line goes up to the middle: {end:?} in {page:?}");

    // A click above the thumb goes there at once.
    down_at(&mut h, point(thumb.x, page.top() - px(34.)), MouseButton::Left);
    up_at(&mut h, point(thumb.x, page.top() - px(34.)), MouseButton::Left);
    assert!(down(&mut h, &text) < 2., "{}", down(&mut h, &text));
    // The bar is no text: nothing was selected, and the caret stays.
    assert!(h.cx.update(|cx| no_selection(text.read(cx))));
}

#[test]
fn an_essay_that_fits_has_no_bar_and_does_not_begin_to_move() {
    let mut h = open(Screen::Welcome);
    let doc = futures_block(h.core.new_doc(None, "Short".into())).meta.id;
    futures_block(h.core.save_doc(doc, "One waits.\n".into(), SaveReason::Autosave));
    show(&mut h, Screen::Essay { doc: Some(doc) });
    let essay = h.active::<EssayScreen>();
    h.settle("the essay", |cx| essay.read(cx).editor.read(cx).save_markdown().contains("waits"));
    let text = h.cx.update(|cx| essay.read(cx).editor.clone());
    let (page, right) = (page_of(&mut h, &text), edge(&mut h));
    down_at(&mut h, point(right - px(5.), page.center().y), MouseButton::Left);
    up_at(&mut h, point(right - px(5.), page.center().y), MouseButton::Left);
    down_at(&mut h, page.center(), MIDDLE);
    go(&mut h, page.center() + down_by(200.), Some(MIDDLE));
    pass(&mut h, 100);
    up_at(&mut h, page.center() + down_by(200.), MIDDLE);
    assert_eq!(down(&mut h, &text), 0.);
}

#[test]
fn held_down_the_middle_button_scrolls_until_it_is_let_go() {
    let mut h = open(Screen::Welcome);
    let text = long_essay(&mut h);
    let from = page_of(&mut h, &text).center();
    down_at(&mut h, from, MIDDLE);
    pass(&mut h, 60);
    assert_eq!(down(&mut h, &text), 0., "nothing moves before the pointer does");
    go(&mut h, from + down_by(6.), Some(MIDDLE));
    pass(&mut h, 60);
    assert_eq!(down(&mut h, &text), 0., "nor while it is near");

    go(&mut h, from + down_by(150.), Some(MIDDLE));
    let seconds = pass(&mut h, 200);
    let went = pixels_down(&mut h, &text);
    assert!(went > 0., "it goes down");
    let slow = went / seconds;
    go(&mut h, from + down_by(300.), Some(MIDDLE));
    let seconds = pass(&mut h, 200);
    let fast = (pixels_down(&mut h, &text) - went) / seconds;
    assert!(fast > slow * 2., "faster further away: {slow}, then {fast}");
    go(&mut h, from - down_by(150.), Some(MIDDLE));
    let turned = down(&mut h, &text);
    pass(&mut h, 200);
    let back = down(&mut h, &text);
    assert!(back < turned, "and back up above it: {turned} to {back}");

    up_at(&mut h, from - down_by(150.), MIDDLE);
    let there = down(&mut h, &text);
    pass(&mut h, 100);
    go(&mut h, from + down_by(300.), None);
    pass(&mut h, 100);
    assert_eq!(down(&mut h, &text), there, "it is over with the button");
    assert!(h.cx.update(|cx| no_selection(text.read(cx))), "nothing was selected");
}

#[test]
fn after_a_click_it_goes_on_until_something_is_done() {
    let mut h = open(Screen::Welcome);
    let text = long_essay(&mut h);
    let from = page_of(&mut h, &text).center();
    let words = h.cx.update(|cx| text.read(cx).save_markdown());
    let begin = |h: &mut H| {
        go(h, from, None);
        down_at(h, from, MIDDLE);
        up_at(h, from, MIDDLE);
        let was = down(h, &text);
        go(h, from + down_by(160.), None);
        pass(h, 100);
        assert!(down(h, &text) > was, "it goes on without the button");
    };
    let over = |h: &mut H, what: &str| {
        let was = down(h, &text);
        go(h, from + down_by(200.), None);
        pass(h, 100);
        assert_eq!(down(h, &text), was, "{what} ends it");
    };
    let caret = |h: &mut H| h.cx.update(|cx| text.read(cx).editor.selection());
    let was = caret(&mut h);

    for button in [MouseButton::Left, MIDDLE, MouseButton::Right] {
        begin(&mut h);
        down_at(&mut h, from + down_by(160.), button);
        up_at(&mut h, from + down_by(160.), button);
        over(&mut h, "a click");
        assert_eq!(caret(&mut h), was, "and does nothing else");
    }
    begin(&mut h);
    h.press("escape");
    over(&mut h, "Escape");
    begin(&mut h);
    let wheel = ScrollEvent { position: from, delta: ScrollDelta::Lines(point(0., -1.)), ..Default::default() };
    VisualTestContext::from_window(h.any(), &h.cx).simulate_event(wheel);
    h.render();
    over(&mut h, "the wheel");
    assert_eq!(h.cx.update(|cx| text.read(cx).save_markdown()), words);
}

/// The wheel over the empty page beside the text moves the text as well, and only once over the text itself.
#[test]
fn the_wheel_works_beside_the_text_too() {
    let mut h = open(Screen::Welcome);
    let text = long_essay(&mut h);
    let page = page_of(&mut h, &text);
    let mut turn = |at: Point<Pixels>| {
        let was = down(&mut h, &text);
        let wheel = ScrollEvent { position: at, delta: ScrollDelta::Pixels(down_by(-100.)), ..Default::default() };
        VisualTestContext::from_window(h.any(), &h.cx).simulate_event(wheel);
        h.render();
        down(&mut h, &text) - was
    };
    let (over, beside) = (turn(page.center()), turn(point(page.left() - px(20.), page.center().y)));
    assert!(over > 0. && beside > 0., "{over}, {beside}");
}

/// A page that keeps its end in sight can be left slowly.
#[test]
fn a_dialogue_is_left_slowly_from_its_end() {
    let mut h = open(Screen::Welcome);
    show(&mut h, Screen::Dialogue { id: None });
    let talk = h.active::<DialogueScreen>();
    for n in 1..=4 {
        type_text(&mut h, &"Is waiting a way of doing something, or of doing nothing? ".repeat(12));
        h.press("ctrl-enter");
        let turns = |cx: &App| talk.read(cx).view.as_ref().map_or(0, |v| v.turns.len());
        h.settle("a reply", |cx| !talk.read(cx).is_busy() && turns(cx) == 2 * n);
    }
    let at = |h: &mut H| h.cx.update(|cx| (talk.read(cx).transcript.offset().y, talk.read(cx).transcript.max_offset().y));
    h.with(&talk, |d, _, cx| {
        d.transcript.scroll_to_bottom();
        cx.notify();
    });
    h.render();
    h.render();
    let (offset, most) = at(&mut h);
    assert!(most > px(200.) && offset == -most, "{offset:?} of {most:?}");
    let from = h.cx.update(|cx| talk.read(cx).transcript.bounds().center());
    down_at(&mut h, from, MIDDLE);
    go(&mut h, from - down_by(60.), Some(MIDDLE));
    pass(&mut h, 400);
    up_at(&mut h, from - down_by(60.), MIDDLE);
    let (offset, most) = at(&mut h);
    assert!(offset > -most + px(5.) && offset < px(0.), "{offset:?} of {most:?}");
}

/// Whether the middle button moves what is at this place: each in turn, with what says where it is.
#[test]
fn the_other_pages_have_both_too() {
    let mut h = open(Screen::Welcome);
    let any = h.any();
    h.cx.simulate_window_resize(any, gpui_kit::size(px(1200.), px(280.)));
    h.render();
    let held = |h: &mut H, from: Point<Pixels>| {
        down_at(h, from, MIDDLE);
        go(h, from + down_by(140.), Some(MIDDLE));
        pass(h, 250);
        up_at(h, from + down_by(140.), MIDDLE);
    };

    show(&mut h, Screen::Settings);
    let settings = h.active::<SettingsScreen>();
    h.with(&settings, |s, _, cx| {
        s.page = cb_ui_screens::settings::Page::LocalAi;
        cx.notify();
    });
    h.render();
    let was = top(&mut h, "ai-details").expect("a button");
    held(&mut h, point(px(800.), px(120.)));
    assert!(top(&mut h, "ai-details").is_none_or(|now| now < was), "the settings moved");
    h.cx.simulate_window_resize(any, gpui_kit::size(px(1200.), px(420.)));

    show(&mut h, Screen::Book);
    let book = h.active::<BookScreen>();
    h.settle("notes", |cx| book.read(cx).entries.len() > 5);
    h.render();
    let there = |h: &mut H| {
        for e in [down_at, up_at] {
            e(h, point(px(500.), px(192.)), MouseButton::Left);
        }
        h.cx.update(|cx| book.read(cx).selected).expect("a note is open")
    };
    let was = there(&mut h);
    held(&mut h, point(px(500.), px(192.)));
    assert_ne!(there(&mut h), was, "another note is there now");

    let id = futures_block(h.core.add_lessons(lessons_file(), None));
    show(&mut h, Screen::Lessons { id: Some(id) });
    let lessons = h.active::<LessonsScreen>();
    let page = h.cx.update(|cx| lessons.read(cx).book().expect("a book").clone());
    h.settle("the lessons", |cx| page.read(cx).page.is_some());
    h.with(&page, |book, window, cx| {
        let chapter = book.pages().last().expect("a chapter").clone();
        book.open(chapter, window, cx);
    });
    h.render();
    let was = h.cx.update(|cx| page.read(cx).scroll.offset().y);
    held(&mut h, point(px(900.), px(220.)));
    let now = h.cx.update(|cx| page.read(cx).scroll.offset().y);
    assert!(now < was, "the lesson moved: {was:?} to {now:?}");
}

/// Where a control is, if it is drawn.
fn top(h: &mut H, id: impl Into<ElementId>) -> Option<Pixels> {
    let (any, id) = (h.any(), id.into());
    h.cx.update_window(any, |_, window, _| window.try_find(id).map(|e| e.bounds().top())).unwrap()
}

fn lessons_file() -> String {
    let head = "---\ncommon-lessons: 1\nid: meno\nwork: Meno\nauthor: Plato\nyear: c. 380 BC\n---\n# Reading the Meno\n\nAbout virtue.\n\n";
    let about = "Socrates asks for the one thing in all the virtues, and Meno answers with many of them. ".repeat(12);
    let idea = |n: usize| format!("### Idea: Thing {n} {{#i{n}}}\nText: {about}\nQuestion: Must there be {n}?\n\n");
    format!("{head}## What is virtue? {{#virtue}}\n\n{}", (1..=6).map(idea).collect::<String>())
}
