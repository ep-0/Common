//! A book quoted in an essay is cited as a work: its footnote in the citation style, the bibliography, the way from
//! the quotation back to its page, classical reference numbers in the margin, and books dropped on the window.

mod common;

use std::path::PathBuf;

use cb_ui_kit::Screen;
use cb_ui_richtext::RichTextView;
use cb_ui_screens::ReaderScreen;
use common::{H, essay_with_text, futures_block, open};
use gpui_kit::{Entity, ExternalPaths, FileDropEvent, VisualTestContext, point, px};

/// A file of a made book.
fn shelf(name: &str, bytes: Vec<u8>) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cb-cited-{}", std::process::id()));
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

/// Selects these words on a page of the book and quotes them in the essay; gives back the essay's text.
fn quote(h: &mut H, path: &PathBuf, reader: &Entity<ReaderScreen>, page: usize, words: &str, editor: &Entity<RichTextView>) -> String {
    let text = cb_pdf::Book::open(path).expect("it opens").text(page).text;
    let at = text.find(words).unwrap_or_else(|| panic!("{words:?} in {text:?}"));
    h.with(reader, |r, window, cx| {
        r.selected = Some(((page, at), (page, at + words.len())));
        r.quote_in_essay(window, cx);
    });
    let first = words.split_whitespace().next().unwrap_or_default().to_owned();
    let editor = editor.clone();
    h.settle("the quotation", |cx| editor.read(cx).save_markdown().contains(&format!("\u{201c}{first}")));
    h.cx.update(|cx| editor.read(cx).save_markdown())
}

#[test]
fn a_quoted_book_is_cited_as_a_work() {
    let mut h = open(Screen::Essay { doc: None });
    let (essay, editor) = essay_with_text(&mut h);
    let path = shelf("metaphysics.pdf", cb_pdf::made::metaphysics());
    let reader = book(&mut h, &path);
    let text = quote(&mut h, &path, &reader, 0, "All men by nature", &editor);
    assert!(text.contains("\u{201c}All men by nature\u{201d}[^aristotle-metaphysics_b]"), "{text}");
    assert!(text.contains("[^aristotle-metaphysics_b]: Aristotle, *Metaphysics*, 214."), "{text}");

    // It is a work like any other: the bibliography lists it.
    let doc = h.cx.update(|cx| essay.read(cx).doc.as_ref().map(|d| d.id)).expect("the essay has its file");
    let listed = futures_block(h.core.bibliography(doc, text));
    assert!(listed.works.iter().any(|w| w.text.contains("*Metaphysics*") && w.text.contains("Aristotle")), "{:?}", listed.works);
    let id = h.cx.update(|cx| reader.read(cx).id);
    assert_eq!(futures_block(h.core.cited_book("aristotle-metaphysics_b".into())), Some(id));
    assert_eq!(futures_block(h.core.cited_book("aristotle-metaphysics_r".into())), None);
}

#[test]
fn a_quotation_leads_back_to_its_page() {
    let mut h = open(Screen::Essay { doc: None });
    let (essay, editor) = essay_with_text(&mut h);
    let path = shelf("metaphysics-back.pdf", cb_pdf::made::metaphysics());
    let reader = book(&mut h, &path);
    quote(&mut h, &path, &reader, 1, "Wisdom is knowledge about certain", &editor);
    let near = h.cx.update(|cx| editor.read(cx).editor.note_near_caret());
    let (label, quoted, _) = near.expect("the caret is at the quotation");
    assert!(cb_text::cite::label_keys(&label).any(cb_text::cite::is_book_key), "{label}");
    assert!(quoted.contains("Wisdom is knowledge"), "{quoted}");

    h.with(&reader, |r, _, cx| r.go_to(0, cx));
    h.render();
    h.settle("the first page", |cx| reader.read(cx).place().0 == 0);
    h.with(&essay, |e, window, cx| e.open_cited_book(window, cx));
    h.settle("the page of the words", |cx| reader.read(cx).place().0 == 1);
}

#[test]
fn margin_numbers_are_the_place_in_the_footnote() {
    let mut h = open(Screen::Essay { doc: None });
    let (_, editor) = essay_with_text(&mut h);
    let path = shelf("republic.pdf", cb_pdf::made::republic());
    let reader = book(&mut h, &path);
    let text = quote(&mut h, &path, &reader, 0, "den, which has a mouth open", &editor);
    assert!(text.contains("[^plato-republic_b]: Plato, *Republic* 514a."), "{text}");
    assert!(!text.contains("p. 1"), "{text}");
}

#[test]
fn books_dropped_on_the_window_open() {
    let mut h = open(Screen::Book);
    let pdf = shelf("dropped.pdf", cb_pdf::made::metaphysics());
    let other = shelf("dropped.txt", b"words".to_vec());
    let any = h.any();
    let mut vcx = VisualTestContext::from_window(any, &h.cx);
    let at = point(px(400.), px(300.));
    vcx.simulate_event(FileDropEvent::Entered { position: at, paths: ExternalPaths([pdf].into_iter().collect()) });
    vcx.simulate_event(FileDropEvent::Submit { position: at });
    let ws = h.ws.clone();
    h.settle("the book's tab", |cx| ws.read(cx).active_screen().is_some_and(|s| matches!(s, Screen::Reading { .. })));

    h.with(&ws, |ws, window, cx| ws.dropped(&[other], window, cx));
    h.settle("the quiet line", |cx| ws.read(cx).status_left.as_ref() == "Only books (PDF, EPUB) and videos can be opened here");
}
