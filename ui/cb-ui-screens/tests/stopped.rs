//! "Where I stopped": a line left with an essay for next time. It is left by a command, stands above the text when the
//! essay is opened again, and goes once something is typed or it is closed. What is typed for it is never lost.

mod common;

use cb_types::{DocId, SaveReason};
use cb_ui_kit::Screen;
use cb_ui_richtext::RichTextView;
use cb_ui_screens::EssayScreen;
use common::{H, choose_in_menu, control_names, futures_block, open, press_named, type_text};
use gpui_kit::Entity;

const TEXT: &str = "# On holes\n\nA hole is where something else is not. So it depends on that thing.\n";
const NOTE: &str = "Next: answer Lewis's objection";

fn essay(h: &mut H) -> (Entity<EssayScreen>, Entity<RichTextView>, DocId) {
    let doc = futures_block(h.core.new_doc(None, "On holes".into())).meta.id;
    futures_block(h.core.save_doc(doc, TEXT.into(), SaveReason::Autosave));
    let (essay, editor) = reopen(h, doc);
    (essay, editor, doc)
}

fn reopen(h: &mut H, doc: DocId) -> (Entity<EssayScreen>, Entity<RichTextView>) {
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| ws.open(Screen::Essay { doc: Some(doc) }, window, cx));
    let essay = h.active::<EssayScreen>();
    h.settle("the essay", |cx| essay.read(cx).doc.is_some());
    let editor = h.cx.update(|cx| essay.read(cx).editor.clone());
    (essay, editor)
}

fn close_tab(h: &mut H) {
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| {
        let ix = ws.active.expect("a tab");
        ws.close_tab(ix, window, cx);
    });
    h.render();
}

fn text_of(h: &mut H, editor: &Entity<RichTextView>) -> String {
    h.cx.update(|cx| editor.read(cx).save_markdown())
}

