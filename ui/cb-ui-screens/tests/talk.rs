//! Dialogues on the screen: failed replies, choosing how to talk, and names and the trash.

mod common;

use cb_types::{Capture, DialogueId, DialogueMode, EntryId, EntryOrigin, TrashRef, TurnRole, TurnStatus};
use cb_ui_kit::Screen;
use cb_ui_screens::trash::Asking;
use cb_ui_screens::{DialogueScreen, TrashScreen};
use common::{H, control_names, futures_block, open, type_text};
use gpui_kit::{AppContext as _, Bounds, Entity, Pixels, point, px};
use gpui_kit::test::TestWindowExt as _;

/// Presses a button by its id.
fn push(h: &mut H, id: &'static str) {
    let any = h.any();
    h.cx.update_window(any, |_, window, cx| window.click(id, cx)).unwrap();
    h.render();
}

fn shows(h: &mut H, name: &str) -> bool {
    control_names(h).iter().any(|n| n == name)
}

fn send(h: &mut H, d: &Entity<DialogueScreen>, text: &str) {
    h.with(d, |d, window, cx| {
        d.set_draft(text, window, cx);
        d.send(None, window, cx);
    });
}

/// Waits until nothing is being written and something was said.
fn answered(h: &mut H, d: &Entity<DialogueScreen>) {
    h.settle("the reply is over", |cx| {
        let d = d.read(cx);
        !d.is_busy() && d.view.as_ref().is_some_and(|v| v.turns.last().is_some_and(|t| t.role == TurnRole::Assistant))
    });
}

fn last(h: &mut H, d: &Entity<DialogueScreen>) -> cb_types::Turn {
    h.cx.update(|cx| d.read(cx).view.as_ref().expect("a dialogue").turns.last().expect("a turn").clone())
}

fn choose(h: &mut H, d: &Entity<DialogueScreen>, mode: DialogueMode) {
    h.with(d, |d, window, cx| d.choose_mode(mode, window, cx));
}

/// What the reader sees: who said what.
fn said(h: &mut H, d: &Entity<DialogueScreen>) -> Vec<(TurnRole, String)> {
    h.cx.update(|cx| {
        let v = d.read(cx).view.as_ref().expect("a dialogue");
        let live = v.turns.iter().filter(|t| t.status != TurnStatus::Superseded && !t.content.is_empty());
        live.map(|t| (t.role, t.content.clone())).collect()
    })
}

fn typed(h: &mut H, d: &Entity<DialogueScreen>) -> String {
    h.cx.update(|cx| d.read(cx).composer.read(cx).value().to_string())
}

fn note(h: &mut H, text: &str, private: bool) {
    futures_block(h.core.capture(Capture {
        id: EntryId::new(),
        text: text.into(),
        origin: EntryOrigin::QuickCapture,
        kind_hint: None,
        author: None,
        work: None,
        locator: None,
        user_source: None,
        tags: Vec::new(),
        private,
        enrich: false,
        context: None,
    }));
}

/// A new dialogue with a first reply in it.
fn talking(h: &mut H) -> (Entity<DialogueScreen>, DialogueId) {
    let d = h.active::<DialogueScreen>();
    h.render();
    send(h, &d, "Is a heap anything over and above its grains?");
    answered(h, &d);
    let id = h.cx.update(|cx| d.read(cx).view.as_ref().unwrap().id);
    (d, id)
}

#[test]
fn a_failed_reply_says_why_and_is_asked_for_again() {
    let mut h = open(Screen::Dialogue { id: None });
    let d = h.active::<DialogueScreen>();
    h.render();
    send(&mut h, &d, "Is a heap a thing? [fails]");
    answered(&mut h, &d);
    let t = last(&mut h, &d);
    assert_eq!(t.status, TurnStatus::Failed);
    let why = t.problem.expect("a reason");
    assert!(!t.content.contains(&why), "the reason is not part of the reply");
    assert!(!shows(&mut h, "Continue"), "a failed reply is asked for again, not gone on with");

    push(&mut h, "try-again");
    answered(&mut h, &d);
    let again = last(&mut h, &d);
    assert_eq!((again.status, again.problem), (TurnStatus::Complete, None));
    assert_ne!(again.id, t.id);
    assert!(!shows(&mut h, "Try again"), "a whole reply needs nothing");
}

