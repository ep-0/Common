//! How long the AI may take, and what is seen while it works.

mod common;

use std::time::Duration;

use cb_types::{CoreEvent, Depth, DialogueEvent, DialogueId, DialogueMode, TurnId, TurnRole, TurnStatus, WorkStep, Working};
use cb_ui_kit::{Screen, WorkingLine};
use cb_ui_screens::dialogue::keep::Keep;
use cb_ui_screens::{DialogueScreen, EssayScreen};
use common::{H, control_names, futures_block, open, open_with, press_named};
use gpui_kit::{AppContext as _, Entity};
use gpui_kit::test::TestWindowExt as _;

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

fn answered(h: &mut H, d: &Entity<DialogueScreen>) {
    h.settle("the reply is over", |cx| {
        let d = d.read(cx);
        !d.is_busy() && d.view.as_ref().is_some_and(|v| v.turns.last().is_some_and(|t| t.role == TurnRole::Assistant))
    });
}

/// Waits until a reply is being written, and gives the line in its place.
fn at_work(h: &mut H, d: &Entity<DialogueScreen>) -> (DialogueId, TurnId, Entity<WorkingLine>) {
    h.settle("a reply is being written", |cx| d.read(cx).working().is_some());
    h.cx.update(|cx| {
        let d = d.read(cx);
        let v = d.view.as_ref().unwrap();
        (v.id, v.turns.last().unwrap().id, d.working().unwrap().clone())
    })
}

/// The reply at the end of the page.
fn reply(h: &mut H, d: &Entity<DialogueScreen>) -> cb_types::Turn {
    h.cx.update(|cx| {
        let v = d.read(cx).view.clone().unwrap();
        v.turns.into_iter().rfind(|t| t.status != TurnStatus::Superseded).unwrap()
    })
}

/// The core says something.
fn hear(h: &mut H, ev: CoreEvent) {
    h.cx.update(|cx| cb_ui_kit::events::hub(cx).update(cx, |_, cx| cx.emit(ev)));
    h.render();
}

fn text(h: &mut H, line: &Entity<WorkingLine>) -> String {
    h.cx.update(|cx| line.read(cx).text(cx))
}

fn pass(h: &mut H, secs: u64) {
    h.cx.executor().advance_clock(Duration::from_secs(secs));
    h.render();
}

fn dialogue_about(first: &str) -> (H, Entity<DialogueScreen>) {
    let mut h = open(Screen::Dialogue { id: None });
    let d = h.active::<DialogueScreen>();
    h.render();
    send(&mut h, &d, first);
    (h, d)
}

#[test]
fn the_line_counts_by_itself_and_its_dots_move_only_with_the_model() {
    let mut h = open(Screen::Dialogue { id: None });
    let d = h.active::<DialogueScreen>();
    h.with(&d, |d, window, cx| d.choose_depth(Depth::ThinkFirst, window, cx));
    send(&mut h, &d, "Is a heap a thing? [stalls]");
    let (dialogue, turn, line) = at_work(&mut h, &d);
    assert!(!shows(&mut h, "Answer now"), "a quick reply needs no button");

    let mut now = Working {
        step: WorkStep::Thinking,
        elapsed_ms: 42_000,
        work_ms: 42_000,
        expected_ms: Some(60_000),
        signs: 100,
        quiet_ms: 0,
        can_hurry: true,
    };
    hear(&mut h, CoreEvent::Dialogue(DialogueEvent::Working { dialogue, turn, now }));
    assert_eq!(text(&mut h, &line), "Thinking… 0:42 of about a minute");
    assert!(shows(&mut h, "Thinking. Usually about a minute."), "the clock is not read out");
    let lit = h.cx.update(|cx| line.read(cx).lit());
    pass(&mut h, 3);
    assert_eq!(text(&mut h, &line), "Thinking… 0:45 of about a minute");
    pass(&mut h, 13);
    assert_eq!(text(&mut h, &line), "Thinking… Nothing new for 20 seconds. You can wait, or stop it.");
    assert_eq!(h.cx.update(|cx| line.read(cx).lit()), lit, "nothing came");

    (now.signs, now.elapsed_ms, now.work_ms) = (101, 90_000, 90_000);
    hear(&mut h, CoreEvent::Dialogue(DialogueEvent::Working { dialogue, turn, now }));
    assert_ne!(h.cx.update(|cx| line.read(cx).lit()), lit);
    assert_eq!(text(&mut h, &line), "Thinking… 1:30, longer than usual");

    push(&mut h, "answer-now");
    assert!(!shows(&mut h, "Answer now"), "once is enough");
    answered(&mut h, &d);
    assert_eq!(reply(&mut h, &d).status, TurnStatus::Complete);
    assert!(h.cx.update(|cx| d.read(cx).working().is_none()));
}

