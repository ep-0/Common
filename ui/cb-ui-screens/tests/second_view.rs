//! The same essay on both sides: a second view of it to read on the other side, which follows what is typed, cannot be
//! typed in, closes like any tab and is not opened again as a second editor.

mod common;

use cb_richtext::{Position, Selection};
use cb_types::{DocId, SaveReason};
use cb_ui_kit::Screen;
use cb_ui_richtext::{BarKind, RichTextView};
use cb_ui_screens::EssayScreen;
use cb_ui_screens::essay::second::SecondView;
use common::{H, choose_in_menu, futures_block, open, tab_count, type_text};
use gpui_kit::Entity;

const TEXT: &str = "# On holes\n\nA hole is where something else is not. So it depends on that thing.\n\n\
A host can exist without the hole. No hole can exist without a host.\n";

fn essay(h: &mut H) -> (Entity<EssayScreen>, Entity<RichTextView>, DocId) {
    let doc = futures_block(h.core.new_doc(None, "On holes".into())).meta.id;
    futures_block(h.core.save_doc(doc, TEXT.into(), SaveReason::Autosave));
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| ws.open(Screen::Essay { doc: Some(doc) }, window, cx));
    let essay = h.active::<EssayScreen>();
    h.settle("the essay", |cx| essay.read(cx).doc.is_some());
    let editor = h.cx.update(|cx| essay.read(cx).editor.clone());
    (essay, editor, doc)
}

fn text_of(h: &mut H, editor: &Entity<RichTextView>) -> String {
    h.cx.update(|cx| editor.read(cx).save_markdown())
}

/// Opens the second view from the essay, and returns it with what it shows.
fn show_beside(h: &mut H, essay: &Entity<EssayScreen>) -> (Entity<SecondView>, Entity<RichTextView>) {
    h.with(essay, |e, window, cx| e.show_beside(window, cx));
    h.render();
    second_view(h)
}

/// The second view that is open, and what it shows.
fn second_view(h: &mut H) -> (Entity<SecondView>, Entity<RichTextView>) {
    let ws = h.ws.clone();
    let second = h.cx.update(|cx| {
        ws.read(cx).tabs.iter().find_map(|t| t.view.view.clone().downcast::<SecondView>().ok()).expect("the second view")
    });
    let shown = h.cx.update(|cx| second.read(cx).editor.clone());
    (second, shown)
}

fn side_of(h: &mut H, view: gpui_kit::EntityId) -> bool {
    let ws = h.ws.clone();
    h.cx.update(|cx| ws.read(cx).tabs.iter().find(|t| t.id() == view).expect("its tab").right)
}

#[test]
fn the_essay_is_shown_beside_and_follows_what_is_typed() {
    let mut h = open(Screen::Book);
    let (essay, editor, doc) = essay(&mut h);
    let (second, shown) = show_beside(&mut h, &essay);
    let (essay_id, second_id) = (essay.entity_id(), second.entity_id());
    assert_ne!(side_of(&mut h, essay_id), side_of(&mut h, second_id), "on the other side");
    let ws = h.ws.clone();
    assert_eq!(h.cx.update(|cx| ws.read(cx).beside), Some(second_id), "both are in sight");
    assert!(h.cx.update(|cx| ws.read(cx).in_use(essay_id)), "the essay is still the page written in");
    assert_eq!(text_of(&mut h, &shown), text_of(&mut h, &editor));
    let title = h.cx.update(|cx| ws.read(cx).tabs.iter().find(|t| t.id() == second_id).map(|t| t.title.to_string()));
    assert_eq!(title.as_deref(), Some("On holes"));

    // Asked for again, it is the same one.
    h.with(&essay, |e, window, cx| e.show_beside(window, cx));
    h.render();
    assert_eq!(tab_count(&mut h), 3);

    // Typed on the other side, it is there as it is typed.
    h.with(&editor, |v, window, cx| v.focus_editor(window, cx));
    type_text(&mut h, "Zebra ");
    assert!(text_of(&mut h, &editor).contains("Zebra"));
    assert_eq!(text_of(&mut h, &shown), text_of(&mut h, &editor), "it follows");
    h.press("enter");
    type_text(&mut h, "A new paragraph.");
    assert_eq!(text_of(&mut h, &shown), text_of(&mut h, &editor), "new paragraphs too");

    // The page where one writes still saves.
    h.press("ctrl-s");
    let path = common::path_of(&mut h, doc);
    common::wait_on_disk(&mut h, &path, "A new paragraph.");
}

#[test]
fn nothing_can_be_typed_in_the_second_view() {
    let mut h = open(Screen::Book);
    let (essay, editor, doc) = essay(&mut h);
    let before = text_of(&mut h, &editor);
    let (_second, shown) = show_beside(&mut h, &essay);
    h.with(&shown, |v, window, cx| v.focus_editor(window, cx));
    type_text(&mut h, "Qq");
    h.press("enter");
    h.press("backspace");
    h.press("ctrl-v");
    h.press("ctrl-x");
    assert_eq!(text_of(&mut h, &shown), before, "nothing changes in it");
    assert_eq!(text_of(&mut h, &editor), before, "nor in the essay");
    let path = common::path_of(&mut h, doc);
    assert!(!common::on_disk(&mut h, &path).contains("Qq"));
}

