//! What is typed and not sent, and points put in other words, outlive the tab and the app; nothing is offered twice.

mod common;

use cb_types::{DialogueId, EntryId, StatedSource, TrashRef, TurnRole, TurnStatus};
use cb_ui_kit::Screen;
use cb_ui_screens::dialogue::keep::Keep;
use cb_ui_screens::trash::Asking;
use cb_ui_screens::{BookScreen, DialogueScreen, TrashScreen};
use common::*;
use gpui_kit::{Entity, Focusable as _};

fn boxed(h: &mut H, d: &Entity<DialogueScreen>) -> String {
    h.cx.update(|cx| d.read(cx).composer.read(cx).value().to_string())
}

fn write(h: &mut H, d: &Entity<DialogueScreen>, text: &str) {
    h.with(d, |d, window, cx| d.set_draft(text, window, cx));
    h.render();
}

fn answered(h: &mut H, d: &Entity<DialogueScreen>) {
    h.settle("the reply", |cx| {
        let s = d.read(cx);
        !s.is_busy() && s.view.as_ref().is_some_and(|v| v.turns.last().is_some_and(|t| t.role == TurnRole::Assistant))
    });
}

fn say(h: &mut H, d: &Entity<DialogueScreen>, text: &str) {
    write(h, d, text);
    h.with(d, |d, window, cx| d.send(None, window, cx));
    answered(h, d);
}

fn said(h: &mut H, id: DialogueId) -> Vec<String> {
    let turns = futures_block(h.core.dialogue(id)).turns.into_iter();
    turns.filter(|t| t.role == TurnRole::User && t.status != TurnStatus::Superseded).map(|t| t.content).collect()
}

fn talk(first: &str) -> (H, Entity<DialogueScreen>, DialogueId) {
    let mut h = open(Screen::Dialogue { id: None });
    let d = h.active::<DialogueScreen>();
    say(&mut h, &d, first);
    let id = h.cx.update(|cx| d.read(cx).view.as_ref().expect("a dialogue").id);
    (h, d, id)
}

/// Closes the tab in front, which must be the only one that holds the page.
fn close(h: &mut H, d: Entity<DialogueScreen>) {
    drop(d);
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| ws.close_tab(ws.active.expect("a tab"), window, cx));
    h.render();
}

fn open_dialogue(h: &mut H, id: Option<DialogueId>) -> Entity<DialogueScreen> {
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| ws.open(Screen::Dialogue { id }, window, cx));
    h.render();
    let d = h.active::<DialogueScreen>();
    h.settle("it is read", |cx| id.is_none() || d.read(cx).view.is_some());
    d
}

#[test]
fn a_draft_is_there_again_when_its_dialogue_is() {
    let (mut h, d, id) = talk("Is a hole a thing?");
    write(&mut h, &d, "And a size");
    h.with(&d, |d, window, cx| d.change_last(window, cx));
    // The old message, which nobody has touched, is no draft.
    close(&mut h, d);
    let d = open_dialogue(&mut h, Some(id));
    assert_eq!(boxed(&mut h, &d), "And a size");

    // Both the changed message and what was in the box before it.
    h.with(&d, |d, window, cx| d.change_last(window, cx));
    write(&mut h, &d, "Is a hole anything?");
    close(&mut h, d);
    // One that has not begun keeps its own.
    let new = open_dialogue(&mut h, None);
    assert_eq!(boxed(&mut h, &new), "", "a draft stays with its dialogue");
    write(&mut h, &new, "What is a shadow?");
    let core = h.core.clone();
    // While the app runs, so that a crash takes no more than a moment with it.
    h.settle("written", |_| futures_block(core.session()).unsent.len() == 2);

    let mut again = open_on(h.core.clone(), None);
    let ws = again.ws.clone();
    again.settle("the new one is open", |cx| ws.read(cx).tabs.len() == 1);
    let new = again.active::<DialogueScreen>();
    assert_eq!(boxed(&mut again, &new), "What is a shadow?");
    let d = open_dialogue(&mut again, Some(id));
    assert_eq!(boxed(&mut again, &d), "And a size\n\nIs a hole anything?");
    again.cx.update(|cx| assert!(!d.read(cx).is_busy() && !d.read(cx).is_changing()));
    assert_eq!(said(&mut again, id), ["Is a hole a thing?"], "nothing is sent by itself");

    // Sent, it is gone.
    h = again;
    say(&mut h, &d, "And a size\n\nIs a hole anything?");
    close(&mut h, d);
    let d = open_dialogue(&mut h, Some(id));
    assert_eq!(boxed(&mut h, &d), "");
    h.settle("written", |_| futures_block(core.session()).unsent.len() == 1);
}