#[test]
fn a_stopped_reply_can_be_gone_on_with() {
    let mut h = open(Screen::Dialogue { id: None });
    let (d, _) = talking(&mut h);
    send(&mut h, &d, "And if one grain is taken away?");
    h.settle("it has begun", |cx| {
        let v = d.read(cx).view.as_ref().unwrap();
        v.turns.last().is_some_and(|t| t.status == TurnStatus::Streaming && !t.content.is_empty())
    });
    push(&mut h, "stop");
    answered(&mut h, &d);
    let t = last(&mut h, &d);
    assert_eq!(t.status, TurnStatus::Cancelled);
    assert!(shows(&mut h, "Try again"));
    push(&mut h, "continue-reply");
    answered(&mut h, &d);
    let whole = last(&mut h, &d);
    assert_eq!((whole.id, whole.status), (t.id, TurnStatus::Complete));
    assert!(whole.content.starts_with(&t.content) && whole.content.len() > t.content.len());
}

/// A dialogue that cannot be read: it is said, with a way to try again, and the page does not wait for ever.
#[test]
fn a_dialogue_that_cannot_be_read_does_not_wait_for_ever() {
    let mut h = open(Screen::Dialogue { id: Some(DialogueId::new()) });
    let d = h.active::<DialogueScreen>();
    assert!(!shows(&mut h, "Send"), "not the page for a new dialogue");
    h.settle("it is told", |cx| d.read(cx).error.is_some());
    assert!(shows(&mut h, "Try again"));

    let mut h = open(Screen::Dialogue { id: None });
    let (d, _) = talking(&mut h);
    // The core loses the dialogue in mid-reply.
    send(&mut h, &d, "And then?");
    h.settle("busy", |cx| d.read(cx).is_busy());
    let _ = futures_block(h.core.shutdown(std::time::Duration::from_secs(1)));
    h.settle("it gives up", |cx| !d.read(cx).is_busy() && d.read(cx).error.is_some());
}

#[test]
fn choosing_a_way_to_discuss_starts_it() {
    let mut h = open(Screen::Dialogue { id: None });
    note(&mut h, "Why is there something rather than nothing?", false);
    note(&mut h, "Nobody is to see this one", true);
    note(&mut h, "asdf", false);
    let ws = h.ws.clone();
    let d = h.active::<DialogueScreen>();
    h.settle("listed", |cx| !ws.read(cx).recent_dialogues.is_empty());
    let listed = h.cx.update(|cx| ws.read(cx).recent_dialogues.clone());

    choose(&mut h, &d, DialogueMode::Socratic);
    answered(&mut h, &d);
    let line = |m: DialogueMode| vec![(TurnRole::Assistant, m.opening_line().to_string())];
    assert_eq!(said(&mut h, &d), line(DialogueMode::Socratic), "at once, and in its own words");

    // Another one before anything was said takes its place.
    choose(&mut h, &d, DialogueMode::Steelman);
    h.settle("the other line", |cx| d.read(cx).view.as_ref().unwrap().mode == DialogueMode::Steelman);
    answered(&mut h, &d);
    assert_eq!(said(&mut h, &d), line(DialogueMode::Steelman));

    // Recent notes to begin with, but not a private one or one that says nothing.
    h.settle("notes", |cx| d.read(cx).notes.is_some());
    let offered = h.cx.update(|cx| d.read(cx).notes.clone().unwrap());
    assert_eq!(offered[0], "Why is there something rather than nothing?");
    assert_eq!(offered.len(), 3);
    assert!(!offered.iter().any(|n| n.contains("Nobody") || n == "asdf"), "{offered:?}");
    assert!(shows(&mut h, &offered[0]));

    h.with(&ws, |ws, _, cx| ws.refresh_lists(cx));
    h.render();
    h.cx.update(|cx| assert_eq!(ws.read(cx).recent_dialogues, listed, "nothing was said yet, so there is nothing to list"));

    // What is in the box is not touched by beginning with a note.
    h.with(&d, |d, window, cx| d.set_draft("half a thought", window, cx));
    let first = offered[0].clone();
    h.with(&d, |d, window, cx| d.say(first, window, cx));
    h.settle("a reply", |cx| {
        let d = d.read(cx);
        !d.is_busy() && d.view.as_ref().unwrap().turns.iter().filter(|t| t.role == TurnRole::Assistant && t.status != TurnStatus::Superseded).count() == 2
    });
    let all = said(&mut h, &d);
    assert_eq!(all[1], (TurnRole::User, offered[0].clone()));
    assert_eq!(all.len(), 3);
    assert!(!shows(&mut h, &offered[1]), "the offer is gone");
    assert_eq!(typed(&mut h, &d), "half a thought");
    h.settle("it is named after what was said", |cx| ws.read(cx).tabs[0].title == offered[0].as_str());
    h.settle("and listed", |cx| ws.read(cx).recent_dialogues[0].1 == offered[0].as_str());
}

