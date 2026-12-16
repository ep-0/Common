//! FakeCore dialogues: scripted streaming at `tokens_per_s`, Busy while streaming, stop, regenerate, edit, continue,
//! controls, listing, critique.

mod common;

use std::time::{Duration, Instant};

use cb_api::fake;
use cb_types::{
    Challenge, CoreEvent, CritiqueIssue, DialogueControl, DialogueEvent, DialogueId, DialogueMode,
    DialogueQuery, LengthHint, Seed, StartDialogue, TurnId, TurnOptions, TurnRole, TurnStatus,
};
use common::{collect, empty_script, err, get, start_empty, until, wait_for};

const LONG: Duration = Duration::from_secs(10);

fn start(mode: DialogueMode, first: Option<&str>) -> StartDialogue {
    StartDialogue {
        mode,
        seed: Seed::Text("Attention is a habit".into()),
        title: None,
        first_message: first.map(str::to_owned),
        challenge: Challenge::Firm,
        use_book: true,
        think_deeper: false,
    }
}

fn finished(
    events: &cb_api::StreamHandle<CoreEvent>,
    dialogue: DialogueId,
    turn: TurnId,
) -> Option<TurnStatus> {
    match wait_for(
        events,
        LONG,
        |e| matches!(e, CoreEvent::Dialogue(DialogueEvent::TurnFinished { dialogue: d, turn: t, .. }) if *d == dialogue && *t == turn),
    ) {
        Some(CoreEvent::Dialogue(DialogueEvent::TurnFinished { status, .. })) => Some(status),
        _ => None,
    }
}

#[test]
fn replies_stream_word_by_word_and_finish_complete() {
    let api = start_empty();
    let events = api.subscribe();
    let view = get(api.start_dialogue(start(DialogueMode::Socratic, None)));
    assert_eq!(view.title, "Attention is a habit");
    assert_eq!(view.state.phase.as_deref(), Some("Elicit"));
    let opener = view.turns.last().expect("the opener");
    assert_eq!(
        (opener.role, opener.status),
        (TurnRole::Assistant, TurnStatus::Streaming)
    );
    let id = view.id;
    let seen = collect(&events, Duration::from_millis(100));
    assert!(seen.iter().any(|e| matches!(e, CoreEvent::Dialogue(DialogueEvent::TurnStarted { turn, model, .. }) if *turn == opener.id && model == "qwen3.5:9b")));
    assert_eq!(finished(&events, id, opener.id), Some(TurnStatus::Complete));
    let done = get(api.dialogue(id));
    let turn = done.turns.iter().find(|t| t.id == opener.id).expect("turn");
    assert!(turn.content.contains("Attention") || turn.content.contains("attention"));
    assert!(turn.metrics.as_ref().is_some_and(|m| m.output_tokens > 0));

    // Deltas concatenate to the final text.
    let t = get(api.send_turn(
        id,
        "Habits are trained attention.".into(),
        TurnOptions::default(),
    ));
    let mut text = String::new();
    let deadline = Instant::now() + LONG;
    loop {
        assert!(Instant::now() < deadline, "no TurnFinished");
        match events.try_next() {
            Some(CoreEvent::Dialogue(DialogueEvent::Delta { turn, content, .. })) if turn == t => {
                text.push_str(&content)
            }
            Some(CoreEvent::Dialogue(DialogueEvent::TurnFinished { turn, status, .. }))
                if turn == t =>
            {
                assert_eq!(status, TurnStatus::Complete);
                break;
            }
            Some(_) => {}
            None => std::thread::sleep(Duration::from_millis(5)),
        }
    }
    let after = get(api.dialogue(id));
    assert_eq!(
        after
            .turns
            .iter()
            .find(|x| x.id == t)
            .map(|x| x.content.clone()),
        Some(text)
    );
    assert_eq!(after.state.turn, 1);
}

