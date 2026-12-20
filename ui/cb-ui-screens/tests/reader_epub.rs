//! An EPUB read beside an essay: its text and contents, finding words, quoting them in the essay with the chapter in a
//! footnote, and coming back to the chapter where it was left.

mod common;

use std::path::PathBuf;

use cb_richtext::{Position, Selection};
use cb_types::{BookId, TabState};
use cb_ui_kit::Screen;
use cb_ui_screens::ReaderScreen;
use cb_ui_screens::reader::Problem;
use common::{H, control_names, essay_with_text, futures_block, open, open_on, type_text};
use gpui_kit::Entity;

/// A file of a made book: "republic", "ethics", "locked", or "broken".
fn shelf(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("cb-reader-epub-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a folder");
    let path = dir.join(format!("{name}.epub"));
    let bytes = match name {
        "ethics" => cb_epub::made::ethics(),
        "locked" => cb_epub::made::locked(),
        "broken" => cb_epub::made::broken(),
        _ => cb_epub::made::republic(),
    };
    std::fs::write(&path, bytes).expect("the file");
    path.to_string_lossy().into_owned()
}

/// Opens the book in this file and waits for its text.
fn book(h: &mut H, path: &str) -> Entity<ReaderScreen> {
    let ws = h.ws.clone();
    let before = h.cx.update(|cx| ws.read(cx).tabs.len());
    h.with(&ws, |ws, window, cx| ws.read_pdf(PathBuf::from(path), window, cx));
    h.settle("the book's tab", |cx| {
        ws.read(cx).tabs.len() > before && ws.read(cx).active_screen().is_some_and(|s| matches!(s, Screen::Reading { .. }))
    });
    let book = h.active::<ReaderScreen>();
    h.settle("the text", |cx| book.read(cx).epub_is_open() || book.read(cx).problem.is_some());
    h.render();
    book
}

/// Selects these words where they are first in the text, and gives the text the keyboard.
fn select(h: &mut H, reader: &Entity<ReaderScreen>, words: &str) {
    let view = h.cx.update(|cx| reader.read(cx).epub_text()).expect("the text");
    h.with(&view, |v, window, cx| {
        let found = v.editor.doc.blocks.iter().find_map(|b| b.inline.text.find(words).map(|at| (b.id, at)));
        let (block, at) = found.expect("the words are in the text");
        let (anchor, head) = (Position { block, offset: at }, Position { block, offset: at + words.len() });
        v.editor.set_selection(Selection { anchor, head });
        v.focus_editor(window, cx);
        cx.notify();
    });
    h.render();
}