#[test]
fn going_back_to_plain_discussion_says_nothing() {
    let mut h = open(Screen::Dialogue { id: None });
    let d = h.active::<DialogueScreen>();
    choose(&mut h, &d, DialogueMode::Open);
    h.render();
    h.cx.update(|cx| assert!(d.read(cx).view.is_none() && !d.read(cx).is_busy()));
    choose(&mut h, &d, DialogueMode::Clarify);
    answered(&mut h, &d);
    choose(&mut h, &d, DialogueMode::Open);
    h.settle("plain again", |cx| {
        let d = d.read(cx);
        !d.is_busy() && d.view.as_ref().unwrap().mode == DialogueMode::Open
    });
    assert_eq!(said(&mut h, &d), []);
    assert!(shows(&mut h, "What's on your mind?"), "the page for a new dialogue");
    send(&mut h, &d, "Is a heap a thing?");
    answered(&mut h, &d);
    let n = said(&mut h, &d).len();

    choose(&mut h, &d, DialogueMode::DevilsAdvocate);
    h.settle("it took a turn", |cx| !d.read(cx).is_busy() && d.read(cx).view.as_ref().unwrap().turns.len() > n + 2);
    let after = said(&mut h, &d);
    assert_eq!(after.len(), n + 1);
    assert_eq!(after.last().unwrap().0, TurnRole::Assistant, "in the middle of a dialogue the AI goes on by itself");
    choose(&mut h, &d, DialogueMode::Open);
    h.settle("plain", |cx| d.read(cx).view.as_ref().unwrap().mode == DialogueMode::Open);
    assert_eq!(said(&mut h, &d), after);
}