#[test]
fn a_message_that_fails_after_its_tab_was_closed_is_not_lost() {
    let (mut h, d, id) = talk("Is a hole a thing?");
    // A dialogue in the trash takes no message.
    futures_block(h.core.delete_dialogue(id));
    write(&mut h, &d, "It has a shape.");
    let ws = h.ws.clone();
    h.with(&d, |d, window, cx| d.send(None, window, cx));
    close(&mut h, d);
    let core = h.core.clone();
    h.settle("it waits", |_| futures_block(core.session()).unsent.iter().any(|u| u.text == "It has a shape."));
    futures_block(h.core.restore_dialogue(id));
    let d = open_dialogue(&mut h, Some(id));
    assert_eq!(boxed(&mut h, &d), "It has a shape.");

    // One that goes out is not brought back, and the page was not needed for it.
    h.with(&d, |d, window, cx| d.send(None, window, cx));
    close(&mut h, d);
    h.settle("it is said", |_| futures_block(core.dialogue(id)).turns.len() == 4);
    let d = open_dialogue(&mut h, Some(id));
    answered(&mut h, &d);
    assert_eq!(boxed(&mut h, &d), "");

    // Of a dialogue that is deleted for good nothing is left.
    write(&mut h, &d, "So it is one.");
    h.with(&d, |d, window, cx| d.delete(window, cx));
    drop(d);
    h.settle("in the trash", |cx| ws.read(cx).tabs.is_empty());
    h.settle("still there", |_| futures_block(core.session()).unsent.iter().any(|u| u.text == "So it is one."));
    h.with(&ws, |ws, window, cx| ws.open(Screen::Trash, window, cx));
    let trash = h.active::<TrashScreen>();
    h.settle("listed", |cx| trash.read(cx).items.as_ref().is_some_and(|i| i.iter().any(|i| i.what == TrashRef::Dialogue(id))));
    h.with(&trash, |t, window, cx| {
        t.asking = Some(Asking::All);
        t.delete_for_good(window, cx);
    });
    h.settle("gone", |_| futures_block(core.session()).unsent.is_empty());
}

fn points(h: &mut H, d: &Entity<DialogueScreen>) -> Entity<Keep> {
    h.with(d, |d, window, cx| d.keep_worked_out(window, cx));
    h.cx.run_until_parked();
    let ws = h.ws.clone();
    let view = h.cx.update(|cx| ws.read(cx).overlay_view().expect("a dialog").clone());
    let keep = view.downcast::<Keep>().ok().expect("the points");
    h.settle("the points", |cx| !keep.read(cx).points.is_empty() || keep.read(cx).nothing.is_some());
    keep
}

fn listed_points(h: &mut H, keep: &Entity<Keep>) -> Vec<(String, bool)> {
    h.cx.update(|cx| {
        let points = &keep.read(cx).points;
        points.iter().map(|p| (p.text.read(cx).value().to_string(), p.ticked)).collect()
    })
}