#[test]
fn the_second_view_closes_like_any_tab_and_with_its_essay() {
    let mut h = open(Screen::Book);
    let (essay, editor, doc) = essay(&mut h);
    let (second, _shown) = show_beside(&mut h, &essay);
    let second_id = second.entity_id();
    drop(second);
    assert_eq!(tab_count(&mut h), 3);
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| {
        let ix = ws.tabs.iter().position(|t| t.id() == second_id).expect("its tab");
        ws.close_tab(ix, window, cx);
    });
    h.render();
    assert_eq!(tab_count(&mut h), 2, "only it goes");
    // The essay goes on as before.
    h.with(&editor, |v, window, cx| v.focus_editor(window, cx));
    type_text(&mut h, "Still here ");
    h.press("ctrl-s");
    let path = common::path_of(&mut h, doc);
    common::wait_on_disk(&mut h, &path, "Still here");

    // Shown again, and then its essay is closed: it goes too.
    let (second, _) = show_beside(&mut h, &essay);
    let second_id = second.entity_id();
    drop(second);
    let essay_id = essay.entity_id();
    drop((essay, editor));
    h.with(&ws, |ws, window, cx| {
        let ix = ws.tabs.iter().position(|t| t.id() == essay_id).expect("the essay's tab");
        ws.close_tab(ix, window, cx);
    });
    h.render();
    h.render();
    assert!(h.cx.update(|cx| ws.read(cx).tabs.iter().all(|t| t.id() != second_id)), "it went with its essay");
}

#[test]
fn the_second_view_is_not_opened_again_after_a_restart() {
    let mut h = open(Screen::Book);
    let (essay, _editor, _doc) = essay(&mut h);
    let _ = show_beside(&mut h, &essay);
    let ws = h.ws.clone();
    let written = h.with(&ws, |ws, _, cx| ws.remember_now(cx)).expect("written");
    futures_block(written);
    let session = futures_block(h.core.session());
    assert_eq!(session.tabs.len(), 2, "the book and the essay: {:?}", session.tabs);
    assert_eq!(session.tabs.iter().filter(|t| t.kind == cb_types::TabState::ESSAY).count(), 1, "one essay, never two");
}

/// Each has a scroll position of its own: the second view stays at the beginning while the essay is written further on.
#[test]
fn the_second_view_keeps_its_own_place() {
    let mut h = open(Screen::Book);
    let long: String = (1..80).map(|n| format!("Section {n} says that a hole needs a host, and why.\n\n")).collect();
    let doc = futures_block(h.core.new_doc(None, "On holes".into())).meta.id;
    futures_block(h.core.save_doc(doc, format!("# On holes\n\n{long}"), SaveReason::Autosave));
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| ws.open(Screen::Essay { doc: Some(doc) }, window, cx));
    let essay = h.active::<EssayScreen>();
    h.settle("the essay", |cx| essay.read(cx).doc.is_some());
    let editor = h.cx.update(|cx| essay.read(cx).editor.clone());
    let (_second, shown) = show_beside(&mut h, &essay);
    // The essay is written at its end; the second view is read at the beginning.
    h.with(&editor, |v, window, cx| v.focus_editor(window, cx));
    h.press("ctrl-end");
    h.with(&editor, |v, _, cx| v.scroll_by(gpui_kit::px(2000.), cx));
    h.render();
    type_text(&mut h, " The end.");
    let (written, read) = h.cx.update(|cx| (editor.read(cx).place().1, shown.read(cx).place().1));
    assert!(written > 5., "the essay is far down: {written}");
    assert!(read < 1., "the second view is still at the beginning: {read}");
    assert_eq!(text_of(&mut h, &shown), text_of(&mut h, &editor));
}

/// Shown beside from the essay's menu, the essay is still the page written in: what is typed next goes into it.
#[test]
fn what_is_typed_after_showing_it_beside_goes_into_the_essay() {
    let mut h = open(Screen::Book);
    let (essay, editor, _doc) = essay(&mut h);
    h.with(&editor, |v, window, cx| v.focus_editor(window, cx));
    choose_in_menu(&mut h, "essay-more", "Show this essay beside");
    h.render();
    let (second, shown) = second_view(&mut h);
    let ws = h.ws.clone();
    assert_ne!(side_of(&mut h, essay.entity_id()), side_of(&mut h, second.entity_id()), "on the other side");
    assert!(h.cx.update(|cx| ws.read(cx).in_use(essay.entity_id())), "the essay is the page in use");
    type_text(&mut h, "Zebra ");
    assert!(text_of(&mut h, &editor).contains("Zebra"), "the words are in the essay: {}", text_of(&mut h, &editor));
    assert_eq!(text_of(&mut h, &shown), text_of(&mut h, &editor), "and beside it");
}