#[test]
fn text_in_the_box_is_sent_in_the_way_that_is_chosen() {
    let mut h = open(Screen::Dialogue { id: None });
    let d = h.active::<DialogueScreen>();
    h.with(&d, |d, window, cx| d.set_draft("Is a heap a thing?", window, cx));
    choose(&mut h, &d, DialogueMode::Steelman);
    answered(&mut h, &d);
    let all = said(&mut h, &d);
    assert_eq!((all.len(), &all[0]), (2, &(TurnRole::User, "Is a heap a thing?".to_string())));
    assert_eq!(typed(&mut h, &d), "");
    let modes = |h: &mut H| h.cx.update(|cx| d.read(cx).view.as_ref().unwrap().turns.iter().map(|t| t.mode).collect::<Vec<_>>());
    assert_eq!(modes(&mut h), [DialogueMode::Steelman; 2]);

    h.with(&d, |d, window, cx| d.set_draft("And a pile?", window, cx));
    choose(&mut h, &d, DialogueMode::Socratic);
    h.settle("answered", |cx| !d.read(cx).is_busy() && d.read(cx).view.as_ref().unwrap().turns.len() == 4);
    assert_eq!(modes(&mut h)[2..], [DialogueMode::Socratic; 2]);

    // While a reply is being written only the mode changes, and the text waits in the box.
    send(&mut h, &d, "And a heap of heaps?");
    h.settle("busy", |cx| d.read(cx).view.as_ref().unwrap().turns.len() == 6);
    h.with(&d, |d, window, cx| d.set_draft("next", window, cx));
    choose(&mut h, &d, DialogueMode::Clarify);
    h.settle("the mode", |cx| !d.read(cx).is_busy() && d.read(cx).view.as_ref().unwrap().mode == DialogueMode::Clarify);
    assert_eq!(typed(&mut h, &d), "next");
    assert_eq!(modes(&mut h).len(), 6);
}

/// What the tab, the page and the sidebar call the dialogue.
fn names(h: &mut H, d: &Entity<DialogueScreen>) -> [String; 3] {
    let ws = h.ws.clone();
    h.cx.update(|cx| {
        let v = d.read(cx).view.as_ref().expect("a dialogue");
        let listed = ws.read(cx).recent_dialogues.iter().find(|l| l.0 == v.id).map(|l| l.1.to_string());
        [ws.read(cx).tabs[0].title.to_string(), v.title.clone(), listed.unwrap_or_default()]
    })
}

fn listed_dialogues(h: &mut H) -> Vec<DialogueId> {
    let ws = h.ws.clone();
    h.cx.update(|cx| ws.read(cx).recent_dialogues.iter().map(|d| d.0).collect())
}

#[test]
fn a_dialogue_is_renamed_on_its_page_and_in_the_sidebar() {
    let mut h = open(Screen::Dialogue { id: None });
    let ws = h.ws.clone();
    let blank = h.active::<DialogueScreen>();
    h.with(&blank, |d, window, cx| d.rename(window, cx));
    h.cx.update(|cx| assert!(blank.read(cx).name_box().is_none(), "there is nothing to name yet"));
    assert!(!shows(&mut h, "More actions"));
    let (d, id) = talking(&mut h);
    h.settle("listed", |cx| ws.read(cx).recent_dialogues.iter().any(|l| l.0 == id));

    let composer = h.cx.update(|cx| d.read(cx).composer_focus(cx));
    h.with(&d, |_, window, cx| window.focus(&composer, cx));
    h.render();
    h.press("f2");
    type_text(&mut h, "On heaps");
    h.press("enter");
    h.settle("renamed", |cx| d.read(cx).view.as_ref().unwrap().title == "On heaps");
    h.settle("in the list", |cx| ws.read(cx).recent_dialogues.iter().any(|l| l.1 == "On heaps"));
    assert_eq!(names(&mut h, &d), ["On heaps"; 3]);
    h.with(&d, |_, window, _| assert!(composer.is_focused(window), "the keyboard is back in the box"));
    h.press("f2");
    type_text(&mut h, "Something else");
    h.press("escape");
    assert_eq!(names(&mut h, &d), ["On heaps"; 3]);
    assert_eq!(typed(&mut h, &d), "", "nothing went into the message");

    // From the sidebar, also while a reply is being written.
    send(&mut h, &d, "And then?");
    h.with(&ws, |ws, window, cx| {
        ws.dialogues_open = true;
        ws.rename_dialogue_in_sidebar(id, window, cx);
    });
    h.render();
    h.render();
    type_text(&mut h, "On piles");
    h.press("enter");
    h.settle("renamed again", |cx| ws.read(cx).recent_dialogues.iter().any(|l| l.1 == "On piles"));
    answered(&mut h, &d);
    assert_eq!(names(&mut h, &d), ["On piles"; 3]);
}

