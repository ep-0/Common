//! "What have I written about this?": passages of the other essays beside the paragraph being written.

mod common;

use cb_types::{DocId, SaveReason};
use cb_ui_kit::Screen;
use cb_ui_screens::EssayScreen;
use cb_ui_screens::essay::Pane;
use common::{H, control_names, futures_block, open, press_named};
use gpui_kit::{Entity, Focusable as _};

const NOW: &str = "# On habit\n\nA habit is a memory of the body, and forgetting one takes longer than learning it did.\n\n\
Nothing else is in here but a few words on tea.\n";
const THEN: &str = "# Resolutions\n\nEvery year begins with a list.\n\n\
What the body does not *forget* are its habits, which no resolution reaches.\n\nBy March nobody knows where the list was put.\n";
const WORDS: &str = "What the body does not forget are its habits, which no resolution reaches.";

fn write(h: &mut H, title: &str, text: &str) -> DocId {
    let doc = futures_block(h.core.new_doc(None, title.into())).meta.id;
    futures_block(h.core.save_doc(doc, text.into(), SaveReason::Autosave));
    doc
}

fn open_essay(h: &mut H, doc: DocId) -> Entity<EssayScreen> {
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| ws.open(Screen::Essay { doc: Some(doc) }, window, cx));
    let essay = h.active::<EssayScreen>();
    h.settle("the essay", |cx| essay.read(cx).doc.is_some());
    essay
}

fn caret_in(h: &mut H, essay: &Entity<EssayScreen>, words: &str) {
    let editor = h.cx.update(|cx| essay.read(cx).editor.clone());
    h.with(&editor, |v, window, cx| {
        let block = v.editor.doc.blocks.iter().find(|b| b.text().contains(words)).expect("the paragraph").id;
        v.go_to_block(block, window, cx);
    });
    h.render();
}

fn keyboard_in_text(h: &mut H, essay: &Entity<EssayScreen>) -> bool {
    h.with(essay, |e, window, cx| e.editor.focus_handle(cx).is_focused(window))
}

fn selected(h: &mut H, essay: &Entity<EssayScreen>) -> String {
    h.cx.update(|cx| {
        let ed = &essay.read(cx).editor.read(cx).editor;
        let s = ed.selection();
        assert_eq!(s.anchor.block, s.head.block);
        ed.doc.block(s.anchor.block).expect("a block").text()[s.anchor.offset..s.head.offset].to_owned()
    })
}

#[test]
fn the_key_shows_what_was_written_and_goes_there() {
    let mut h = open(Screen::Book);
    let then = write(&mut h, "Resolutions", THEN);
    let now = write(&mut h, "On habit", NOW);
    let essay = open_essay(&mut h, now);
    caret_in(&mut h, &essay, "A habit is");
    h.press("ctrl-alt-w");
    h.settle("the passage", |cx| !essay.read(cx).written.found.is_empty());
    h.cx.update(|cx| {
        let e = essay.read(cx);
        assert!(e.side_open && e.pane == Pane::Related);
        let found: Vec<_> = e.written.found.iter().map(|p| (p.doc, p.title.as_str(), p.words.as_str())).collect();
        assert_eq!(found, [(then, "Resolutions", WORDS)]);
    });
    let name = format!("Resolutions: {WORDS}");
    assert!(control_names(&mut h).contains(&name), "it can be seen");

    // The keyboard is on it. Escape goes back to the text, where the next word goes.
    assert!(!keyboard_in_text(&mut h, &essay));
    h.press("escape");
    assert!(keyboard_in_text(&mut h, &essay));
    assert!(h.cx.update(|cx| essay.read(cx).side_open), "and the notes stay");
    press_named(&mut h, &name);
    let other = h.active::<EssayScreen>();
    assert_ne!(other, essay, "the other essay is in front");
    h.settle("the other essay", |cx| other.read(cx).doc.is_some());
    assert_eq!(h.cx.update(|cx| other.read(cx).doc.as_ref().map(|d| d.id)), Some(then));
    assert_eq!(selected(&mut h, &other), WORDS);
    assert!(keyboard_in_text(&mut h, &other));

    // The same when it is open already, from the key alone.
    caret_in(&mut h, &other, "By March");
    let essay = open_essay(&mut h, now);
    h.press("ctrl-alt-w");
    h.settle("the keyboard on the passage", |cx| !essay.read(cx).written.found.is_empty());
    for _ in 0..200 {
        if !keyboard_in_text(&mut h, &essay) {
            break;
        }
        h.cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    h.render();
    h.press("enter");
    h.settle("the other essay", |_| true);
    assert_eq!(h.active::<EssayScreen>(), other);
    assert_eq!(selected(&mut h, &other), WORDS);
}

#[test]
fn it_says_when_there_is_nothing_and_leaves_the_keyboard_in_the_text() {
    let mut h = open(Screen::Book);
    write(&mut h, "Resolutions", THEN);
    let now = write(&mut h, "On habit", NOW);
    let essay = open_essay(&mut h, now);
    caret_in(&mut h, &essay, "a few words on tea");
    h.press("ctrl-alt-w");
    let ws = h.ws.clone();
    h.settle("the answer", |cx| ws.read(cx).status_left.contains("Nothing about this"));
    assert!(keyboard_in_text(&mut h, &essay));
    assert!(!control_names(&mut h).iter().any(|n| n == "From your essays"));
}