#[test]
fn it_says_that_it_waits() {
    let (mut h, d) = dialogue_about("Is a heap a thing? [waits]");
    let (.., line) = at_work(&mut h, &d);
    assert!(text(&mut h, &line).starts_with("Waiting for another answer to be finished…"));
    h.settle("its turn", |cx| !line.read(cx).text(cx).starts_with("Waiting"));
    answered(&mut h, &d);
}

/// The page does not read the dialogue again and again while a reply is written, and shows nothing of it. No time passes
/// for the page here, so it hears of the end only from the core.
#[test]
fn the_page_reads_the_dialogue_at_the_beginning_and_at_the_end() {
    let (mut h, d) = dialogue_about("Is a heap a thing?");
    let (id, ..) = at_work(&mut h, &d);
    let first = reply(&mut h, &d).content;
    std::thread::sleep(Duration::from_millis(400));
    h.render();
    assert!(futures_block(h.core.dialogue(id)).turns.last().unwrap().content.len() > first.len(), "it goes on");
    assert_eq!(reply(&mut h, &d).content, first, "the page has not looked");
    for _ in 0..400 {
        h.render();
        if h.cx.update(|cx| !d.read(cx).is_busy()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let whole = reply(&mut h, &d);
    assert_eq!(whole.status, TurnStatus::Complete);
    assert_eq!(whole.content, futures_block(h.core.dialogue(id)).turns.last().unwrap().content);
}

#[test]
fn a_choice_in_the_menu_counts_for_every_dialogue() {
    let mut h = open(Screen::Dialogue { id: None });
    let d = h.active::<DialogueScreen>();
    h.settle("the times", |cx| d.read(cx).depth() == Depth::RightAway);
    press_named(&mut h, "Time for the answer: Right away, a few seconds");
    h.press("down");
    h.press("down");
    h.press("enter");
    assert_eq!(h.cx.update(|cx| d.read(cx).depth()), Depth::ThinkFirst);
    assert!(shows(&mut h, "Time for the answer: Think first, about 30 seconds"));
    h.settle("saved", |_| true);
    assert_eq!(futures_block(h.core.settings()).dialogue.depth, Depth::ThinkFirst);

    let ws = h.ws.clone();
    h.settle("the dialogues", |cx| !ws.read(cx).recent_dialogues.is_empty());
    let id = h.cx.update(|cx| ws.read(cx).recent_dialogues[0].0);
    h.with(&ws, |ws, window, cx| ws.open(Screen::Dialogue { id: Some(id) }, window, cx));
    let other = h.active::<DialogueScreen>();
    h.settle("the same there", |cx| other.read(cx).depth() == Depth::ThinkFirst);
}

#[test]
fn a_choice_that_could_not_be_saved_goes_back() {
    let mut h = open(Screen::Dialogue { id: None });
    let d = h.active::<DialogueScreen>();
    h.with(&d, |d, window, cx| d.choose_depth(Depth::ThinkTwice, window, cx));
    h.settle("saved", |_| true);
    let _ = futures_block(h.core.shutdown(Duration::from_secs(1)));
    h.with(&d, |d, window, cx| {
        // The second one is chosen before it is known that the first one failed.
        d.choose_depth(Depth::ThinkFirst, window, cx);
        d.choose_depth(Depth::TakeYourTime, window, cx);
        assert_eq!(d.depth(), Depth::TakeYourTime);
    });
    h.settle("it goes back", |cx| d.read(cx).depth() == Depth::ThinkTwice);
    let ws = h.ws.clone();
    assert!(h.cx.update(|cx| ws.read(cx).status_left.starts_with("Couldn't save the setting")));
}

/// Nothing is lost by asking for another answer: the one that is there goes only when there is a whole new one.
#[test]
fn another_answer_that_does_not_come_leaves_the_earlier_one() {
    let (mut h, d) = dialogue_about("Is a heap a thing? [fails again]");
    answered(&mut h, &d);
    let before = reply(&mut h, &d);

    h.with(&d, |d, window, cx| d.answer_again(Depth::TakeYourTime, window, cx));
    at_work(&mut h, &d);
    assert_ne!(reply(&mut h, &d).id, before.id, "the new one stands in its place");
    push(&mut h, "stop");
    answered(&mut h, &d);
    let now = reply(&mut h, &d);
    assert_eq!((now.id, now.content, now.status), (before.id, before.content.clone(), before.status));
    let stays = |h: &mut H| h.cx.update(|cx| d.read(cx).stays());
    assert_eq!(stays(&mut h), Some("The earlier answer stays."));
    assert!(!shows(&mut h, "Try again"), "nothing is missing");
    assert_eq!(h.cx.update(|cx| d.read(cx).depth()), Depth::RightAway, "that was for this answer only");

    h.with(&d, |d, window, cx| d.answer_again(Depth::RightAway, window, cx));
    assert_eq!(stays(&mut h), None);
    answered(&mut h, &d);
    assert_eq!(reply(&mut h, &d).id, before.id);
    assert_eq!(stays(&mut h), Some("The new answer could not be finished. The earlier one stays."));

    send(&mut h, &d, "And if one grain is taken away?");
    assert_eq!(stays(&mut h), None);
    at_work(&mut h, &d);
    answered(&mut h, &d);
    let before = reply(&mut h, &d);
    h.with(&d, |d, window, cx| d.answer_again(Depth::ThinkFirst, window, cx));
    at_work(&mut h, &d);
    answered(&mut h, &d);
    assert_ne!(reply(&mut h, &d).id, before.id);
    assert_eq!(stays(&mut h), None);
}

#[test]
fn the_last_answer_is_asked_for_again_with_the_keyboard() {
    let mut h = open(Screen::Dialogue { id: None });
    let d = h.active::<DialogueScreen>();
    h.with(&d, |d, window, cx| d.choose_mode(DialogueMode::Socratic, window, cx));
    h.settle("the first words", |cx| d.read(cx).view.is_some() && !d.read(cx).is_busy());
    assert!(!shows(&mut h, "The last answer"), "those are always the same");

    send(&mut h, &d, "Is a heap a thing?");
    at_work(&mut h, &d);
    assert!(!shows(&mut h, "The last answer"));
    answered(&mut h, &d);
    let before = reply(&mut h, &d);
    press_named(&mut h, "The last answer");
    h.press("shift-f10");
    // The last of the menu, and the first of the four.
    h.press("up");
    h.press("enter");
    h.press("enter");
    at_work(&mut h, &d);
    answered(&mut h, &d);
    assert_ne!(reply(&mut h, &d).id, before.id);
}

#[test]
fn other_slow_work_has_the_same_line() {
    let mut h = open_with(Screen::Dialogue { id: None }, |script| script.latency = Duration::from_millis(400));
    let d = h.active::<DialogueScreen>();
    h.render();
    for words in ["Is a hole a thing?", "A hole depends on its host."] {
        send(&mut h, &d, words);
        at_work(&mut h, &d);
        answered(&mut h, &d);
    }
    h.with(&d, |d, window, cx| d.keep_worked_out(window, cx));
    h.render();
    let ws = h.ws.clone();
    let keep = h.cx.update(|cx| ws.read(cx).overlay_view().unwrap().clone().downcast::<Keep>().ok().unwrap());
    let line = h.cx.update(|cx| keep.read(cx).working().expect("it is being read").clone());
    assert!(text(&mut h, &line).starts_with("Reading the dialogue…"));
    let lit = h.cx.update(|cx| line.read(cx).lit());
    h.settle("a sign of life", |cx| line.read(cx).lit() != lit);
    h.settle("the points", |cx| !keep.read(cx).points.is_empty());
    assert!(h.cx.update(|cx| keep.read(cx).working().is_none()));
    h.close_overlay();

    h.with(&ws, |ws, window, cx| ws.open(Screen::Essay { doc: None }, window, cx));
    let (essay, _) = common::essay_with_text(&mut h);
    let critic = h.cx.update(|cx| essay_critic(&essay, cx));
    h.with(&critic, |c, _, cx| c.read(false, cx));
    h.render();
    let line = h.cx.update(|cx| critic.read(cx).working().expect("it is being read").clone());
    assert!(text(&mut h, &line).starts_with("Reading the beginning…"));
    h.with(&critic, |c, _, cx| c.stop(cx));
    assert!(h.cx.update(|cx| critic.read(cx).working().is_none()));
}

fn essay_critic(essay: &Entity<EssayScreen>, cx: &gpui_kit::App) -> Entity<cb_ui_screens::essay::critic::Critic> {
    essay.read(cx).critic.clone()
}

/// The status bar tells of an answer that took its time and ended while something else was in front.
#[test]
fn an_answer_that_was_finished_elsewhere_is_told_once() {
    let mut h = open(Screen::Essay { doc: None });
    let ws = h.ws.clone();
    h.settle("the dialogues", |cx| !ws.read(cx).recent_dialogues.is_empty());
    let (dialogue, title) = h.cx.update(|cx| ws.read(cx).recent_dialogues[0].clone());
    let told = |h: &mut H| h.cx.update(|cx| ws.read(cx).told().map(ToString::to_string));
    let reply = |h: &mut H, secs: u64, status: TurnStatus| {
        pass(h, 10);
        let turn = TurnId::new();
        hear(h, CoreEvent::Dialogue(DialogueEvent::Working { dialogue, turn, now: Working::default() }));
        pass(h, secs);
        hear(h, CoreEvent::Dialogue(DialogueEvent::TurnFinished { dialogue, turn, status, metrics: None }));
        told(h)
    };
    assert_eq!(reply(&mut h, 12, TurnStatus::Complete), None, "it was quick");
    assert_eq!(reply(&mut h, 25, TurnStatus::Cancelled), None, "somebody stopped it");
    let is_there = reply(&mut h, 25, TurnStatus::Complete).expect("a word");
    assert!(is_there.starts_with("The answer in \u{201c}") && is_there.ends_with("\u{201d} is there."), "{is_there}");
    assert!(is_there.contains(title.chars().take(30).collect::<String>().trim_end()), "{is_there}");
    pass(&mut h, 9);
    assert_eq!(told(&mut h), None);
    assert!(reply(&mut h, 25, TurnStatus::Failed).is_some_and(|t| t.ends_with("could not be finished.")));
    pass(&mut h, 9);

    h.with(&ws, |ws, window, cx| ws.open(Screen::Dialogue { id: Some(dialogue) }, window, cx));
    h.render();
    assert_eq!(reply(&mut h, 25, TurnStatus::Complete), None, "it is in front");
}