/// The note the core has, once it is this.
fn kept(h: &mut H, doc: DocId, want: Option<&str>) {
    for _ in 0..200 {
        if futures_block(h.core.where_stopped(doc)).as_deref() == want {
            return;
        }
        h.cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("not {want:?}: {:?}", futures_block(h.core.where_stopped(doc)));
}

fn shown(h: &mut H, essay: &Entity<EssayScreen>) -> Option<String> {
    h.cx.update(|cx| essay.read(cx).stopped.shown.clone())
}

fn writing(h: &mut H, essay: &Entity<EssayScreen>) -> bool {
    h.cx.update(|cx| essay.read(cx).stopped.is_writing())
}

/// Leaves a note with the key, as somebody would.
fn leave(h: &mut H, words: &str) {
    h.press("ctrl-alt-l");
    h.render();
    type_text(h, words);
    h.press("enter");
    h.render();
}

#[test]
fn a_note_is_left_and_stands_above_the_text_next_time() {
    let mut h = open(Screen::Book);
    let (essay, editor, doc) = essay(&mut h);
    let before = text_of(&mut h, &editor);
    // Nothing is there until it is asked for.
    assert!(!writing(&mut h, &essay));
    h.press("ctrl-alt-l");
    h.render();
    assert!(writing(&mut h, &essay), "the box is open");
    assert!(control_names(&mut h).iter().any(|n| n == "A note for next time"), "the box has a name");
    type_text(&mut h, NOTE);
    h.press("enter");
    h.render();
    assert!(!writing(&mut h, &essay), "Enter keeps it and closes the box");
    kept(&mut h, doc, Some(NOTE));
    assert_eq!(text_of(&mut h, &editor), before, "the note is not in the essay");
    assert_eq!(shown(&mut h, &essay), None, "it is for next time, not for now");

    // Next time.
    drop((essay, editor));
    close_tab(&mut h);
    let (essay, editor) = reopen(&mut h, doc);
    h.settle("the note", |cx| essay.read(cx).stopped.shown.is_some());
    assert_eq!(shown(&mut h, &essay).as_deref(), Some(NOTE));
    let names = control_names(&mut h);
    assert!(names.iter().any(|n| n == "Close the note from last time"), "{names:?}");
    assert!(names.iter().any(|n| n.contains(NOTE)), "the person's own words: {names:?}");
    // Opening the essay does not take it away, nor is it in the file.
    kept(&mut h, doc, Some(NOTE));
    assert!(!text_of(&mut h, &editor).contains("Lewis"));
    let path = common::path_of(&mut h, doc);
    let file = common::on_disk(&mut h, &path);
    assert!(!file.contains("Lewis"), "never in the file: {file}");
}

#[test]
fn typing_in_the_essay_takes_the_note_away() {
    let mut h = open(Screen::Book);
    let (essay, editor, doc) = essay(&mut h);
    futures_block(h.core.set_where_stopped(doc, Some(NOTE.into())));
    drop((essay, editor));
    close_tab(&mut h);
    let (essay, editor) = reopen(&mut h, doc);
    h.settle("the note", |cx| essay.read(cx).stopped.shown.is_some());
    h.with(&editor, |v, window, cx| v.focus_editor(window, cx));
    type_text(&mut h, "Well, ");
    assert_eq!(shown(&mut h, &essay), None, "gone from the page");
    kept(&mut h, doc, None);
    assert!(text_of(&mut h, &editor).contains("Well, "));
}

#[test]
fn the_close_button_takes_the_note_away() {
    let mut h = open(Screen::Book);
    let (essay, editor, doc) = essay(&mut h);
    futures_block(h.core.set_where_stopped(doc, Some(NOTE.into())));
    drop((essay, editor));
    close_tab(&mut h);
    let (essay, editor) = reopen(&mut h, doc);
    h.settle("the note", |cx| essay.read(cx).stopped.shown.is_some());
    let before = text_of(&mut h, &editor);
    press_named(&mut h, "Close the note from last time");
    assert_eq!(shown(&mut h, &essay), None);
    kept(&mut h, doc, None);
    assert_eq!(text_of(&mut h, &editor), before);
}

#[test]
fn escape_leaves_the_note_as_it_was_and_an_empty_line_takes_it_away() {
    let mut h = open(Screen::Book);
    let (essay, _editor, doc) = essay(&mut h);
    leave(&mut h, NOTE);
    kept(&mut h, doc, Some(NOTE));
    // The box opens with the note in it; what is typed after Escape is forgotten.
    h.press("ctrl-alt-l");
    h.render();
    type_text(&mut h, " first");
    h.press("escape");
    h.render();
    assert!(!writing(&mut h, &essay));
    kept(&mut h, doc, Some(NOTE));
    // Emptied, it takes the note away.
    h.press("ctrl-alt-l");
    h.render();
    h.press("ctrl-a");
    h.press("backspace");
    h.press("enter");
    h.render();
    kept(&mut h, doc, None);
}

#[test]
fn closing_the_tab_with_the_box_open_keeps_the_words() {
    let mut h = open(Screen::Book);
    let (essay, editor, doc) = essay(&mut h);
    let before = text_of(&mut h, &editor);
    h.press("ctrl-alt-l");
    h.render();
    type_text(&mut h, "Next: the second");
    assert_eq!(text_of(&mut h, &editor), before, "all of it is in the box");
    drop((essay, editor));
    close_tab(&mut h);
    kept(&mut h, doc, Some("Next: the second"));
}

#[test]
fn closing_the_window_with_the_box_open_keeps_the_words() {
    let mut h = open(Screen::Book);
    let (_essay, _editor, doc) = essay(&mut h);
    h.press("ctrl-alt-l");
    h.render();
    type_text(&mut h, "Next: Parfit");
    let pending = h.cx.update(|cx| cb_ui_screens::save_open_essays(cx));
    for p in pending {
        futures_block(p);
    }
    kept(&mut h, doc, Some("Next: Parfit"));
}

/// Emptied of the note it opened with, and the tab closed with the box still open: the note goes, as with Enter.
#[test]
fn closing_the_tab_with_the_box_emptied_takes_the_note_away() {
    let mut h = open(Screen::Book);
    let (essay, editor, doc) = essay(&mut h);
    leave(&mut h, NOTE);
    kept(&mut h, doc, Some(NOTE));
    h.press("ctrl-alt-l");
    h.render();
    h.press("ctrl-a");
    h.press("backspace");
    assert!(writing(&mut h, &essay), "the box is still open");
    drop((essay, editor));
    close_tab(&mut h);
    kept(&mut h, doc, None);
}

/// The same when the window closes.
#[test]
fn closing_the_window_with_the_box_emptied_takes_the_note_away() {
    let mut h = open(Screen::Book);
    let (essay, _editor, doc) = essay(&mut h);
    leave(&mut h, NOTE);
    kept(&mut h, doc, Some(NOTE));
    h.press("ctrl-alt-l");
    h.render();
    h.press("ctrl-a");
    h.press("backspace");
    assert!(writing(&mut h, &essay), "the box is still open");
    let pending = h.cx.update(|cx| cb_ui_screens::save_open_essays(cx));
    for p in pending {
        futures_block(p);
    }
    kept(&mut h, doc, None);
}

/// Chosen in the essay's menu with the mouse, the box opens with the keyboard in it and stays open while one types.
#[test]
fn the_box_opens_from_the_menu_with_the_keyboard_in_it() {
    let mut h = open(Screen::Book);
    let (essay, editor, doc) = essay(&mut h);
    let before = text_of(&mut h, &editor);
    choose_in_menu(&mut h, "essay-more", "Leave a note for next time");
    h.render();
    h.render();
    assert!(writing(&mut h, &essay), "the box is open");
    type_text(&mut h, NOTE);
    assert!(writing(&mut h, &essay), "and stays open");
    assert_eq!(text_of(&mut h, &editor), before, "all of it is in the box");
    h.press("enter");
    h.render();
    assert!(!writing(&mut h, &essay));
    kept(&mut h, doc, Some(NOTE));
}
