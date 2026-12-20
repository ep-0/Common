//! A book's words quoted in the essay while the writer goes on writing, and the way back from a quotation to a page
//! far into a book.

mod common;

use std::path::PathBuf;

use cb_richtext::{Position, Selection};
use cb_types::{BookMark, BookMarkId, Timestamp};
use cb_ui_kit::Screen;
use cb_ui_screens::ReaderScreen;
use common::{H, essay_with_text, open};
use gpui_kit::Entity;

/// A file of a made book.
fn shelf(name: &str, bytes: Vec<u8>) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cb-reader-fixes-{}", std::process::id()));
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

/// Selects these words on a page and quotes them in the essay (Ctrl+Enter), without waiting for them to go in.
fn quote(h: &mut H, path: &PathBuf, reader: &Entity<ReaderScreen>, page: usize, words: &str) {
    let text = cb_pdf::Book::open(path).expect("it opens").text(page).text;
    let at = text.find(words).unwrap_or_else(|| panic!("{words:?} in {text:?}"));
    h.with(reader, |r, window, cx| {
        r.selected = Some(((page, at), (page, at + words.len())));
        r.quote_in_essay(window, cx);
    });
}

#[test]
fn a_quotation_goes_in_where_the_caret_is_when_it_comes() {
    let mut h = open(Screen::Essay { doc: None });
    let (_, editor) = essay_with_text(&mut h);
    let path = shelf("metaphysics.pdf", cb_pdf::made::metaphysics());
    let reader = book(&mut h, &path);
    // The caret at the start of the paragraph, or at its end.
    let caret = |h: &mut H, end: bool| {
        h.with(&editor, |v, _, _| {
            let block = v.editor.doc.blocks.iter().find(|b| b.inline.text.contains("Boredom")).expect("the paragraph");
            let at = Position { block: block.id, offset: if end { block.inline.text.len() } else { 0 } };
            v.editor.set_selection(Selection::caret(at));
        })
    };
    caret(&mut h, false);
    quote(&mut h, &path, &reader, 0, "All men by nature");
    let quoted = editor.clone();
    h.settle("the first quotation", |cx| quoted.read(cx).save_markdown().contains("\u{201c}All men by nature"));

    // Quoted with the caret before the first quotation and its footnote; but the writer goes on at the end of the
    // paragraph, past the first footnote, before the quotation has come.
    caret(&mut h, false);
    quote(&mut h, &path, &reader, 1, "Wisdom is knowledge about certain");
    caret(&mut h, true);
    h.settle("the second quotation", |cx| quoted.read(cx).save_markdown().contains("\u{201c}Wisdom is knowledge"));
    let text = h.cx.update(|cx| editor.read(cx).save_markdown());
    // It went in once, where the caret was when it came: after all the writing and the first quotation.
    assert_eq!(text.matches("\u{201c}Wisdom is knowledge").count(), 1, "{text}");
    let (first, second, last) =
        (text.find("All men by nature"), text.find("Wisdom is knowledge"), text.rfind("Boredom and attention"));
    assert!(first < last && last < second, "{text}");
}

#[test]
fn a_quotation_far_into_a_book_leads_to_its_line() {
    let mut h = open(Screen::Book);
    let lines: Vec<Vec<String>> =
        (0..40).map(|p| (0..20).map(|i| format!("page {p} line {i:02} of a long made book")).collect()).collect();
    let pages: Vec<Vec<&str>> = lines.iter().map(|l| l.iter().map(String::as_str).collect()).collect();
    let pages: Vec<(&[&str], &[(usize, &str)])> = pages.iter().map(|p| (p.as_slice(), &[][..])).collect();
    let path = shelf("long.pdf", cb_pdf::made::margined(&pages, 14.));
    let reader = book(&mut h, &path);
    let words = "page 35 line 12 of a long made book";
    let start = cb_pdf::Book::open(&path).expect("it opens").text(35).text.find(words).expect("the line");
    h.with(&reader, |r, _, cx| {
        r.marks.push(BookMark {
            id: BookMarkId::new(),
            book: r.id,
            page: 35,
            start: start as u32,
            end: (start + words.len()) as u32,
            words: words.into(),
            label: "249".into(),
            created_at: Timestamp::now(),
        });
        r.show_quoted(format!("\u{201c}{words}\u{201d}"), None, cx);
    });
    // The page at once; its line a little under the top of the window once the page's text was read.
    h.render();
    h.settle("the line of the words", |cx| {
        let (page, gone) = reader.read(cx).place();
        page == 35 && gone > 0.3
    });
}
