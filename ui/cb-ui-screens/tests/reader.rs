//! A book read beside an essay: selecting words with the mouse, quoting them in the essay with the page in a footnote,
//! marks that stay, and coming back to the page where it was left.

mod common;

use std::path::PathBuf;

use cb_types::{BookId, TabState};
use cb_ui_kit::Screen;
use cb_ui_screens::reader::Problem;
use cb_ui_screens::ReaderScreen;
use common::{H, control_names, essay_with_text, futures_block, open, open_on, press_named, type_text};
use gpui_kit::{Entity, Modifiers, MouseButton, VisualTestContext, point};

/// A file of the made book, or of what can go wrong with one: "locked", "pictures", "damaged", or "gone" (no file).
fn shelf(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("cb-reader-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a folder");
    let path = dir.join(format!("{name}.pdf"));
    let bytes = match name {
        "gone" => return path.to_string_lossy().into_owned(),
        "locked" => cb_pdf::made::locked(),
        "pictures" => cb_pdf::made::pictures(),
        "damaged" => b"%PDF-1.7 and nothing more".to_vec(),
        _ => cb_pdf::made::metaphysics(),
    };
    std::fs::write(&path, bytes).expect("the file");
    path.to_string_lossy().into_owned()
}

/// Opens the book in this file and waits for its pages.
fn book(h: &mut H, path: &str) -> Entity<ReaderScreen> {
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| ws.read_pdf(PathBuf::from(path), window, cx));
    h.settle("the book's tab", |cx| ws.read(cx).active_screen().is_some_and(|s| matches!(s, Screen::Reading { .. })));
    let book = h.active::<ReaderScreen>();
    h.settle("the pages", |cx| book.read(cx).is_open() || book.read(cx).problem.is_some());
    h.render();
    book
}

/// Where a character of the made book is in the window: `col` letters into line `row` of the page in front.
fn at(h: &mut H, book: &Entity<ReaderScreen>, page: usize, row: usize, col: usize) -> gpui_kit::Point<gpui_kit::Pixels> {
    h.cx.update(|cx| {
        let b = book.read(cx);
        let (left, top, k) = b.where_is(page);
        let (x, y) = (left + (50. + col as f32 * 6. + 0.5) * k, top + (66. + row as f32 * 18.) * k);
        b.scroll.bounds().origin + b.scroll.offset() + point(gpui_kit::px(x), gpui_kit::px(y))
    })
}

fn drag(h: &mut H, from: gpui_kit::Point<gpui_kit::Pixels>, to: gpui_kit::Point<gpui_kit::Pixels>) {
    let any = h.any();
    let mut vcx = VisualTestContext::from_window(any, &h.cx);
    let none = Modifiers::default();
    vcx.simulate_mouse_move(from, None, none);
    vcx.simulate_mouse_down(from, MouseButton::Left, none);
    vcx.simulate_mouse_move(to, MouseButton::Left, none);
    vcx.simulate_mouse_up(to, MouseButton::Left, none);
    h.render();
    h.render();
}

fn marks(h: &mut H, id: BookId, count: usize) -> Vec<String> {
    for _ in 0..200 {
        let all = futures_block(h.core.book_marks(id));
        if all.len() == count {
            return all.into_iter().map(|m| m.words).collect();
        }
        h.cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("not {count}: {:?}", futures_block(h.core.book_marks(id)));
}

fn sees(h: &mut H, name: &str) -> bool {
    control_names(h).iter().any(|n| n.contains(name))
}

#[test]
fn a_passage_becomes_a_quotation_with_its_page() {
    let mut h = open(Screen::Essay { doc: None });
    let (_, editor) = essay_with_text(&mut h);
    let reader = book(&mut h, &shelf("metaphysics"));
    let ws = h.ws.clone();
    let (beside, title) = h.cx.update(|cx| {
        let ws = ws.read(cx);
        (ws.beside.is_some(), ws.tabs[ws.active.unwrap()].title.to_string())
    });
    assert!(beside, "it stands on the other side of the essay");
    assert_eq!(title, "Metaphysics");

    // "All men by nature"
    let (from, to) = (at(&mut h, &reader, 0, 0, 0), at(&mut h, &reader, 0, 0, 17));
    drag(&mut h, from, to);
    assert!(sees(&mut h, "Discuss"), "the bar stands under the words");
    h.press("ctrl-enter");
    let quoted = editor.clone();
    h.settle("the quotation", |cx| quoted.read(cx).save_markdown().contains("“All men"));
    let text = h.cx.update(|cx| editor.read(cx).save_markdown());
    assert!(text.contains("“All men by nature”[^aristotle-metaphysics_b]"), "{text}");
    assert!(text.contains("[^aristotle-metaphysics_b]: Aristotle, *Metaphysics*, p. 214."), "{text}");
    let id = h.cx.update(|cx| reader.read(cx).id);
    assert_eq!(marks(&mut h, id, 1), ["All men by nature"]);
    assert!(sees(&mut h, "Marked: All men by nature"));
}

#[test]
fn a_mark_stays_and_can_be_taken_away() {
    let mut h = open(Screen::Book);
    let reader = book(&mut h, &shelf("metaphysics"));
    let id = h.cx.update(|cx| reader.read(cx).id);
    let (from, to) = (at(&mut h, &reader, 0, 1, 0), at(&mut h, &reader, 0, 1, 13));
    drag(&mut h, from, to);
    press_named(&mut h, "Mark");
    assert_eq!(marks(&mut h, id, 1), ["An indication"]);
    h.press("ctrl-enter");

    // Closed and opened again.
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| {
        let ix = ws.active.expect("a tab");
        ws.close_tab(ix, window, cx);
    });
    h.render();
    let reader = book(&mut h, &shelf("metaphysics"));
    assert_eq!(h.cx.update(|cx| reader.read(cx).id), id);
    h.settle("the mark", |cx| reader.read(cx).marks.len() == 1);
    let on = at(&mut h, &reader, 0, 1, 4);
    common::click(&mut h, f32::from(on.x), f32::from(on.y));
    assert!(h.cx.update(|cx| reader.read(cx).chosen.is_some()), "a click chooses it");
    press_named(&mut h, "Remove");
    marks(&mut h, id, 0);
    press_named(&mut h, "Undo");
    marks(&mut h, id, 1);
}

