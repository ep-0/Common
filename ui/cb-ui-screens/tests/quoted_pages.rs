//! Words quoted from a printed book as they stand in its text: a passage that runs on to the next page leaves out the
//! notes and the page's number below the first page's text and the running head above the next, and mends the word
//! divided between them.

mod common;

use std::path::PathBuf;

use cb_ui_kit::Screen;
use cb_ui_screens::ReaderScreen;
use common::{H, essay_with_text, open};
use gpui_kit::Entity;

/// A file of a made book.
fn shelf(name: &str, bytes: Vec<u8>) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cb-quoted-pages-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a folder");
    let path = dir.join(name);
    std::fs::write(&path, bytes).expect("the file");
    path
}

/// Opens the book in this file and waits for its pages.
fn book(h: &mut H, path: &PathBuf) -> Entity<ReaderScreen> {
    let ws = h.ws.clone();
    let file = path.clone();
    h.with(&ws, |ws, window, cx| ws.read_pdf(file, window, cx));
    h.settle("the book's tab", |cx| ws.read(cx).active_screen().is_some_and(|s| matches!(s, Screen::Reading { .. })));
    let book = h.active::<ReaderScreen>();
    h.settle("the pages", |cx| book.read(cx).is_open());
    h.render();
    book
}

#[test]
fn a_passage_over_a_page_break_leaves_out_notes_numbers_and_heads() {
    let mut h = open(Screen::Essay { doc: None });
    let (_, editor) = essay_with_text(&mut h);
    let path = shelf("notes.pdf", cb_pdf::made::with_notes());
    let reader = book(&mut h, &path);
    let pdf = cb_pdf::Book::open(&path).expect("it opens");
    let (first, second) = (pdf.text(0).text, pdf.text(1).text);
    let from = first.find("both as to").expect("the words");
    let to = second.find("is the same").expect("the words") + "is the same".len();
    h.with(&reader, |r, window, cx| {
        r.selected = Some(((0, from), (1, to)));
        r.quote_in_essay(window, cx);
    });
    let quoted = editor.clone();
    h.settle("the quotation", |cx| quoted.read(cx).save_markdown().contains("both as to"));
    let text = h.cx.update(|cx| editor.read(cx).save_markdown());
    assert!(text.contains("\u{201c}both as to what its fundamental character is the same\u{201d}"), "{text}");
    for left_out in ["heavenly", "ARISTOTLE"] {
        assert!(!text.contains(left_out), "{left_out} in {text}");
    }
}