#[test]
fn the_menu_of_a_dialogue_in_the_sidebar() {
    let mut h = open(Screen::Book);
    let ws = h.ws.clone();
    h.settle("listed", |cx| !ws.read(cx).recent_dialogues.is_empty());
    h.with(&ws, |ws, _, cx| {
        (ws.essays_open, ws.dialogues_open) = (false, true);
        cx.notify();
    });
    h.render();
    let before = listed_dialogues(&mut h);
    // Search, Capture, Essays, Common Book, Lessons, Dialogues, and then the first dialogue.
    let right_click = |h: &mut H| {
        let at = gpui_kit::point(px(80.), px(274.));
        let mut vcx = gpui_kit::VisualTestContext::from_window(h.any(), &h.cx);
        vcx.simulate_mouse_down(at, gpui_kit::MouseButton::Right, gpui_kit::Modifiers::default());
        vcx.simulate_mouse_up(at, gpui_kit::MouseButton::Right, gpui_kit::Modifiers::default());
        h.render();
        h.render();
    };
    right_click(&mut h);
    h.press("down");
    h.press("enter");
    h.render();
    h.cx.update(|cx| assert!(ws.read(cx).name_box().is_some(), "Rename is first"));
    type_text(&mut h, "Named from the menu");
    h.press("enter");
    h.settle("renamed", |cx| ws.read(cx).recent_dialogues[0].1 == "Named from the menu");
    assert_eq!(listed_dialogues(&mut h), before, "a new name does not move it");

    right_click(&mut h);
    h.press("down");
    h.press("down");
    h.press("enter");
    h.settle("deleted", |cx| ws.read(cx).recent_dialogues.len() == before.len() - 1);
    assert_eq!(listed_dialogues(&mut h), before[1..]);
    assert!(shows(&mut h, "Named from the menu moved to trash"));
    assert!(shows(&mut h, "Undo: bring Named from the menu back"));
    h.with(&ws, |ws, window, cx| ws.undo_delete(window, cx));
    h.settle("back", |cx| ws.read(cx).recent_dialogues.len() == before.len());
    assert_eq!(listed_dialogues(&mut h), before);
    h.cx.update(|cx| assert_eq!(ws.read(cx).tabs.len(), 1, "it was not open, and is not now"));
}

/// Deleted in mid-reply, with a message half typed: the reply stops, the tab closes, and Undo brings all of it back.
#[test]
fn a_deleted_dialogue_comes_back_with_what_was_typed() {
    let mut h = open(Screen::Dialogue { id: None });
    let ws = h.ws.clone();
    let (d, id) = talking(&mut h);
    let before = said(&mut h, &d);
    send(&mut h, &d, "And if one grain is taken away?");
    h.settle("busy", |cx| d.read(cx).is_busy() && d.read(cx).view.as_ref().unwrap().turns.len() == 4);
    h.with(&d, |d, window, cx| d.set_draft("half a thought", window, cx));
    h.with(&d, |d, window, cx| d.delete(window, cx));
    drop(d);
    h.settle("deleted", |cx| ws.read(cx).tabs.is_empty());
    h.settle("not listed", |cx| !ws.read(cx).recent_dialogues.iter().any(|l| l.0 == id));
    let v = futures_block(h.core.dialogue(id));
    assert_eq!(v.turns.last().unwrap().status, TurnStatus::Cancelled, "the reply stopped");
    let trash = futures_block(h.core.deleted_dialogues());
    assert_eq!(trash.iter().map(|t| t.dialogue.id).collect::<Vec<_>>(), [id]);
    assert!(futures_block(h.core.search_everything("heap over".into(), 20)).iter().all(|hit| {
        !matches!(hit.kind, cb_types::SearchHitKind::Turn { dialogue, .. } if dialogue == id)
    }));

    // The status bar forgets; the command palette does not.
    h.cx.executor().advance_clock(std::time::Duration::from_secs(61));
    h.render();
    assert!(!control_names(&mut h).iter().any(|n| n.contains("moved to trash")));
    h.press("ctrl-p");
    type_text(&mut h, "bring back");
    h.press("enter");
    h.settle("open again", |cx| ws.read(cx).tabs.len() == 1);
    let d = h.active::<DialogueScreen>();
    h.settle("as it was", |cx| !d.read(cx).is_busy());
    h.settle("listed", |cx| ws.read(cx).recent_dialogues.iter().any(|l| l.0 == id));
    assert_eq!(typed(&mut h, &d), "half a thought");
    assert_eq!(said(&mut h, &d)[..before.len()], before);
    assert!(futures_block(h.core.deleted_dialogues()).is_empty());
    send(&mut h, &d, "");
    answered(&mut h, &d);
}