/// A footnote put in before the first one: the second view numbers them again, and draws the rule above the first note.
#[test]
fn the_numbers_of_the_notes_follow_in_the_second_view() {
    let mut h = open(Screen::Book);
    let doc = futures_block(h.core.new_doc(None, "On holes".into())).meta.id;
    let text = "# On holes\n\nA hole is where something else is not.[^1] So it depends on that thing.\n\n\
A host can exist without the hole.\n\n[^1]: Lewis and Lewis, 1970.\n";
    futures_block(h.core.save_doc(doc, text.into(), SaveReason::Autosave));
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| ws.open(Screen::Essay { doc: Some(doc) }, window, cx));
    let essay = h.active::<EssayScreen>();
    h.settle("the essay", |cx| essay.read(cx).doc.is_some());
    let editor = h.cx.update(|cx| essay.read(cx).editor.clone());
    let (_second, shown) = show_beside(&mut h, &essay);
    h.render();
    assert_eq!(h.cx.update(|cx| shown.read(cx).shared.borrow().numbers.number_of("1")), Some(1));

    // Before the first note's mark, at the start of the first paragraph.
    h.with(&editor, |v, window, cx| {
        let first = v.editor.doc.blocks.iter().find(|b| b.inline.text.starts_with("A hole")).expect("the paragraph").id;
        v.editor.set_selection(Selection::caret(Position { block: first, offset: 0 }));
        assert!(v.insert_footnote(window, cx));
    });
    h.render();
    h.render();
    let (wanted, numbered, first_note, rule) = h.cx.update(|cx| {
        let v = shown.read(cx);
        let wanted = editor.read(cx).editor.doc.note_numbers();
        let sh = v.shared.borrow();
        let numbered: Vec<_> = wanted.keys().map(|k| (k.clone(), sh.numbers.number_of(k))).collect();
        let first_note = v.editor.doc.blocks[v.editor.doc.notes_start()].id;
        (wanted, numbered, first_note, sh.numbers.rule_above(first_note))
    });
    assert_eq!(wanted.get("1").copied(), Some(2), "the old note is the second now: {wanted:?}");
    for (key, n) in numbered {
        assert_eq!(n, wanted.get(&key).copied(), "note {key:?} beside as in the essay");
    }
    assert!(rule, "the rule is above the first note now: {first_note:?}");
}

/// The paragraph at the top of the second view is taken out on the other side: the view stays about where it was, and
/// what is being found there is looked for again.
#[test]
fn the_second_view_stays_near_when_the_paragraph_at_its_top_goes() {
    let mut h = open(Screen::Book);
    let long: String = (1..80).map(|n| format!("Section {n} says that a hole needs a host, and why.\n\n")).collect();
    let doc = futures_block(h.core.new_doc(None, "On holes".into())).meta.id;
    futures_block(h.core.save_doc(doc, format!("# On holes\n\n{long}"), SaveReason::Autosave));
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| ws.open(Screen::Essay { doc: Some(doc) }, window, cx));
    let essay = h.active::<EssayScreen>();
    h.settle("the essay", |cx| essay.read(cx).doc.is_some());
    let editor = h.cx.update(|cx| essay.read(cx).editor.clone());
    let (_second, shown) = show_beside(&mut h, &essay);
    h.with(&shown, |v, _, cx| v.scroll_by(gpui_kit::px(2000.), cx));
    h.render();
    h.render();
    let (before, top) = h.cx.update(|cx| {
        let v = shown.read(cx);
        (v.place().1, v.shared.borrow().scroll.expect("scrolled").block)
    });
    assert!(before > 5., "the second view is read further down: {before}");

    // A find is open there.
    h.with(&shown, |v, window, cx| v.open_bar(BarKind::Find, window, cx));
    type_text(&mut h, "Zebra");
    assert!(h.cx.update(|cx| shown.read(cx).highlights.is_empty()));

    // The paragraph at its top is taken out on the writing side, and a word is written there.
    h.with(&editor, |v, window, cx| {
        let blocks = &v.editor.doc.blocks;
        let ix = blocks.iter().position(|b| b.id == top).expect("the same paragraph");
        let (before, end) = (&blocks[ix - 1], blocks[ix].inline.len());
        v.editor.set_selection(Selection {
            anchor: Position { block: before.id, offset: before.inline.len() },
            head: Position { block: top, offset: end },
        });
        v.delete_selection(window, cx);
        v.focus_editor(window, cx);
    });
    assert!(h.cx.update(|cx| editor.read(cx).editor.doc.block(top).is_none()), "the paragraph is gone");
    h.render();
    type_text(&mut h, "Zebra ");
    h.render();
    let (after, found) = h.cx.update(|cx| (shown.read(cx).place().1, shown.read(cx).highlights.len()));
    assert!((after - before).abs() < 2., "it stays near: {before} then {after}");
    assert_eq!(found, 1, "what is found is looked for again");
    assert_eq!(text_of(&mut h, &shown), text_of(&mut h, &editor));
}
