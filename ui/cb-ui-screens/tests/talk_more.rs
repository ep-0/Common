//! Copying from a dialogue, changing the last message, keeping what was worked out, and the critical reader.

mod common;

use cb_types::{DialogueId, EntryKind, EntryOrigin, TextAuthor, TurnRole, TurnStatus};
use cb_ui_kit::Screen;
use cb_ui_screens::{DialogueScreen, EssayScreen};
use cb_ui_screens::dialogue::keep::Keep;
use common::*;
use gpui_kit::Entity;

fn type_in(h: &mut H, d: &Entity<DialogueScreen>, text: &str) {
    let composer = h.cx.update(|cx| d.read(cx).composer_focus(cx));
    h.with(d, |_, window, cx| window.focus(&composer, cx));
    h.render();
    type_text(h, text);
}

fn in_the_box(h: &mut H, d: &Entity<DialogueScreen>) -> String {
    h.cx.update(|cx| d.read(cx).composer.read(cx).value().to_string())
}

/// What the page shows: who said it, and what.
fn on_the_page(h: &mut H, d: &Entity<DialogueScreen>) -> Vec<(TurnRole, String)> {
    h.cx.update(|cx| {
        let v = d.read(cx).view.clone().expect("a dialogue");
        let live = v.turns.into_iter().filter(|t| t.status != TurnStatus::Superseded && !t.content.is_empty());
        live.map(|t| (t.role, t.content)).collect()
    })
}

/// Says `text` and waits for the reply.
fn say(h: &mut H, d: &Entity<DialogueScreen>, text: &str) {
    type_in(h, d, text);
    h.press("ctrl-enter");
    answered(h, d);
}

fn answered(h: &mut H, d: &Entity<DialogueScreen>) {
    let d = d.clone();
    h.settle("the reply", move |cx| {
        let s = d.read(cx);
        !s.is_busy() && s.view.as_ref().is_some_and(|v| v.turns.last().is_some_and(|t| t.role == TurnRole::Assistant))
    });
}

fn dialogue_about(first: &str) -> (H, Entity<DialogueScreen>, DialogueId) {
    let mut h = open(Screen::Dialogue { id: None });
    let d = h.active::<DialogueScreen>();
    say(&mut h, &d, first);
    let id = h.cx.update(|cx| d.read(cx).view.as_ref().expect("a dialogue").id);
    (h, d, id)
}

#[test]
fn a_whole_dialogue_is_copied_as_text() {
    let (mut h, d, _) = dialogue_about("Is a hole a thing?");
    h.with(&d, |d, window, cx| d.copy_dialogue(window, cx));
    let copied = h.cx.read_from_clipboard().and_then(|c| c.text()).expect("something was copied");
    let reply = on_the_page(&mut h, &d)[1].1.clone();
    assert_eq!(copied, format!("You: Is a hole a thing?\n\nAI: {}", reply.trim()));
}

#[test]
fn the_last_message_is_changed_in_the_box() {
    let (mut h, d, id) = dialogue_about("Is a hole a thing?");
    say(&mut h, &d, "It has a shape.");
    let before = on_the_page(&mut h, &d);
    assert_eq!(before.len(), 4);

    // Escape leaves everything as it was, also what was being written.
    type_in(&mut h, &d, "And a size");
    h.with(&d, |d, window, cx| d.change_last(window, cx));
    assert_eq!(in_the_box(&mut h, &d), "It has a shape.");
    type_text(&mut h, " Or not.");
    h.press("escape");
    assert_eq!(in_the_box(&mut h, &d), "And a size");
    assert_eq!(on_the_page(&mut h, &d), before);

    // Sent, it takes the place of the old one and its reply. What was being written comes back.
    h.with(&d, |d, window, cx| d.change_last(window, cx));
    type_text(&mut h, " Or not.");
    h.press("ctrl-enter");
    answered(&mut h, &d);
    let now = on_the_page(&mut h, &d);
    assert_eq!(now.len(), 4);
    assert_eq!(now[2].1, "It has a shape. Or not.");
    assert_eq!(in_the_box(&mut h, &d), "And a size");
    let kept = futures_block(h.core.dialogue(id)).turns;
    assert!(kept.iter().any(|t| t.status == TurnStatus::Superseded && t.content == "It has a shape."));
}

#[test]
fn up_in_an_empty_box_takes_the_last_message_back() {
    let (mut h, d, _) = dialogue_about("Is a hole a thing?");
    type_in(&mut h, &d, "It");
    h.press("up");
    assert_eq!(in_the_box(&mut h, &d), "It", "nothing that is being written is replaced");
    h.press("backspace");
    h.press("backspace");
    h.press("up");
    assert_eq!(in_the_box(&mut h, &d), "Is a hole a thing?");
}

fn keep_dialog(h: &mut H, d: &Entity<DialogueScreen>) -> Entity<Keep> {
    h.with(d, |d, window, cx| d.keep_worked_out(window, cx));
    h.cx.run_until_parked();
    let ws = h.ws.clone();
    h.cx.update(|cx| ws.read(cx).overlay_view().expect("a dialog").clone().downcast::<Keep>().ok().expect("the points"))
}