#[test]
fn the_sidebar_reaches_every_dialogue() {
    let mut h = open(Screen::Dialogue { id: None });
    let ws = h.ws.clone();
    for n in 0..6 {
        futures_block(h.core.start_dialogue(cb_types::StartDialogue {
            mode: DialogueMode::Open,
            seed: cb_types::Seed::None,
            title: Some(format!("Dialogue {n}")),
            first_message: Some("Is a heap a thing?".into()),
            challenge: cb_types::Challenge::Gentle,
            use_book: false,
            depth: None,
        }));
    }
    h.with(&ws, |ws, _, cx| {
        (ws.essays_open, ws.dialogues_open) = (false, true);
        ws.refresh_lists(cx);
    });
    h.settle("listed", |cx| ws.read(cx).recent_dialogues.len() > 6);
    let seen = |h: &mut H| control_names(h).iter().filter(|n| n.starts_with("Dialogue ")).count();
    assert_eq!(seen(&mut h), 4);
    assert!(shows(&mut h, "Show all"));
    common::click(&mut h, 80., 362.);
    assert_eq!(seen(&mut h), 6);
}

/// The Trash page brings back and deletes for good, and what is gone for good is not offered by Undo any more.
#[test]
fn the_trash_page_gives_back_or_deletes_for_good() {
    let mut h = open(Screen::Dialogue { id: None });
    let ws = h.ws.clone();
    let (d, talk) = talking(&mut h);
    h.with(&d, |d, window, cx| d.delete(window, cx));
    drop(d);
    h.settle("deleted", |cx| ws.read(cx).last_deleted().is_some());
    note(&mut h, "Thrown away, then wanted again.", false);
    let notes = cb_types::EntryQuery { text: Some("thrown".into()), ..Default::default() };
    let wanted = futures_block(h.core.query_entries(notes.clone())).items[0].id;
    futures_block(h.core.delete_entry(wanted, cb_types::DeleteMode::SoftDelete));

    h.with(&ws, |ws, window, cx| ws.open(Screen::Trash, window, cx));
    let page = h.active::<TrashScreen>();
    h.settle("listed", |cx| page.read(cx).items.as_ref().is_some_and(|i| i.len() == 2));
    assert!(shows(&mut h, "Empty trash") && shows(&mut h, "Restore") && shows(&mut h, "Delete for good"));
    let items = h.cx.update(|cx| page.read(cx).items.clone().unwrap());
    let restored = items.iter().find(|i| i.what == TrashRef::Note(wanted)).expect("the note").clone();
    h.with(&page, |p, window, cx| p.restore(&restored, window, cx));
    h.settle("one left", |cx| page.read(cx).items.as_ref().is_some_and(|i| i.len() == 1));
    assert_eq!(futures_block(h.core.query_entries(notes)).items.len(), 1);

    // One question, and nothing happens before it is answered.
    push(&mut h, "empty-trash");
    h.cx.update(|cx| assert_eq!(page.read(cx).asking, Some(Asking::All)));
    assert_eq!(futures_block(h.core.trash()).len(), 1);
    push(&mut h, "delete-yes");
    h.settle("empty", |cx| page.read(cx).items.as_ref().is_some_and(Vec::is_empty));
    h.settle("no way back is offered", |cx| ws.read(cx).last_deleted().is_none());
    assert!(!futures_block(h.core.trash()).iter().any(|i| i.what == TrashRef::Dialogue(talk)));
}