#[test]
fn words_can_go_on_on_the_next_page() {
    let mut h = open(Screen::Book);
    let reader = book(&mut h, &shelf("metaphysics"));
    h.with(&reader, |r, window, cx| {
        r.go_to_label("215", window, cx);
        r.selected = Some(((0, "All men by nature desire to know.".len()), (1, 6)));
    });
    h.render();
    h.press("ctrl-c");
    let copied = h.cx.read_from_clipboard().and_then(|c| c.text()).expect("copied");
    assert!(copied.starts_with("An indication of this"), "{copied}");
    assert!(copied.ends_with("loved for themselves. Wisdom"), "{copied}");
}

#[test]
fn it_opens_where_it_was_left() {
    let mut h = open(Screen::Book);
    let reader = book(&mut h, &shelf("metaphysics"));
    let id = h.cx.update(|cx| reader.read(cx).id);
    h.with(&reader, |r, window, cx| r.go_to_label("215", window, cx));
    h.render();
    let core = h.core.clone();
    h.settle("the page to be kept", |_| futures_block(core.book(id)).page == 1);

    // The next start of the app.
    let tab = TabState { kind: TabState::READING.into(), target: id.to_string(), ..TabState::default() };
    let session = cb_types::SessionState { tabs: vec![tab], library_visible: true, ..Default::default() };
    futures_block(h.core.save_session(session));
    let mut h = open_on(h.core.clone(), None);
    let ws = h.ws.clone();
    h.settle("the tab", |cx| ws.read(cx).active_screen() == Some(&Screen::Reading { id }));
    let reader = h.active::<ReaderScreen>();
    h.settle("the pages", |cx| reader.read(cx).is_open());
    h.render();
    assert_eq!(h.cx.update(|cx| reader.read(cx).place().0), 1);
}

#[test]
fn words_are_found_in_the_book() {
    let mut h = open(Screen::Book);
    let reader = book(&mut h, &shelf("metaphysics"));
    h.press("ctrl-f");
    type_text(&mut h, "wonder");
    // What is found is shown a third down the window.
    h.settle("it to be found", |cx| reader.read(cx).page_read() == 2);
    h.press("escape");
    assert!(!sees(&mut h, "Find in the book"));
}

#[test]
fn what_is_wrong_with_a_file_is_said_in_its_place() {
    let mut h = open(Screen::Book);
    let gone = book(&mut h, &shelf("gone"));
    assert_eq!(h.cx.update(|cx| gone.read(cx).problem), Some(Problem::Gone));
    assert!(sees(&mut h, "Find it…"));
    let locked = book(&mut h, &shelf("locked"));
    h.settle("the reason", |cx| locked.read(cx).problem == Some(Problem::Locked));
    assert!(h.ws.clone().read_with(&h.cx, |ws, _| ws.tabs.len()) >= 3);
}

#[test]
fn without_an_essay_nothing_is_quoted() {
    let mut h = open(Screen::Book);
    let reader = book(&mut h, &shelf("metaphysics"));
    let (from, to) = (at(&mut h, &reader, 0, 0, 0), at(&mut h, &reader, 0, 0, 7));
    drag(&mut h, from, to);
    press_named(&mut h, "Quote in essay");
    let ws = h.ws.clone();
    h.settle("the reason", |cx| ws.read(cx).status_left.as_ref() == "Open an essay first");
    assert!(h.cx.update(|cx| reader.read(cx).selected.is_some()), "the words stay selected");
}
