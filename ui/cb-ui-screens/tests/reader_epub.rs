//! An EPUB read beside an essay: its text and contents, finding words, quoting them in the essay with the chapter in a
//! footnote, and coming back to the chapter where it was left.

mod common;

use std::path::PathBuf;

use cb_richtext::{Position, Selection};
use cb_types::{BookId, TabState};
use cb_ui_kit::Screen;
use cb_ui_screens::ReaderScreen;
use cb_ui_screens::reader::Problem;
use common::{H, control_names, essay_with_text, futures_block, open, open_on, press_named, type_text};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, px, size};

/// A file of a made book: "republic", "ethics", "locked", or "broken". Each is a file of its own: the tests run side
/// by side, and one would read a file while another writes it.
fn shelf(name: &str) -> String {
    static MADE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!("cb-reader-epub-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a folder");
    let path = dir.join(format!("{name}-{}.epub", MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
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

/// The words lit by Find, as they are in the text.
fn lit(h: &mut H, reader: &Entity<ReaderScreen>) -> Vec<String> {
    let view = h.cx.update(|cx| reader.read(cx).epub_text()).expect("the text");
    h.cx.update(|cx| {
        let v = view.read(cx);
        v.highlights.iter().map(|(id, r)| v.editor.doc.block(*id).expect("a paragraph").inline.text[r.clone()].to_owned()).collect()
    })
}

#[test]
fn finding_waits_for_the_typing_and_keeps_to_the_last_words() {
    let mut h = open(Screen::Book);
    let reader = book(&mut h, &shelf("republic"));
    h.press("ctrl-f");
    type_text(&mut h, "zzz");
    assert!(!sees(&mut h, "Nothing found"), "not before the book was looked through");
    for _ in 0..5 {
        h.cx.executor().advance_clock(std::time::Duration::from_millis(100));
        h.cx.run_until_parked();
    }
    assert!(sees(&mut h, "Nothing found"));
    // Typed on before the first words were looked for: only the last are found.
    h.press("ctrl-a");
    type_text(&mut h, "den");
    h.press("ctrl-a");
    type_text(&mut h, "PRISONERS");
    let watched = reader.clone();
    h.settle("the prisoners found", |cx| {
        let v = watched.read(cx).epub_text().expect("the text");
        !v.read(cx).highlights.is_empty()
    });
    let found = lit(&mut h, &reader);
    assert!(!found.is_empty() && found.iter().all(|w| w.eq_ignore_ascii_case("prisoners")), "{found:?}");
    assert!(!sees(&mut h, "Nothing found"));
}

#[test]
fn letters_typed_before_the_words_found_keep_to_the_place_shown() {
    let mut h = open(Screen::Book);
    let reader = book(&mut h, &shelf("republic"));
    let view = h.cx.update(|cx| reader.read(cx).epub_text()).expect("the text");
    // What is selected, with the paragraph it is in and where in it.
    let chosen = |h: &mut H| {
        h.cx.update(|cx| {
            let v = view.read(cx);
            let head = v.editor.selection().head;
            let paragraph = v.editor.doc.block(head.block).expect("a paragraph").inline.text.to_string();
            (v.editor.selected_text(), paragraph, head.offset)
        })
    };
    h.press("ctrl-f");
    type_text(&mut h, "fire");
    h.settle("a fire found", |cx| view.read(cx).editor.selected_text() == "fire");
    let (_, paragraph, first) = chosen(&mut h);
    assert!(paragraph.contains("blazing"), "{paragraph}");
    // The next: "between the fire and", in the same paragraph.
    h.press("enter");
    h.render();
    let (_, paragraph, next) = chosen(&mut h);
    assert!(paragraph.contains("blazing") && next > first, "{paragraph}");
    let shown = paragraph.find("the fire and").expect("the words") + "the fire".len();
    assert_eq!(next, shown);
    // "the " typed in front: the same place, not the next "the fire" on.
    h.press("home");
    type_text(&mut h, "the ");
    h.settle("the fire found", |cx| view.read(cx).editor.selected_text() == "the fire");
    let (_, paragraph, at) = chosen(&mut h);
    assert!(paragraph.contains("blazing"), "it went on to: {paragraph}");
    assert_eq!(at, shown);
}

#[test]
fn words_are_marked_from_the_bar_and_found_again_when_the_book_changed() {
    let mut h = open(Screen::Book);
    let path = shelf("republic");
    let reader = book(&mut h, &path);
    let id = h.cx.update(|cx| reader.read(cx).id);
    select(&mut h, &reader, "Behold! human beings");
    assert!(sees(&mut h, "Mark"), "the bar offers it while words are selected");
    press_named(&mut h, "Mark");
    assert_eq!(marks(&mut h, id, 1), [(1, "Behold! human beings".to_owned(), "bk. VII".to_owned())]);

    // As if the book had been replaced: the words are no longer at the place kept, and one mark's words are gone.
    let kept = futures_block(h.core.book_marks(id)).remove(0);
    futures_block(h.core.delete_book_mark(kept.id));
    let moved = cb_types::BookMark { id: cb_types::BookMarkId::new(), start: kept.start + 7, end: kept.end + 7, ..kept.clone() };
    let lost = cb_types::BookMark { id: cb_types::BookMarkId::new(), words: "Words that are not in the book".into(), ..kept.clone() };
    futures_block(h.core.keep_book_mark(moved));
    futures_block(h.core.keep_book_mark(lost));

    let mut h = open_on(h.core.clone(), Some(Screen::Book));
    let reader = book(&mut h, &path);
    assert_eq!(h.cx.update(|cx| reader.read(cx).id), id, "the same book");
    assert_eq!(h.cx.update(|cx| reader.read(cx).marks.len()), 2, "the lost mark is kept");
    let view = h.cx.update(|cx| reader.read(cx).epub_text()).expect("the text");
    let underlined: Vec<String> = h.cx.update(|cx| {
        let v = view.read(cx);
        v.underlined.iter().map(|(id, r)| v.editor.doc.block(*id).expect("a paragraph").inline.text[r.clone()].to_owned()).collect()
    });
    assert_eq!(underlined, ["Behold! human beings"], "the moved mark is under its words, the lost one under none");
}

#[test]
fn the_bar_of_selected_words_fits_on_the_narrowest_page() {
    let mut h = open(Screen::Book);
    let reader = book(&mut h, &shelf("republic"));
    select(&mut h, &reader, "Behold! human beings");
    assert!(sees(&mut h, "Discuss"), "there is room for all of them");
    // The narrowest page is 360 wide, and a window like this has no sidebar and a margin of 8.
    h.cx.simulate_window_resize(h.any(), size(px(368.), px(900.)));
    h.render();
    h.render();
    let ws = h.ws.clone();
    let more = h.with(&ws, |_, window, _| window.find("book-more").bounds());
    assert!(more.right() <= px(368.), "{more:?}");
    assert!(sees(&mut h, "Quote in essay") && !sees(&mut h, "Discuss"), "the menu of the words has the rest");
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

/// Right-clicks the middle of the words selected in the book's text, as with the mouse.
fn right_click_selected(h: &mut H, reader: &Entity<ReaderScreen>) {
    let view = h.cx.update(|cx| reader.read(cx).epub_text()).expect("the text");
    h.with(&view, |v, _, cx| {
        v.shared.borrow_mut().autoscroll = true;
        cx.notify();
    });
    h.render();
    h.render();
    let at = h.cx.update(|cx| {
        let v = view.read(cx);
        let selected = v.editor.selection();
        let shared = v.shared.borrow();
        let placed = shared.placed(selected.head.block).expect("the words are on the page");
        let l = &placed.layout;
        let middle = (selected.anchor.offset + selected.head.offset) / 2;
        let p = placed.origin + l.text_origin + l.position(middle, cb_richtext::Affinity::Downstream);
        gpui_kit::point(p.x, p.y + l.m.line_height / 2.)
    });
    let mut vcx = gpui_kit::VisualTestContext::from_window(h.any(), &h.cx);
    vcx.simulate_mouse_down(at, gpui_kit::MouseButton::Right, gpui_kit::Modifiers::default());
    vcx.simulate_mouse_up(at, gpui_kit::MouseButton::Right, gpui_kit::Modifiers::default());
    h.render();
    h.render();
}

/// Clicks the item of the open menu called `name` (the bar has buttons of the same names).
fn choose(h: &mut H, name: &str) {
    use gpui_kit::AppContext as _;
    use gpui_kit::test::TestQueryExt as _;
    let any = h.any();
    let item = h.cx.update_window(any, |_, window, _| {
        let all = window.find_all_by_label(name);
        all.into_iter().find(|e| e.role() == Some(gpui_kit::Role::MenuItem)).map(|e| e.bounds().center())
    });
    let at = item.expect("the window").unwrap_or_else(|| panic!("no {name:?} in the menu"));
    common::click(h, at.x.into(), at.y.into());
}

#[test]
fn the_menu_of_selected_words_marks_and_quotes_them() {
    let mut h = open(Screen::Essay { doc: None });
    let (_, editor) = essay_with_text(&mut h);
    let reader = book(&mut h, &shelf("republic"));
    let id = h.cx.update(|cx| reader.read(cx).id);
    let view = h.cx.update(|cx| reader.read(cx).epub_text()).expect("the text");

    select(&mut h, &reader, "went down yesterday");
    right_click_selected(&mut h, &reader);
    assert_eq!(h.cx.update(|cx| view.read(cx).editor.selected_text()), "went down yesterday", "the right click keeps the words");
    choose(&mut h, "Mark");
    assert_eq!(marks(&mut h, id, 1), [(0, "went down yesterday".to_owned(), "bk. I".to_owned())]);
    assert_eq!(h.cx.update(|cx| view.read(cx).underlined.len()), 1, "the mark has a line under it");

    select(&mut h, &reader, "finished our prayers");
    right_click_selected(&mut h, &reader);
    choose(&mut h, "Quote in essay");
    let quoted = editor.clone();
    h.settle("the quotation", |cx| quoted.read(cx).save_markdown().contains("finished our prayers"));
    let text = h.cx.update(|cx| editor.read(cx).save_markdown());
    assert!(text.contains("\u{201c}finished our prayers\u{201d}[^plato"), "{text}");
    assert!(text.contains("]: Plato, *The Republic*, bk. I."), "{text}");
    assert_eq!(marks(&mut h, id, 2).len(), 2, "quoted words are marked too");
}