#[test]
fn the_extra_model_is_got_only_when_asked() {
    use cb_ui_screens::meaning::{Meaning, State};
    let mut h = open(Screen::Settings);
    let m = h.cx.update(Meaning::shared);
    h.render();
    assert!(!matches!(h.cx.update(|cx| m.read(cx).state.clone()), State::Getting { .. }), "nothing is got by itself");
    // As when Ollama has not got it.
    let missing = State::Missing { name: "qwen3-embedding:0.6b".into(), why: None };
    h.with(&m, |m, _, cx| {
        m.state = missing.clone();
        m.get(cx);
        assert!(matches!(m.state, State::Getting { .. }));
        m.stop(cx);
        assert_eq!(m.state, missing);
        m.get(cx);
    });
    h.settle("it is there", |cx| m.read(cx).state == State::Got);
}

/// So many lines, which are also so many on the screen.
fn lines(n: usize) -> String {
    (1..=n).map(|i| format!("Line {i}")).collect::<Vec<_>>().join("\n")
}

/// Draws what waits for the next picture, as the window does by itself.
fn frames(h: &mut H) {
    let any = h.any();
    for _ in 0..3 {
        h.cx.update_window(any, |_, window, cx| window.simulate_next_frame(cx)).unwrap();
        h.render();
    }
}

/// Where the turn `from_end` places before the last one stands in the window now.
fn turn_at(h: &mut H, d: &Entity<DialogueScreen>, from_end: usize) -> Bounds<Pixels> {
    h.cx.update(|cx| {
        let d = d.read(cx);
        let v = d.view.as_ref().expect("a dialogue");
        let turns = v.turns.iter().filter(|t| t.status != TurnStatus::Superseded && !t.content.is_empty()).count();
        let mut at = d.transcript.bounds_for_item(turns - 1 - from_end).expect("a drawn turn");
        at.origin += d.transcript.offset();
        at
    })
}

fn page(h: &mut H, d: &Entity<DialogueScreen>) -> Bounds<Pixels> {
    h.cx.update(|cx| d.read(cx).transcript.bounds())
}

#[test]
fn the_box_grows_with_what_is_typed() {
    let mut h = open(Screen::Dialogue { id: None });
    let d = h.active::<DialogueScreen>();
    h.render();
    let room = |h: &mut H, text: &str| {
        h.with(&d, |d, window, cx| d.set_draft(text, window, cx));
        h.render();
        h.cx.update(|cx| {
            let c = d.read(cx).composer.read(cx);
            c.text_bounds().expect("drawn").size.height / c.line_height().expect("a line")
        })
    };
    let close = |a: f32, b: f32| assert!((a - b).abs() < 0.1, "{a} lines, not {b}");
    close(room(&mut h, ""), 3.);
    close(room(&mut h, &lines(15)), 15.);
    let long = "Is a heap anything over and above its grains? ".repeat(20);
    assert!(room(&mut h, &long) > 8., "a long line without breaks counts as it is wrapped");
    // Most of a window of 900: the rest scrolls, and the buttons stay in the window.
    close(room(&mut h, &lines(200)), 31.);
    push(&mut h, "send");
    answered(&mut h, &d);
    assert_eq!(said(&mut h, &d)[0], (TurnRole::User, lines(200)), "nothing is lost");
    close(room(&mut h, ""), 3.);
    // Half of it while there is something over the box to look at.
    close(room(&mut h, &lines(200)), 22.);
}

