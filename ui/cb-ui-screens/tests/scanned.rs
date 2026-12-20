//! A scanned book, whose pages are only pictures: Windows reads their words on this PC, and then they are selected and
//! quoted as those of any other book.

mod common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use cb_ui_kit::Screen;
use cb_ui_screens::ReaderScreen;
use common::{H, essay_with_text, open};
use gpui_kit::{Entity, Modifiers, MouseButton, VisualTestContext, point};

fn shelf(name: &str, bytes: Vec<u8>) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cb-scanned-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a folder");
    let path = dir.join(format!("{name}.pdf"));
    std::fs::write(&path, bytes).expect("the file");
    path
}

fn book(h: &mut H, path: PathBuf) -> Entity<ReaderScreen> {
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| ws.read_pdf(path, window, cx));
    h.settle("the book's tab", |cx| ws.read(cx).active_screen().is_some_and(|s| matches!(s, Screen::Reading { .. })));
    let book = h.active::<ReaderScreen>();
    h.settle("the pages", |cx| book.read(cx).is_open() || book.read(cx).problem.is_some());
    h.render();
    book
}

/// Draws until the words of the page are there.
fn words_of(h: &mut H, book: &Entity<ReaderScreen>, page: usize) {
    for _ in 0..400 {
        h.render();
        if h.cx.update(|cx| book.read(cx).has_words(page)) {
            return;
        }
        h.cx.executor().advance_clock(Duration::from_millis(50));
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("the words of page {page} were not read");
}

/// Where a letter of the made book is in the window: `col` letters into line `row` of a page.
fn at(h: &mut H, book: &Entity<ReaderScreen>, page: usize, row: usize, col: usize) -> gpui_kit::Point<gpui_kit::Pixels> {
    h.cx.update(|cx| {
        let b = book.read(cx);
        let (left, top, k) = b.where_is(page);
        let (x, y) = (left + (50. + col as f32 * 6. + 0.5) * k, top + (66. + row as f32 * 18.) * k);
        b.scroll.bounds().origin + b.scroll.offset() + point(gpui_kit::px(x), gpui_kit::px(y))
    })
}

fn drag(h: &mut H, from: gpui_kit::Point<gpui_kit::Pixels>, to: gpui_kit::Point<gpui_kit::Pixels>) {
    let mut vcx = VisualTestContext::from_window(h.any(), &h.cx);
    let none = Modifiers::default();
    vcx.simulate_mouse_move(from, None, none);
    vcx.simulate_mouse_down(from, MouseButton::Left, none);
    vcx.simulate_mouse_move(to, MouseButton::Left, none);
    vcx.simulate_mouse_up(to, MouseButton::Left, none);
    h.render();
    h.render();
}

#[cfg(windows)]
#[test]
fn the_words_of_a_scanned_page_are_quoted() {
    let kept = std::env::temp_dir().join(format!("cb-scanned-kept-{}", std::process::id()));
    cb_ui_screens::reader::keep_read_pages_in(kept.clone());
    let mut h = open(Screen::Essay { doc: None });
    let (_, editor) = essay_with_text(&mut h);
    let path = shelf("scanned", cb_pdf::made::scanned());
    let started = Instant::now();
    let reader = book(&mut h, path);
    words_of(&mut h, &reader, 0);
    eprintln!("from opening the book to the first page's words: {:?}", started.elapsed());

    // "All men by nature", as on a page with words of its own.
    let (from, to) = (at(&mut h, &reader, 0, 0, 0), at(&mut h, &reader, 0, 0, 17));
    drag(&mut h, from, to);
    h.press("ctrl-enter");
    // The book is cited as a work once the core has answered.
    let quoted = editor.clone();
    h.settle("the quotation", |cx| quoted.read(cx).save_markdown().to_lowercase().contains("men by nature"));
    let text = h.cx.update(|cx| editor.read(cx).save_markdown()).to_lowercase();
    assert!(text.contains("]: aristotle, *metaphysics*, p. 214."), "{text}");

    // What was read is kept for the next time the book is opened.
    let pages: Vec<_> = std::fs::read_dir(&kept).expect("kept").flatten().flat_map(|d| std::fs::read_dir(d.path())).flatten().flatten().collect();
    assert!(pages.iter().any(|p| p.file_name() == "0.txt"), "{pages:?}");
    let _ = std::fs::remove_dir_all(&kept);
}

#[cfg(windows)]
#[test]
fn words_read_in_a_picture_are_found() {
    let mut h = open(Screen::Book);
    let reader = book(&mut h, shelf("found", cb_pdf::made::scanned()));
    words_of(&mut h, &reader, 0);
    h.press("ctrl-f");
    common::type_text(&mut h, "indication");
    h.settle("it to be found", |cx| reader.read(cx).found_on(0));
    // The pages out of sight are read while words are sought, and what is on them is found too.
    h.press("escape");
    h.press("ctrl-f");
    common::type_text(&mut h, " wonder");
    for _ in 0..400 {
        h.render();
        if h.cx.update(|cx| reader.read(cx).found_on(2)) {
            return;
        }
        h.cx.executor().advance_clock(Duration::from_millis(100));
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("\"wonder\" was not found on the third page");
}
