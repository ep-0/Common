//! The notes that bear on a question, in its panel.

mod common;

use cb_types::{Capture, EntryId, EntryKind, EntryOrigin, Provenance};
use cb_ui_kit::Screen;
use cb_ui_screens::{BookScreen, EssayScreen, InsertPicker};
use gpui_kit::Entity;

use common::{H, control_names, futures_block, open, press_named, type_text};

const QUESTION: &str = "Zugzwang, zwischenzug?";

fn note(h: &H, text: &str, kind: EntryKind) -> EntryId {
    let capture = Capture {
        id: EntryId::new(),
        text: text.into(),
        origin: EntryOrigin::QuickCapture,
        kind_hint: Some((kind, Provenance::User)),
        author: None,
        work: None,
        locator: None,
        user_source: None,
        tags: vec![],
        private: false,
        enrich: false,
        context: None,
    };
    futures_block(h.core.capture(capture)).id
}

fn shown(h: &mut H, book: &Entity<BookScreen>) -> Vec<String> {
    h.cx.update(|cx| {
        let bears = book.read(cx).bears.clone().expect("a question");
        bears.read(cx).notes().iter().map(|n| n.display_text.clone()).collect()
    })
}

fn gathered(h: &H, q: EntryId) -> Vec<EntryId> {
    futures_block(h.core.gathered(q)).iter().map(|e| e.id).collect()
}

#[test]
fn a_question_gathers_notes_and_the_person_has_the_last_word() {
    let mut h = open(Screen::Book);
    let book = h.active::<BookScreen>();
    let best = note(&h, "A zugzwang without a zwischenzug is only waiting.", EntryKind::Thought);
    let good = note(&h, "She called every Sunday a zugzwang.", EntryKind::Observation);
    let own = note(&h, "Patience is not consent.", EntryKind::Thought);
    note(&h, "Is a zugzwang a kind of luck?", EntryKind::Question);
    let q = note(&h, QUESTION, EntryKind::Question);
    h.with(&book, |b, _, cx| b.select(q, cx));
    h.settle("the notes", |cx| book.read(cx).bears.as_ref().is_some_and(|b| b.read(cx).notes().len() == 2));
    assert_eq!(gathered(&h, q), [best, good], "the best first");
    let names = control_names(&mut h);
    assert!(names.iter().any(|n| n == "A zugzwang without a zwischenzug is only waiting."), "{names:?}");

    let leave = "Leave out: A zugzwang without a zwischenzug is only waiting.";
    press_named(&mut h, leave);
    assert_eq!(shown(&mut h, &book), ["She called every Sunday a zugzwang."]);
    assert_eq!(gathered(&h, q), [good]);
    press_named(&mut h, "Undo: put the note back");
    h.settle("it is back", |cx| book.read(cx).bears.as_ref().is_some_and(|b| b.read(cx).notes().len() == 2));
    assert_eq!(gathered(&h, q), [best, good]);

    press_named(&mut h, "Add a note…");
    let ws = h.ws.clone();
    let picker = h.cx.update(|cx| ws.read(cx).overlay_view().expect("the picker").clone().downcast::<InsertPicker>().ok().expect("it"));
    type_text(&mut h, "Patience is not consent");
    h.settle("the note is found", |cx| picker.read(cx).found().first() == Some(&own));
    h.press("enter");
    assert!(!h.has_overlay());
    assert_eq!(gathered(&h, q), [own, best, good], "the person's own first");
    assert_eq!(shown(&mut h, &book)[0], "Patience is not consent.");

    // A note of another kind has related notes instead.
    h.with(&book, |b, _, cx| b.select(own, cx));
    h.settle("the other note", |cx| book.read(cx).detail.as_ref().is_some_and(|d| d.summary.id == own));
    assert!(h.cx.update(|cx| book.read(cx).bears.is_none()));

    h.with(&book, |b, _, cx| b.select(q, cx));
    h.settle("the question again", |cx| book.read(cx).bears.as_ref().is_some_and(|b| b.read(cx).notes().len() == 3));
    press_named(&mut h, "New essay from these");
    h.settle("the essay", |cx| active_essay(&ws, cx).is_some_and(|e| e.read(cx).title().starts_with("Zugzwang")));
    let essay = h.active::<EssayScreen>();
    let text = h.cx.update(|cx| essay.read(cx).editor.read(cx).save_markdown());
    let at = |words: &str| text.find(words).unwrap_or_else(|| panic!("{words:?} is missing: {text}"));
    assert!(at("Patience is not consent") < at("without a zwischenzug") && at("without a zwischenzug") < at("every Sunday"));
}

/// The essay in the active tab.
fn active_essay(ws: &Entity<cb_ui_kit::Workspace>, cx: &gpui_kit::App) -> Option<Entity<EssayScreen>> {
    let w = ws.read(cx);
    w.tabs[w.active?].view.view.clone().downcast::<EssayScreen>().ok()
}

#[test]
fn nothing_found_is_said_quietly() {
    let mut h = open(Screen::Book);
    let book = h.active::<BookScreen>();
    let q = note(&h, "Xylophones zzyzx?", EntryKind::Question);
    h.with(&book, |b, _, cx| b.select(q, cx));
    h.settle("the panel", |cx| book.read(cx).bears.is_some());
    h.render();
    let names = control_names(&mut h);
    assert!(names.iter().any(|n| n == "Nothing in your notes bears on this yet."), "{names:?}");
    assert!(!names.iter().any(|n| n == "New essay from these"));
}