fn marks(h: &mut H, id: BookId, count: usize) -> Vec<(u32, String, String)> {
    for _ in 0..200 {
        let all = futures_block(h.core.book_marks(id));
        if all.len() == count {
            return all.into_iter().map(|m| (m.page, m.words, m.label)).collect();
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
fn a_passage_becomes_a_quotation_with_its_chapter() {
    let mut h = open(Screen::Essay { doc: None });
    let (_, editor) = essay_with_text(&mut h);
    let reader = book(&mut h, &shelf("republic"));
    let ws = h.ws.clone();
    h.settle("the title from the book", |cx| {
        let ws = ws.read(cx);
        ws.tabs[ws.active.unwrap()].title.as_ref() == "The Republic"
    });
    assert!(h.cx.update(|cx| ws.read(cx).beside.is_some()), "it stands on the other side of the essay");
    let id = h.cx.update(|cx| reader.read(cx).id);
    let row = futures_block(h.core.book(id));
    assert_eq!((row.title.as_deref(), row.author.as_deref()), (Some("The Republic"), Some("Plato")));

    select(&mut h, &reader, "Behold! human beings");
    assert!(sees(&mut h, "Quote in essay"), "the bar offers it while words are selected");
    h.press("ctrl-c");
    let copied = h.cx.read_from_clipboard().and_then(|c| c.text()).expect("copied");
    assert_eq!(copied, "Behold! human beings");
    h.press("ctrl-enter");
    // The book is cited as a work, as a PDF is: the footnote's label is its key.
    let quoted = editor.clone();
    h.settle("the quotation", |cx| quoted.read(cx).save_markdown().contains("\u{201c}Behold!"));
    let text = h.cx.update(|cx| editor.read(cx).save_markdown());
    assert!(text.contains("\u{201c}Behold! human beings\u{201d}[^plato"), "{text}");
    assert!(text.contains("]: Plato, *The Republic*, bk. VII."), "{text}");
    assert_eq!(marks(&mut h, id, 1), [(1, "Behold! human beings".to_owned(), "bk. VII".to_owned())]);
    let view = h.cx.update(|cx| reader.read(cx).epub_text()).expect("the text");
    assert_eq!(h.cx.update(|cx| view.read(cx).underlined.len()), 1, "the mark has a line under it");

    // The caret put in the marked words offers to take the mark away.
    h.with(&view, |v, _, cx| {
        let sel = v.editor.selection();
        v.editor.set_selection(Selection { anchor: sel.head, head: sel.head });
        cx.notify();
    });
    h.render();
    assert!(sees(&mut h, "Remove mark"));
    h.with(&reader, |r, window, cx| r.remove_epub_mark(window, cx));
    marks(&mut h, id, 0);
    assert_eq!(h.cx.update(|cx| view.read(cx).underlined.len()), 0);
}

#[test]
fn a_part_of_an_older_book_is_cited_with_its_book_and_chapter() {
    let mut h = open(Screen::Essay { doc: None });
    let (_, editor) = essay_with_text(&mut h);
    let reader = book(&mut h, &shelf("ethics"));
    select(&mut h, &reader, "one swallow does not make a summer");
    h.press("ctrl-enter");
    let quoted = editor.clone();
    h.settle("the quotation", |cx| quoted.read(cx).save_markdown().contains("swallow"));
    let text = h.cx.update(|cx| editor.read(cx).save_markdown());
    assert!(text.contains("]: Aristotle, *Nicomachean Ethics*, bk. I, ch. 2."), "{text}");
}

#[test]
fn the_contents_go_to_a_chapter_and_words_are_found() {
    let mut h = open(Screen::Book);
    let reader = book(&mut h, &shelf("republic"));
    assert_eq!(h.cx.update(|cx| reader.read(cx).epub_contents()), ["Book I", "Book VII"]);
    assert_eq!(h.cx.update(|cx| reader.read(cx).epub_chapter(cx)), Some(0));
    h.with(&reader, |r, window, cx| r.go_to_part(1, window, cx));
    h.render();
    assert_eq!(h.cx.update(|cx| reader.read(cx).epub_chapter(cx)), Some(1));

    h.press("ctrl-f");
    assert!(sees(&mut h, "Find in the book"), "the book's own find, not the text box's");
    type_text(&mut h, "Strange PRISONERS");
    let view = h.cx.update(|cx| reader.read(cx).epub_text()).expect("the text");
    h.settle("it to be found", |cx| view.read(cx).editor.selected_text() == "strange prisoners");
    h.press("escape");
    assert!(!sees(&mut h, "Find in the book"));
}

#[test]
fn it_opens_at_the_chapter_where_it_was_left() {
    let mut h = open(Screen::Book);
    let reader = book(&mut h, &shelf("republic"));
    let id = h.cx.update(|cx| reader.read(cx).id);
    h.with(&reader, |r, window, cx| r.go_to_part(1, window, cx));
    h.render();
    let core = h.core.clone();
    h.settle("the chapter to be kept", |_| futures_block(core.book(id)).page == 1);

    // The next start of the app.
    let tab = TabState { kind: TabState::READING.into(), target: id.to_string(), ..TabState::default() };
    let session = cb_types::SessionState { tabs: vec![tab], library_visible: true, ..Default::default() };
    futures_block(h.core.save_session(session));
    let mut h = open_on(h.core.clone(), None);
    let ws = h.ws.clone();
    h.settle("the tab", |cx| ws.read(cx).active_screen() == Some(&Screen::Reading { id }));
    let reader = h.active::<ReaderScreen>();
    h.settle("the text", |cx| reader.read(cx).epub_is_open());
    h.render();
    assert_eq!(h.cx.update(|cx| reader.read(cx).epub_chapter(cx)), Some(1));
}

#[test]
fn what_is_wrong_with_a_book_is_said_in_its_place() {
    let mut h = open(Screen::Book);
    let locked = book(&mut h, &shelf("locked"));
    assert_eq!(h.cx.update(|cx| locked.read(cx).problem), Some(Problem::Protected));
    assert!(sees(&mut h, "protected against copying"));
    let broken = book(&mut h, &shelf("broken"));
    assert_eq!(h.cx.update(|cx| broken.read(cx).problem), Some(Problem::Damaged));
}

#[test]
fn a_quotation_leads_back_to_its_words_in_the_book() {
    let mut h = open(Screen::Essay { doc: None });
    let (essay, editor) = essay_with_text(&mut h);
    let reader = book(&mut h, &shelf("ethics"));
    select(&mut h, &reader, "one swallow does not make a summer");
    h.press("ctrl-enter");
    let quoted = editor.clone();
    h.settle("the quotation", |cx| quoted.read(cx).save_markdown().contains("swallow"));
    let view = h.cx.update(|cx| reader.read(cx).epub_text()).expect("the text");
    h.with(&view, |v, _, cx| {
        let first = v.editor.doc.blocks[0].id;
        v.editor.set_selection(Selection { anchor: Position { block: first, offset: 0 }, head: Position { block: first, offset: 0 } });
        cx.notify();
    });
    h.render();
    h.with(&essay, |e, window, cx| e.open_cited_book(window, cx));
    h.settle("the words chosen again", |cx| view.read(cx).editor.selected_text() == "one swallow does not make a summer");
}