#[test]
fn only_what_is_ticked_is_kept_and_a_changed_point_is_the_writers_own() {
    let (mut h, d, id) = dialogue_about("Is a hole a thing?");
    let keep = keep_dialog(&mut h, &d);
    h.cx.update(|cx| assert_eq!(keep.read(cx).nothing.as_deref(), Some("There is nothing to keep yet.")));
    h.close_overlay();

    say(&mut h, &d, "A hole depends on its host.");
    let notes = |h: &mut H| futures_block(h.core.query_entries(cb_types::EntryQuery::default())).total;
    let before = notes(&mut h);
    let keep = keep_dialog(&mut h, &d);
    let k = keep.clone();
    h.settle("the points", move |cx| !k.read(cx).points.is_empty());
    assert_eq!(notes(&mut h), before, "nothing is kept by itself");
    let (own, ai, open) = h.cx.update(|cx| {
        let points = &keep.read(cx).points;
        assert!(points.iter().all(|p| !p.ticked));
        let own = points.iter().position(|p| p.is_own(cx)).expect("what the writer said");
        let ai = points.iter().position(|p| !p.is_own(cx)).expect("what the AI worded");
        (own, ai, points.len() - 1)
    });
    let changed = h.cx.update(|cx| keep.read(cx).points[ai].text.clone());
    h.with(&changed, |t, window, cx| window.focus(&gpui_kit::Focusable::focus_handle(t, cx), cx));
    type_text(&mut h, "Mine ");
    h.cx.update(|cx| assert!(keep.read(cx).points[ai].ticked && keep.read(cx).points[ai].is_own(cx)));

    // Closed by mistake, it comes back as it was.
    h.close_overlay();
    let again = keep_dialog(&mut h, &d);
    assert_eq!(again, keep);

    h.with(&keep, |k, _, cx| {
        k.tick(own, true, cx);
        k.tick(open, true, cx);
    });
    h.with(&keep, |k, window, cx| k.keep(window, cx));
    let ws = h.ws.clone();
    h.settle("kept", |cx| !ws.read(cx).has_overlay());
    assert_eq!(notes(&mut h), before + 3);
    let page = futures_block(h.core.query_entries(cb_types::EntryQuery::default()));
    let mut kept = Vec::new();
    for e in page.items {
        let detail = futures_block(h.core.entry_detail(e.id)).expect("the note");
        if matches!(detail.origin, EntryOrigin::Dialogue { dialogue, .. } if dialogue == id) {
            kept.push((detail.originals[0].text.clone(), detail.originals[0].author.clone(), e.kind));
        }
    }
    let by = |text: &str| kept.iter().find(|k| k.0.contains(text)).unwrap_or_else(|| panic!("{text}: {kept:?}"));
    assert_eq!(by("A hole depends on its host.").1, TextAuthor::User);
    assert_eq!(by("Mine").1, TextAuthor::User);
    assert!(kept.iter().any(|k| k.2 == EntryKind::Question && matches!(k.1, TextAuthor::Model { .. })), "{kept:?}");
}

const DRAFT: &str = "# On holes\n\nA hole is never a thing in its own right, whatever we say about cheese. It is where \
something else is not, and so it depends on that thing.\n\n## What a host is\n\nEverything that has a hole is its host. \
A host can exist without the hole, but no hole can exist without a host. So holes are the poorer things.\n";

fn critic_of(h: &mut H, essay: &Entity<EssayScreen>, whole: bool) -> Entity<cb_ui_screens::essay::critic::Critic> {
    let critic = h.cx.update(|cx| essay.read(cx).critic.clone());
    h.with(&critic, |c, _, cx| c.read(whole, cx));
    let c = critic.clone();
    h.settle("the critical reading", move |cx| !c.read(cx).is_reading());
    critic
}

#[test]
fn a_critical_reader_asks_about_passages_and_leaves_the_text_alone() {
    let mut h = open(Screen::Essay { doc: None });
    let (essay, editor) = essay_with_text(&mut h);
    h.with(&editor, |v, window, cx| v.load_markdown(DRAFT, window, cx));
    h.with(&essay, |e, _, cx| e.set_pane(cb_ui_screens::essay::Pane::Discuss, cx));
    let before = h.cx.update(|cx| editor.read(cx).markdown());
    let critic = critic_of(&mut h, &essay, true);
    let points = h.cx.update(|cx| critic.read(cx).points.iter().map(|p| p.quote.clone()).collect::<Vec<_>>());
    assert!((2..=8).contains(&points.len()), "{points:?}");
    assert_eq!(h.cx.update(|cx| editor.read(cx).markdown()), before);

    // A click selects exactly the words, also after something was written above them.
    let last = points.len() - 1;
    h.with(&editor, |v, window, cx| {
        let top = v.editor.doc.blocks[1].id;
        v.go_to_block(top, window, cx);
        v.insert_at_caret("Let me begin. ", window, cx);
    });
    h.with(&critic, |c, window, cx| c.show(last, window, cx));
    assert_eq!(h.cx.update(|cx| editor.read(cx).editor.selected_text()), points[last]);

    // Once the words are gone, the question says so.
    type_text(&mut h, "x");
    h.cx.update(|cx| {
        let points = &critic.read(cx).points;
        assert!(!points[last].stands && points[0].stands);
    });
    h.with(&critic, |c, _, cx| c.dismiss(last, cx));

    let question = h.cx.update(|cx| critic.read(cx).points[0].question.clone());
    h.with(&critic, |c, window, cx| c.discuss(0, window, cx));
    let ws = h.ws.clone();
    h.settle("the dialogue", |cx| matches!(ws.read(cx).active_screen(), Some(Screen::Dialogue { id: Some(_) })));
    let d = h.active::<DialogueScreen>();
    let open = d.clone();
    h.settle("its first words", move |cx| open.read(cx).view.is_some());
    h.cx.update(|cx| {
        let v = d.read(cx).view.clone().expect("the dialogue");
        let said: Vec<_> = v.turns.iter().filter(|t| !t.content.is_empty()).collect();
        assert_eq!((said.len(), said[0].role), (1, TurnRole::Assistant));
        assert!(said[0].content.ends_with(&question) && said[0].content.contains(&points[0]), "{}", said[0].content);
        assert!(v.seed_text.contains(&points[0]));
    });
}