#[test]
fn a_message_is_in_sight_whole_once_it_is_sent() {
    let mut h = open(Screen::Dialogue { id: None });
    let (d, id) = talking(&mut h);
    for n in 0..4 {
        send(&mut h, &d, &format!("{n}\n{}", lines(18)));
        answered(&mut h, &d);
    }
    frames(&mut h);
    let page_now = page(&mut h, &d);
    let (message, reply) = (turn_at(&mut h, &d, 1), turn_at(&mut h, &d, 0));
    assert!(message.top() >= page_now.top() && message.bottom() <= page_now.bottom(), "{message:?} in {page_now:?}");
    assert!(reply.top() < page_now.bottom(), "the reply begins in sight");

    // Writing the next one makes the box larger; what was at the end of the page stays in sight.
    h.with(&d, |d, window, cx| d.set_draft(&lines(15), window, cx));
    h.render();
    let smaller = page(&mut h, &d);
    assert!(smaller.size.height < page_now.size.height);
    assert!(turn_at(&mut h, &d, 0).bottom() <= smaller.bottom());

    // One that is longer than the page: its end, and the reply to it.
    send(&mut h, &d, &lines(60));
    answered(&mut h, &d);
    frames(&mut h);
    let page_now = page(&mut h, &d);
    let (message, reply) = (turn_at(&mut h, &d, 1), turn_at(&mut h, &d, 0));
    assert!(message.size.height > page_now.size.height);
    assert!(reply.top() > page_now.top() && reply.top() < page_now.bottom(), "{reply:?} in {page_now:?}");

    // Opened again later, the dialogue is at its last words.
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| ws.close_tab(0, window, cx));
    h.with(&ws, |ws, window, cx| ws.open(Screen::Dialogue { id: Some(id) }, window, cx));
    let d = h.active::<DialogueScreen>();
    answered(&mut h, &d);
    frames(&mut h);
    let page_now = page(&mut h, &d);
    let reply = turn_at(&mut h, &d, 0);
    assert!(reply.top() > page_now.top() && reply.top() < page_now.bottom(), "{reply:?} in {page_now:?}");
}

#[test]
fn a_reply_does_not_take_the_reader_away_from_earlier_words() {
    let mut h = open(Screen::Dialogue { id: None });
    let (d, _) = talking(&mut h);
    send(&mut h, &d, &lines(60));
    answered(&mut h, &d);
    send(&mut h, &d, "And if one grain is taken away?");
    h.settle("it has begun", |cx| {
        let v = d.read(cx).view.as_ref().unwrap();
        v.turns.last().is_some_and(|t| t.status == TurnStatus::Streaming && !t.content.is_empty())
    });
    frames(&mut h);
    h.with(&d, |d, _, _| d.transcript.set_offset(point(px(0.), px(0.))));
    h.render();
    answered(&mut h, &d);
    frames(&mut h);
    assert_eq!(h.cx.update(|cx| d.read(cx).transcript.offset().y), px(0.));
}

#[test]
fn a_long_note_can_be_read_whole_over_its_dialogue() {
    let mut h = open(Screen::Dialogue { id: None });
    let text = lines(30);
    let view = futures_block(h.core.start_dialogue(cb_types::StartDialogue {
        mode: DialogueMode::Open,
        seed: cb_types::Seed::Text(text.clone()),
        title: None,
        first_message: Some("Is that so?".into()),
        challenge: cb_types::Challenge::Gentle,
        use_book: false,
        depth: None,
    }));
    assert_eq!(view.seed_text, text);
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| ws.open(Screen::Dialogue { id: Some(view.id) }, window, cx));
    let d = h.active::<DialogueScreen>();
    answered(&mut h, &d);
    frames(&mut h);
    let height = |h: &mut H| h.cx.update(|cx| d.read(cx).transcript.bounds_for_item(0).unwrap().size.height);
    let folded = height(&mut h);
    assert!(folded < px(200.), "{folded:?}");
    push(&mut h, "unfold");
    assert!(shows(&mut h, "Show less"));
    let whole = height(&mut h);
    assert!(whole >= px(600.), "{whole:?}");
    assert_eq!(h.cx.update(|cx| d.read(cx).transcript.offset().y), px(0.), "its first line stays where it was");
}