#[test]
fn streaming_speed_follows_tokens_per_s() {
    let mut fast = empty_script();
    fast.tokens_per_s = 0.0;
    let api = fake::start(fast);
    let view = get(api.start_dialogue(start(DialogueMode::Open, None)));
    let began = Instant::now();
    until("an instant reply", LONG, || {
        get(api.dialogue(view.id))
            .turns
            .iter()
            .all(|t| t.status == TurnStatus::Complete)
            .then_some(())
    });
    assert!(
        began.elapsed() < Duration::from_millis(500),
        "tokens_per_s 0 delivers at once"
    );

    let mut slow = empty_script();
    slow.tokens_per_s = 20.0;
    let api = fake::start(slow);
    let began = Instant::now();
    let view = get(api.start_dialogue(start(DialogueMode::Open, None)));
    std::thread::sleep(Duration::from_millis(300));
    let partial = get(api.dialogue(view.id));
    let allowed = (began.elapsed().as_secs_f32() * 20.0).ceil() as usize + 2;
    let words = partial
        .turns
        .last()
        .expect("turn")
        .content
        .split_whitespace()
        .count();
    assert!(
        words <= allowed,
        "never faster than 20 tok/s: {words} words, at most {allowed}"
    );
    until("the slow reply", LONG, || {
        get(api.dialogue(view.id))
            .turns
            .iter()
            .all(|t| t.status == TurnStatus::Complete)
            .then_some(())
    });
    let total = get(api.dialogue(view.id))
        .turns
        .last()
        .expect("turn")
        .content
        .split_whitespace()
        .count();
    let floor = Duration::from_secs_f32(total.saturating_sub(2) as f32 / 20.0);
    assert!(
        total > 6 && began.elapsed() >= floor,
        "{total} words in {:?}",
        began.elapsed()
    );
}

#[test]
fn busy_while_streaming_then_stop_regenerate_edit_continue() {
    let api = start_empty();
    let events = api.subscribe();
    let view = get(api.start_dialogue(start(
        DialogueMode::Steelman,
        Some("Note apps make people collect instead of think."),
    )));
    let id = view.id;
    assert_eq!(
        view.turns.len(),
        2,
        "the first message and the streaming reply"
    );
    let user_turn = view.turns[0].id;
    let reply = view.turns[1].id;
    for e in [
        err(api.send_turn(id, "more".into(), TurnOptions::default())),
        err(api.regenerate(id, TurnOptions::default())),
        err(api.edit_and_resend(id, user_turn, "edited".into(), TurnOptions::default())),
        err(api.continue_reply(id)),
    ] {
        assert!(e.is_busy(), "{e}");
    }
    assert!(get(api.system_status()).dialogue_active);
    get(api.stop_turn(id));
    assert_eq!(finished(&events, id, reply), Some(TurnStatus::Cancelled));
    get(api.stop_turn(id));
    assert!(!get(api.system_status()).dialogue_active);

    let regen = get(api.regenerate(
        id,
        TurnOptions {
            length: LengthHint::Shorter,
            ..TurnOptions::default()
        },
    ));
    assert_eq!(finished(&events, id, regen), Some(TurnStatus::Complete));
    let v = get(api.dialogue(id));
    assert_eq!(
        v.turns.iter().find(|t| t.id == reply).map(|t| t.status),
        Some(TurnStatus::Superseded)
    );

    let continued = get(api.continue_reply(id));
    assert_eq!(continued, regen, "continue extends the last reply");
    assert_eq!(finished(&events, id, continued), Some(TurnStatus::Complete));
    let longer = get(api.dialogue(id))
        .turns
        .iter()
        .find(|t| t.id == regen)
        .map(|t| t.content.clone())
        .expect("turn");
    assert!(longer.contains("One more thought"));

    let edited = get(api.edit_and_resend(
        id,
        user_turn,
        "Note apps can help thinking, too.".into(),
        TurnOptions::default(),
    ));
    assert_eq!(finished(&events, id, edited), Some(TurnStatus::Complete));
    let v = get(api.dialogue(id));
    let live: Vec<_> = v
        .turns
        .iter()
        .filter(|t| t.status != TurnStatus::Superseded)
        .collect();
    assert_eq!(live.len(), 2, "the edited exchange replaces the old one");
    assert_eq!(live[0].content, "Note apps can help thinking, too.");
    assert!(
        err(api.edit_and_resend(id, edited, "x".into(), TurnOptions::default()))
            .title
            .contains("Not found"),
        "only user turns can be edited"
    );
    assert!(
        err(api.send_turn(id, "  ".into(), TurnOptions::default()))
            .title
            .contains("Not sent")
    );
}