#[test]
fn a_point_in_other_words_goes_over_into_the_next_list_and_is_kept_once() {
    let (mut h, d, id) = talk("A hole depends on its host.");
    say(&mut h, &d, "A host can do without its hole.");
    let keep = points(&mut h, &d);
    let at = |list: &[(String, bool)], text: &str| list.iter().position(|p| p.0 == text);
    let first = listed_points(&mut h, &keep);
    let ix = at(&first, "A hole depends on its host.").expect("what they said");
    let text = h.cx.update(|cx| keep.read(cx).points[ix].text.clone());
    h.with(&text, |t, window, cx| window.focus(&t.focus_handle(cx), cx));
    h.press("end");
    type_text(&mut h, " Always.");
    h.close_overlay();

    const MINE: &str = "A hole depends on its host. Always.";
    say(&mut h, &d, "So holes are the poorer things.");
    let keep = points(&mut h, &d);
    let second = listed_points(&mut h, &keep);
    assert_eq!(second[0], (MINE.to_owned(), true));
    assert_eq!(at(&second, "A hole depends on its host."), None, "it is not listed in its old words too");
    assert!(at(&second, "So holes are the poorer things.").is_some());

    // The tab closes, the app too.
    h.close_overlay();
    drop((keep, text));
    close(&mut h, d);
    let core = h.core.clone();
    h.settle("written", |_| futures_block(core.session()).unsent.iter().any(|u| u.points.len() == 1));
    let mut h = open_on(h.core.clone(), None);
    let ws = h.ws.clone();
    h.settle("nothing was open", |cx| !ws.read(cx).tabs.is_empty());
    let d = open_dialogue(&mut h, Some(id));
    let keep = points(&mut h, &d);
    let third = listed_points(&mut h, &keep);
    assert_eq!(third, second);

    // Kept, it is not offered again, neither now nor after more was said. The others stay.
    h.with(&keep, |k, window, cx| k.keep(window, cx));
    let ws = h.ws.clone();
    h.settle("kept", |cx| !ws.read(cx).has_overlay());
    let again = points(&mut h, &d);
    assert_eq!(again, keep);
    assert_eq!(listed_points(&mut h, &keep), third[1..]);
    h.close_overlay();
    say(&mut h, &d, "And shadows too.");
    let keep = points(&mut h, &d);
    let last = listed_points(&mut h, &keep);
    assert!(at(&last, MINE).is_none() && at(&last, "A hole depends on its host.").is_none(), "{last:?}");
    assert!(at(&last, "And shadows too.").is_some());
}

#[test]
fn a_changed_message_that_was_stored_before_something_went_wrong_is_sent_again() {
    let (mut h, d, id) = talk("Is a hole a thing?");
    say(&mut h, &d, "It has a shape.");
    write(&mut h, &d, "And a size");
    h.with(&d, |d, window, cx| d.change_last(window, cx));
    const CHANGED: &str = "It has a shape, or none. [only stored]";
    write(&mut h, &d, CHANGED);
    h.with(&d, |d, window, cx| d.send(None, window, cx));
    h.settle("it is told", |cx| d.read(cx).error.is_some());
    assert_eq!(boxed(&mut h, &d), CHANGED);
    h.cx.update(|cx| assert!(d.read(cx).is_changing()));
    h.with(&d, |d, window, cx| d.send(None, window, cx));
    answered(&mut h, &d);
    h.cx.update(|cx| assert!(d.read(cx).error.is_none(), "{:?}", d.read(cx).error));
    assert_eq!(said(&mut h, id), ["Is a hole a thing?", CHANGED]);
    assert_eq!(boxed(&mut h, &d), "And a size");
}

#[test]
fn the_link_below_a_passage_follows_its_corrected_source() {
    let mut h = open(Screen::Book);
    let book = h.active::<BookScreen>();
    let id = EntryId::new();
    futures_block(h.core.capture(cb_types::Capture {
        id,
        text: "\u{201C}What does it take for a person to persist?\u{201D}\n\u{2014} Page title, https://old.example/x".into(),
        origin: cb_types::EntryOrigin::QuickCapture,
        kind_hint: None,
        author: None,
        work: Some("Page title".into()),
        locator: Some("https://old.example/x".into()),
        user_source: None,
        tags: vec![],
        private: false,
        enrich: false,
        context: None,
    }));
    h.settle("the note", |cx| book.read(cx).entries.iter().any(|e| e.id == id));
    h.with(&book, |b, _, cx| b.select(id, cx));
    h.settle("its text", |cx| book.read(cx).detail.as_ref().is_some_and(|d| d.summary.id == id));
    assert!(control_names(&mut h).iter().any(|n| n == "Open the page: old.example"));
    let source =
        StatedSource { author: None, work: Some("Personal Identity".into()), place: Some("https://new.example/y".into()) };
    futures_block(h.core.patch_entry(id, cb_types::EntryPatch { source: Some(source), ..Default::default() }));
    h.settle("the new source", |cx| {
        book.read(cx).detail.as_ref().is_some_and(|d| d.source.work.as_deref() == Some("Personal Identity"))
    });
    let names = control_names(&mut h);
    assert!(names.iter().any(|n| n == "Open the page: new.example"), "{names:?}");
    assert!(!names.iter().any(|n| n.contains("old.example")));
}
