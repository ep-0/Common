//! FakeCore dialogues: scripted streaming at `tokens_per_s`, Busy while streaming, stop, regenerate, edit, continue,
//! controls, listing, critique.

mod common;

use std::time::{Duration, Instant};

use cb_api::fake;
use cb_types::{
    Challenge, CoreEvent, CritiqueIssue, Depth, DialogueControl, DialogueEvent, DialogueId, DialogueMode,
    DialogueQuery, DialogueView, JobId, LengthHint, Seed, StartDialogue, TurnId, TurnOptions, TurnRole,
    TurnStatus, WorkStep, Working,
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
        depth: None,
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

fn at(depth: Depth) -> TurnOptions {
    TurnOptions { depth: Some(depth), ..TurnOptions::default() }
}

/// Where the reply was, step by step, until it ended.
fn steps(events: &cb_api::StreamHandle<CoreEvent>, turn: TurnId) -> (Vec<Working>, TurnStatus) {
    let seen = std::cell::RefCell::new(Vec::new());
    let ended = wait_for(events, LONG, |e| match e {
        CoreEvent::Dialogue(DialogueEvent::Working { turn: t, now, .. }) if *t == turn => {
            seen.borrow_mut().push(*now);
            false
        }
        CoreEvent::Dialogue(DialogueEvent::TurnFinished { turn: t, .. }) => *t == turn,
        _ => false,
    });
    let Some(CoreEvent::Dialogue(DialogueEvent::TurnFinished { status, .. })) = ended else {
        panic!("it never ended: {seen:?}");
    };
    (seen.into_inner(), status)
}

fn names(seen: &[Working]) -> Vec<WorkStep> {
    let mut names: Vec<_> = seen.iter().map(|w| w.step).collect();
    names.dedup();
    names
}

fn live(v: &DialogueView) -> Vec<&cb_types::Turn> {
    v.turns.iter().filter(|t| t.status != TurnStatus::Superseded).collect()
}

/// A dialogue with a whole reply to `said`.
fn answered(api: &std::sync::Arc<dyn cb_api::CoreApi>, said: &str) -> DialogueId {
    let id = get(api.start_dialogue(start(DialogueMode::Open, Some(said)))).id;
    until("a reply", LONG, || get(api.dialogue(id)).writing.is_none().then_some(()));
    id
}

#[test]
fn a_reply_goes_through_the_steps_of_its_depth() {
    use WorkStep::{Loading, OtherLine, Rewriting, Testing, Thinking, WaitingForOther, Writing};
    let mut script = empty_script();
    script.tokens_per_s = 300.0;
    let api = fake::start(script);
    let id = answered(&api, "Is a heap a thing?");
    let events = api.subscribe();
    for (depth, want) in [
        (Depth::RightAway, vec![Writing]),
        (Depth::ThinkFirst, vec![Thinking, Writing]),
        (Depth::ThinkTwice, vec![Thinking, Writing, Testing, Rewriting]),
        (Depth::TakeYourTime, vec![OtherLine, Thinking, Writing, Testing, Rewriting]),
    ] {
        let t = get(api.send_turn(id, "And a pile?".into(), at(depth)));
        let (seen, status) = steps(&events, t);
        assert_eq!((names(&seen), status), (want, TurnStatus::Complete));
        assert!(seen.is_sorted_by_key(|w| (w.signs, w.elapsed_ms)), "{seen:?}");
        let usual = get(api.expected_times()).into_iter().find(|(d, _)| *d == depth).map(|(_, ms)| ms);
        assert!(seen.iter().all(|w| w.expected_ms == usual));
        assert_eq!(seen[0].can_hurry, depth > Depth::RightAway);
        let v = get(api.dialogue(id));
        let checked = v.turns.last().unwrap().content.contains("once it was checked");
        assert_eq!((checked, v.writing), (depth >= Depth::ThinkTwice, None));
    }
    let t = get(api.send_turn(id, "And a pile? [waits] [loads]".into(), at(Depth::RightAway)));
    let (seen, _) = steps(&events, t);
    assert_eq!(names(&seen), [WaitingForOther, Loading, Writing]);
    let last = seen.last().unwrap();
    assert!(last.elapsed_ms >= 4_000 && last.work_ms < 2_000, "waiting is not work: {last:?}");
}

#[test]
fn answer_now_and_stop() {
    let api = start_empty();
    let id = answered(&api, "Is a heap a thing?");
    let events = api.subscribe();
    let writing = || get(api.dialogue(id)).writing;
    let until_at = |step: WorkStep| until("the step", LONG, || writing().is_some_and(|w| w.step == step).then_some(()));

    // Nothing comes any more; then it is written without the rest of the thinking, and not tested.
    let t = get(api.send_turn(id, "And a pile? [stalls]".into(), at(Depth::ThinkTwice)));
    std::thread::sleep(Duration::from_millis(300));
    let w = writing().expect("still at it");
    assert!(w.step == WorkStep::Thinking && w.signs == 1 && w.quiet_ms > 100 && w.can_hurry, "{w:?}");
    get(api.hurry_turn(id));
    assert!(!writing().expect("still at it").can_hurry);
    let (seen, status) = steps(&events, t);
    assert_eq!((names(&seen), status), (vec![WorkStep::Thinking, WorkStep::Writing], TurnStatus::Complete));

    // With a whole draft that is the reply, hurried or stopped. Until then it is not told as one.
    for hurry in [true, false] {
        let t = get(api.send_turn(id, "And a pile?".into(), at(Depth::ThinkTwice)));
        until_at(WorkStep::Testing);
        assert_eq!(live(&get(api.dialogue(id))).last().unwrap().status, TurnStatus::Streaming);
        get(if hurry { api.hurry_turn(id) } else { api.stop_turn(id) });
        let v = get(api.dialogue(id));
        let last = v.turns.last().unwrap();
        assert_eq!((last.id, last.status), (t, TurnStatus::Complete));
        assert!(!last.content.contains("once it was checked") && !last.content.is_empty());
    }
    get(api.hurry_turn(id));
}

#[test]
fn answering_again_keeps_the_old_reply_until_there_is_a_new_one() {
    let api = start_empty();
    let id = answered(&api, "Is a heap a thing? [fails again]");
    let old = live(&get(api.dialogue(id)))[1].clone();
    let events = api.subscribe();

    // Stopped early: the old one stays. Meanwhile only the new one is seen.
    let t = get(api.regenerate(id, at(Depth::ThinkFirst)));
    assert_eq!(live(&get(api.dialogue(id))).iter().map(|t| t.id).collect::<Vec<_>>()[1..], [t]);
    get(api.stop_turn(id));
    assert_eq!(finished(&events, id, t), Some(TurnStatus::Cancelled));
    assert_eq!(live(&get(api.dialogue(id)))[1..], [&old]);

    // So it does when the new one breaks off.
    let t = get(api.regenerate(id, at(Depth::RightAway)));
    assert_eq!(finished(&events, id, t), Some(TurnStatus::Failed));
    let v = get(api.dialogue(id));
    assert_eq!(v.turns.last(), Some(&old));

    // A whole new one takes its place.
    let id = answered(&api, "Is a heap a thing?");
    let t = get(api.regenerate(id, at(Depth::ThinkTwice)));
    until("a draft", LONG, || get(api.dialogue(id)).writing.is_some_and(|w| w.step == WorkStep::Testing).then_some(()));
    get(api.stop_turn(id));
    let v = get(api.dialogue(id));
    assert_eq!(live(&v)[1..].iter().map(|t| (t.id, t.status)).collect::<Vec<_>>(), [(t, TurnStatus::Complete)]);
}

#[test]
fn other_work_tells_where_it_is() {
    let mut script = empty_script();
    script.latency = Duration::from_millis(80);
    let api = fake::start(script);
    let id = answered(&api, "A heap is its grains.");
    let events = api.subscribe();
    for harvest in [true, false] {
        let job = JobId::new();
        if harvest {
            get(api.harvest(id, job));
        } else {
            get(api.critique_passage("A heap is its grains, and nothing else.".into(), 0, None, job));
        }
        let mut signs = Vec::new();
        while let Some(e) = events.try_next() {
            if let CoreEvent::Working { job: j, now } = e {
                assert_eq!(j, job);
                signs.push(now.signs);
            }
        }
        assert_eq!(signs, [0, 1, 2, 3]);
    }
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
    let comments = get(api.critique_passage(passage.into(), 1_000, None, cb_types::JobId::new()));
    assert!(comments.len() >= 2);
    for c in &comments {
        assert_eq!(&passage[c.range.0 - 1_000..c.range.1 - 1_000], c.quote);
    }
    let focused = get(api.critique_passage(passage.into(), 0, Some(CritiqueIssue::Counterexample), cb_types::JobId::new()));
    assert!(focused.iter().all(|c| c.issue == CritiqueIssue::Counterexample));
    // An offset the ranges cannot be added to is bad input, not an internal error, and the core keeps working.
    let e = err(api.critique_passage(
        "One sentence here. Another one.".into(),
        usize::MAX - 3,
        None,
        cb_types::JobId::new(),
    ));
    assert_eq!(e.title, "Not checked");
    assert!(!get(api.critique_passage(passage.into(), 0, None, cb_types::JobId::new())).is_empty());
    let _ = get(api.settings());
}