#[test]
fn controls_listing_and_archive() {
    let mut script = fake::sample_script();
    script.latency = Duration::ZERO;
    let api = fake::start(script);
    let all = |include_archived| {
        get(api.list_dialogues(DialogueQuery {
            text: None,
            include_archived,
            offset: 0,
            limit: 0,
        }))
    };
    assert_eq!(all(false).total, 2, "the sample's two dialogues");
    let view = get(api.start_dialogue(start(DialogueMode::Toulmin, None)));
    get(api.stop_turn(view.id));
    let id = view.id;
    get(api.dialogue_control(id, DialogueControl::NextPhase));
    assert_eq!(
        get(api.dialogue(id)).state.phase.as_deref(),
        Some("Grounds")
    );
    get(api.dialogue_control(id, DialogueControl::SetChallenge(Challenge::Relentless)));
    get(api.dialogue_control(id, DialogueControl::SetUseBook(false)));
    get(api.dialogue_control(id, DialogueControl::SwitchMode(DialogueMode::FiveWhys)));
    let v = get(api.dialogue(id));
    assert_eq!(
        (v.mode, v.state.challenge, v.state.use_book),
        (DialogueMode::FiveWhys, Challenge::Relentless, false)
    );
    assert_eq!(v.state.phase.as_deref(), Some("Why 1"));
    get(api.dialogue_control(id, DialogueControl::Rename("Why habits".into())));
    assert!(
        err(api.dialogue_control(id, DialogueControl::Rename(" ".into())))
            .title
            .contains("Not renamed")
    );
    let found = get(api.list_dialogues(DialogueQuery {
        text: Some("why HABITS".into()),
        include_archived: false,
        offset: 0,
        limit: 10,
    }));
    assert_eq!(
        found.items.iter().map(|d| d.id).collect::<Vec<_>>(),
        vec![id]
    );
    assert_eq!(found.items[0].title, "Why habits");
    get(api.dialogue_control(id, DialogueControl::Archive(true)));
    assert_eq!(all(false).total, 2);
    assert_eq!(all(true).total, 3);
    assert!(
        err(api.send_turn(id, "hello".into(), TurnOptions::default()))
            .title
            .contains("Archived")
    );
    let page = get(api.list_dialogues(DialogueQuery {
        text: None,
        include_archived: true,
        offset: 1,
        limit: 1,
    }));
    assert_eq!((page.items.len(), page.total, page.offset), (1, 3, 1));
    assert!(
        err(api.dialogue(DialogueId::new()))
            .title
            .contains("Not found")
    );
}

#[test]
fn critique_ranges_point_into_the_document() {
    let api = start_empty();
    let passage =
        "Habits are cheap attention. This sentence is really very hedged, perhaps. A fine one.";
    let comments = get(api.critique_passage(passage.into(), 1_000, None));
    assert!(comments.len() >= 2);
    for c in &comments {
        assert_eq!(&passage[c.range.0 - 1_000..c.range.1 - 1_000], c.quote);
    }
    let focused = get(api.critique_passage(passage.into(), 0, Some(CritiqueIssue::Style)));
    assert!(focused.iter().all(|c| c.issue == CritiqueIssue::Style));
    // An offset the ranges cannot be added to is bad input, not an internal error, and the core keeps working.
    let e = err(api.critique_passage(
        "One sentence here. Another one.".into(),
        usize::MAX - 3,
        None,
    ));
    assert_eq!(e.title, "Not checked");
    assert!(!get(api.critique_passage(passage.into(), 0, None)).is_empty());
    let _ = get(api.settings());
}
