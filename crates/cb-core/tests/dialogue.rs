//! Dialogues end to end against a fake Ollama: what is sent to the model, what is kept, and what the reader is told
//! when a reply goes wrong.

use std::time::{Duration, Instant};

use cb_api::CoreApi;
use cb_core::{CoreConfig, CoreHandle, KillSwitch, new_recovery_registry, start};
use cb_settings::AppDirs;
use cb_testkit::{FakeModel, FakeOllama, OllamaScript, ScriptedReply};
use cb_types::settings::SettingsEdit;
use cb_types::{
    Challenge, CoreEvent, Depth, DialogueControl, DialogueEvent, DialogueId, DialogueMode, DialogueQuery, DialogueView,
    Secrets, Seed, Settings, StartDialogue, TurnOptions, TurnRole, TurnStatus, WorkStep,
};
use futures::executor::block_on;

/// A running core in a temporary folder, talking to a scripted model.
struct Desk {
    core: CoreHandle,
    ollama: FakeOllama,
    _rt: tokio::runtime::Runtime,
    _tmp: tempfile::TempDir,
}

fn dirs(root: &std::path::Path) -> AppDirs {
    let data = root.join("data");
    AppDirs {
        config: root.join("config"),
        logs: data.join("logs"),
        recovery: data.join("recovery"),
        capture: data.join("capture"),
        backups: data.join("backups"),
        cache: data.join("cache"),
        default_library: root.join("library"),
        data,
    }
}

fn boot(root: &std::path::Path, url: String, change: impl FnOnce(&mut Settings)) -> CoreHandle {
    let dirs = dirs(root);
    let mut settings = cb_settings::recommended(&dirs);
    settings.models.allow_spawn = false;
    settings.models.ollama_url = Some(url);
    settings.models.embedding = None;
    settings.network.offline = true;
    change(&mut settings);
    let recovery = new_recovery_registry(&dirs);
    start(CoreConfig {
        dirs,
        settings,
        secrets: Secrets::default(),
        worker_threads: 2,
        kill: KillSwitch::new(),
        recovery,
        env_ollama_host: None,
    })
    .expect("core starts")
}

fn model(name: &str) -> FakeModel {
    FakeModel {
        name: name.into(),
        size: 1_000_000,
        capabilities: vec!["completion".into(), "thinking".into()],
        thinking_values: vec![],
    }
}

fn says(text: &str) -> ScriptedReply {
    ScriptedReply::Content(text.into())
}

impl Desk {
    fn new(replies: Vec<ScriptedReply>) -> Self {
        Self::with(replies, |_| {})
    }

    fn with(replies: Vec<ScriptedReply>, change: impl FnOnce(&mut Settings)) -> Self {
        let rt = tokio::runtime::Runtime::new().expect("rt");
        let ollama = rt.block_on(FakeOllama::start(OllamaScript {
            models: vec![model("qwen3.5:9b"), model("qwen3.5:4b")],
            replies: vec![(String::new(), replies)],
            ..OllamaScript::default()
        }));
        let tmp = tempfile::tempdir().expect("tempdir");
        let core = boot(tmp.path(), ollama.base_url(), change);
        Self {
            core,
            ollama,
            _rt: rt,
            _tmp: tmp,
        }
    }

    fn api(&self) -> std::sync::Arc<dyn CoreApi> {
        self.core.api()
    }

    fn say(&self, first: &str) -> DialogueId {
        self.say_with(first, None)
    }

    fn say_with(&self, first: &str, depth: Option<Depth>) -> DialogueId {
        block_on(self.api().start_dialogue(StartDialogue {
            mode: DialogueMode::Open,
            seed: Seed::None,
            title: None,
            first_message: Some(first.into()),
            challenge: Challenge::Gentle,
            use_book: false,
            depth,
        }))
        .expect("started")
        .id
    }

    /// The dialogue once nothing is being written in it.
    fn done(&self, id: DialogueId) -> DialogueView {
        let until = Instant::now() + Duration::from_secs(60);
        while Instant::now() < until {
            let v = block_on(self.api().dialogue(id)).expect("view");
            let writing = v.turns.iter().any(|t| t.status == TurnStatus::Streaming);
            assert!(!writing || v.writing.is_some());
            if !writing && v.writing.is_none() {
                return v;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("the reply never ended: {:?}", block_on(self.api().dialogue(id)).map(|v| v.writing));
    }

    /// The messages of every chat request, as (role, text), without the system message.
    fn asked(&self) -> Vec<Vec<(String, String)>> {
        let text = |m: &serde_json::Value, k: &str| m[k].as_str().unwrap_or_default().to_owned();
        self.ollama
            .requests()
            .into_iter()
            .filter(|r| r.path == "/api/chat" && r.body["messages"].as_array().is_some_and(|m| !m.is_empty()))
            .map(|r| {
                let all = r.body["messages"].as_array().cloned().unwrap_or_default();
                let all = all.iter().map(|m| (text(m, "role"), text(m, "content")));
                all.filter(|(role, _)| role != "system").collect()
            })
            .collect()
    }

    fn quit(self) {
        let _ = block_on(self.api().shutdown(Duration::from_secs(3)));
        self.core.release_runtime(Duration::from_secs(1));
    }
}

fn replies(v: &DialogueView) -> Vec<&str> {
    let of_ai = v.turns.iter().filter(|t| t.role == TurnRole::Assistant);
    of_ai.map(|t| t.content.as_str()).collect()
}

#[test]
fn the_model_is_shown_its_own_replies_and_no_one_elses_errors() {
    let desk = Desk::new(vec![says("A heap is its grains."), says("Then it is vague.")]);
    let id = desk.say("What is a heap?");
    desk.done(id);
    block_on(desk.api().send_turn(id, "And if one grain is gone?".into(), TurnOptions::default())).expect("sent");
    let v = desk.done(id);
    assert_eq!(replies(&v), ["A heap is its grains.", "Then it is vague."]);
    let asked = desk.asked();
    let second = asked.last().expect("a request");
    let roles: Vec<_> = second.iter().map(|(r, _)| r.as_str()).collect();
    assert_eq!(roles, ["user", "assistant", "user"], "the conversation as it was: {second:?}");
    assert_eq!(second[1].1, "A heap is its grains.");
    desk.quit();
}

#[test]
fn a_reply_at_the_length_limit_is_finished_in_the_same_turn() {
    let desk = Desk::new(vec![
        ScriptedReply::Length("A heap is a plura".into()),
        says("plurality of grains."),
        says("Next."),
    ]);
    let id = desk.say("What is a heap?");
    let v = desk.done(id);
    assert_eq!(replies(&v), ["A heap is a plurality of grains."]);
    assert_eq!((v.turns.len(), v.turns[1].status), (2, TurnStatus::Complete));
    block_on(desk.api().send_turn(id, "And a pile?".into(), TurnOptions::default())).expect("sent");
    desk.done(id);
    let asked = desk.asked();
    assert!(asked[1].iter().any(|(_, t)| t.contains("Continue exactly where you stopped")));
    let later = asked.last().expect("a request");
    assert!(!later.iter().any(|(_, t)| t.contains("Continue exactly")), "no odd instruction stays: {later:?}");
    assert_eq!(later.len(), 3);
    desk.quit();
}

/// The server answers with errors again and again: one reply, marked as failed, and the reason beside it.
#[test]
fn a_reply_that_fails_twice_says_so_beside_the_text_and_can_be_tried_again() {
    let fails = || ScriptedReply::MidStreamError("runner crashed".into());
    // The scheduler asks three times for each of the two tries.
    let mut script: Vec<_> = (0..6).map(|_| fails()).collect();
    script.push(says("It is vague."));
    let desk = Desk::new(script);
    let id = desk.say("What is a heap?");
    let v = desk.done(id);
    assert_eq!(v.turns.len(), 2);
    let t = &v.turns[1];
    assert_eq!(t.status, TurnStatus::Failed);
    let why = t.problem.as_deref().expect("a reason");
    assert!(why.contains("try again") || why.contains("Try again"), "{why}");
    assert!(!why.contains("crashed") && !t.content.contains("crashed"), "{t:?}");
    assert_eq!(desk.asked().len(), 6);

    let again = block_on(desk.api().regenerate(id, TurnOptions::default())).expect("again");
    let v = desk.done(id);
    assert_eq!(v.turns.len(), 2, "in the place of the failed one");
    assert_eq!((v.turns[1].id, v.turns[1].problem.clone()), (again, None));
    assert_eq!(replies(&v), ["It is vague."]);
    let asked = desk.asked();
    assert_eq!(asked.last(), asked.first(), "the same question, and nothing about the failure");
    desk.quit();
}

#[test]
fn stop_is_not_a_failure_and_the_rest_can_be_asked_for() {
    let slow = OllamaScript {
        models: vec![model("qwen3.5:9b"), model("qwen3.5:4b")],
        replies: vec![(String::new(), vec![says(&"grain ".repeat(200)), says("of sand.")])],
        tokens_per_s: 40.0,
        ..OllamaScript::default()
    };
    let rt = tokio::runtime::Runtime::new().expect("rt");
    let ollama = rt.block_on(FakeOllama::start(slow));
    let tmp = tempfile::tempdir().expect("tempdir");
    let core = boot(tmp.path(), ollama.base_url(), |_| {});
    let desk = Desk { core, ollama, _rt: rt, _tmp: tmp };
    let id = desk.say("What is a heap?");
    let turn = block_on(desk.api().dialogue(id)).expect("view").turns[1].id;
    // Until it has begun.
    let until = Instant::now() + Duration::from_secs(20);
    while block_on(desk.api().dialogue(id)).expect("view").turns[1].content.is_empty() {
        assert!(Instant::now() < until, "it never began");
        std::thread::sleep(Duration::from_millis(50));
    }
    let busy = block_on(desk.api().send_turn(id, "x".into(), TurnOptions::default())).expect_err("busy");
    assert!(busy.is_busy());
    block_on(desk.api().stop_turn(id)).expect("stop");
    let v = desk.done(id);
    assert_eq!((v.turns[1].status, v.turns[1].problem.clone()), (TurnStatus::Cancelled, None));
    assert!(v.turns[1].content.starts_with("grain grain"));
    assert_eq!(desk.asked().len(), 1, "a stopped reply is not asked for again");

    assert_eq!(block_on(desk.api().continue_reply(id)).expect("continue"), turn, "the same turn goes on");
    let v = desk.done(id);
    assert_eq!((v.turns.len(), v.turns[1].status), (2, TurnStatus::Complete));
    assert!(v.turns[1].content.starts_with("grain") && v.turns[1].content.ends_with("of sand."));
    desk.quit();
}

/// Closed in mid-reply: after a restart the turn is a cut-off one with a reason, never one still being written.
#[test]
fn what_was_said_by_now_is_no_draft_and_what_was_kept_is_not_offered_again() {
    use cb_types::{SessionState, TabState, Unsent};
    let found = serde_json::json!({
        "insights": [
            {"statement": "A hole depends on its host.", "kind": "claim", "turns": [1], "user_words": "A hole depends on its host."},
            {"statement": "Holes are no parts.", "kind": "claim", "turns": [2], "user_words": ""},
        ],
        "open_questions": [],
    })
    .to_string();
    let desk = Desk::new(vec![says("Does it?"), says(&found), says(&found)]);
    let id = desk.say("A hole depends on its host.");
    desk.done(id);

    let unsent = |dialogue, text: &str| Unsent { dialogue, text: text.into(), points: vec![] };
    // The last time it was written the first message was still in the box of a new dialogue.
    let session = SessionState {
        tabs: vec![TabState { kind: TabState::DIALOGUE.into(), target: String::new(), ..TabState::default() }],
        unsent: vec![
            unsent(Some(id), "A host does not depend on it."),
            unsent(None, "A hole depends on its host."),
            unsent(Some(DialogueId::new()), "Of a dialogue that cannot be read now."),
        ],
        ..SessionState::default()
    };
    block_on(desk.api().save_session(session.clone())).expect("kept");
    let back = block_on(desk.api().session()).expect("the session");
    assert_eq!(back.tabs, session.tabs);
    assert_eq!(back.unsent, [session.unsent[0].clone(), session.unsent[2].clone()]);

    let harvest = || block_on(desk.api().harvest(id, cb_types::JobId::new())).expect("points").insights;
    let points = harvest();
    assert_eq!(points.len(), 2, "{points:?}");
    block_on(desk.api().save_insights(id, points[..1].to_vec())).expect("kept");
    assert_eq!(harvest(), points[1..]);
    desk.quit();
}

#[test]
fn a_reply_cut_off_by_a_restart_is_not_written_for_ever() {
    let desk = Desk::new(vec![ScriptedReply::Delay(Duration::from_secs(60)), says("Too late.")]);
    let id = desk.say("What is a heap?");
    let v = block_on(desk.api().dialogue(id)).expect("view");
    assert_eq!(v.turns[1].status, TurnStatus::Streaming);
    let Desk { core, ollama, _rt, _tmp } = desk;
    // No orderly end: the runtime goes with the reply in it.
    core.release_runtime(Duration::from_millis(200));

    let core = boot(_tmp.path(), ollama.base_url(), |_| {});
    let v = block_on(core.api().dialogue(id)).expect("view");
    assert_eq!(v.writing, None);
    assert_ne!(v.turns[1].status, TurnStatus::Streaming);
    assert!(v.turns[1].problem.is_some());
    let _ = block_on(core.api().shutdown(Duration::from_secs(3)));
    core.release_runtime(Duration::from_secs(1));
}

impl Desk {
    fn begin(&self, mode: DialogueMode, seed: Seed) -> DialogueView {
        block_on(self.api().start_dialogue(StartDialogue {
            mode,
            seed,
            title: None,
            first_message: None,
            challenge: Challenge::Gentle,
            use_book: false,
            depth: None,
        }))
        .expect("started")
    }

    fn choose(&self, id: DialogueId, mode: DialogueMode) -> DialogueView {
        block_on(self.api().open_in_mode(id, mode, TurnOptions::default())).expect("chosen");
        self.done(id)
    }

    fn listed(&self) -> Vec<String> {
        let all = DialogueQuery { text: None, include_archived: true, offset: 0, limit: 50 };
        let page = block_on(self.api().list_dialogues(all)).expect("listed");
        page.items.into_iter().map(|d| d.title).collect()
    }
}

/// With nothing to go on the mode's ready-made line stands there at once. The model is not asked, and hears of the line
/// as its own words once the author answers.
#[test]
fn a_mode_begins_at_once_when_there_is_nothing_to_go_on() {
    let desk = Desk::new(vec![says("Why that one?")]);
    let v = desk.begin(DialogueMode::Socratic, Seed::None);
    let id = v.id;
    assert_eq!(v.writing, None, "there is nothing to wait for");
    assert_eq!(replies(&v), [DialogueMode::Socratic.opening_line()]);
    assert_eq!(v.turns.iter().filter(|t| t.role == TurnRole::User && !t.content.is_empty()).count(), 0);
    let v = desk.choose(id, DialogueMode::Steelman);
    assert_eq!((v.mode, replies(&v)), (DialogueMode::Steelman, vec![DialogueMode::Steelman.opening_line()]));
    assert!(desk.listed().is_empty(), "nothing was said in it yet");
    assert!(desk.asked().is_empty(), "the model was not needed");

    block_on(desk.api().send_turn(id, "Idealism, because of the stone.".into(), TurnOptions::default())).expect("sent");
    let v = desk.done(id);
    assert_eq!(v.title, "Idealism, because of the stone.");
    assert_eq!(desk.listed(), [v.title.clone()]);
    let asked = desk.asked();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0][1], ("assistant".into(), DialogueMode::Steelman.opening_line().into()));
    assert!(!asked[0].iter().any(|(_, t)| t.contains(DialogueMode::Socratic.opening_line())), "{:?}", asked[0]);
    assert!(asked[0][2].1.starts_with("Idealism, because of the stone.\n\n<guide>"), "{:?}", asked[0][2]);
    desk.quit();
}

#[test]
fn about_a_passage_the_model_writes_the_first_words() {
    let desk = Desk::new(vec![says("What does 'over and above' add?"), says("A heap that is nothing more...")]);
    let passage = "A heap is nothing over and above its grains.";
    let id = desk.begin(DialogueMode::Open, Seed::Text(passage.into())).id;
    assert!(desk.done(id).turns.is_empty() && desk.asked().is_empty(), "plain discussion waits for the author");
    let long = format!("{}\n\nAnd that is all.", "A heap is nothing over and above its grains. ".repeat(20));
    let shown = desk.begin(DialogueMode::Open, Seed::Text(long.clone())).seed_text;
    assert_eq!(shown, long, "a longer one is shown whole, in its paragraphs");
    let v = desk.choose(id, DialogueMode::Socratic);
    assert_eq!(replies(&v), ["What does 'over and above' add?"]);
    assert!(v.turns[0].content.is_empty() && v.turns[0].role == TurnRole::User, "what asked for it is not shown");
    let asked = desk.asked();
    assert_eq!(asked[0].len(), 1);
    assert!(asked[0][0].1.contains("You speak first"));

    // Another mode before the author has spoken: its first words take the place of the others, in the model's eyes too.
    let v = desk.choose(id, DialogueMode::DevilsAdvocate);
    assert_eq!(replies(&v), ["A heap that is nothing more..."]);
    let requests = desk.ollama.requests();
    let last = requests.iter().rfind(|r| r.path == "/api/chat").expect("a request");
    let system = last.body["messages"][0]["content"].as_str().expect("system");
    assert!(system.contains(passage) && system.contains("Devil's advocate") && !system.contains("Socratic"));
    assert_eq!(desk.asked()[1].len(), 1, "and nothing of the first try");
    desk.quit();
}

#[test]
fn a_mode_chosen_in_the_middle_takes_the_next_turn() {
    let desk = Desk::new(vec![says("Is it?"), says("Suppose no grain matters."), says("Yes.")]);
    let id = desk.say("A heap is its grains.");
    desk.done(id);
    let v = desk.choose(id, DialogueMode::DevilsAdvocate);
    assert_eq!(replies(&v), ["Is it?", "Suppose no grain matters."]);
    let asked = desk.asked();
    let guide = &asked[1].last().expect("a message").1;
    assert!(guide.contains("Mode switch: Mode: Devil's advocate.") && guide.contains("waits for you"), "{guide}");

    let v = desk.choose(id, DialogueMode::Open);
    assert_eq!((v.mode, v.turns.len(), desk.asked().len()), (DialogueMode::Open, 4, 2), "going back says nothing");
    block_on(desk.api().send_turn(id, "Fair.".into(), TurnOptions::default())).expect("sent");
    desk.done(id);
    let asked = desk.asked();
    let guide = &asked[2].last().expect("a message").1;
    assert!(guide.starts_with("Fair.") && guide.contains("Mode switch: Mode: Open discussion."), "{guide}");
    desk.quit();
}

/// Deleting keeps everything: the dialogue leaves the lists and the search, and comes back as it was.
#[test]
fn a_deleted_dialogue_comes_back_as_it_was() {
    let desk = Desk::new(vec![says("A heap is its grains.")]);
    let id = desk.say("What is a heap?");
    let before = desk.done(id);
    block_on(desk.api().dialogue_control(id, DialogueControl::Rename("On heaps".into()))).expect("renamed");
    let found = |desk: &Desk| block_on(desk.api().search_everything("grains".into(), 10)).expect("found").len();
    assert_eq!((desk.listed(), found(&desk)), (vec!["On heaps".to_string()], 1));

    block_on(desk.api().delete_dialogue(id)).expect("deleted");
    assert_eq!((desk.listed(), found(&desk)), (vec![], 0));
    let trash = block_on(desk.api().deleted_dialogues()).expect("trash");
    assert_eq!(trash.iter().map(|t| (t.dialogue.id, t.dialogue.title.as_str())).collect::<Vec<_>>(), [(id, "On heaps")]);
    assert!(block_on(desk.api().send_turn(id, "x".into(), TurnOptions::default())).is_err(), "nothing is added to it");

    block_on(desk.api().restore_dialogue(id)).expect("restored");
    assert_eq!((desk.listed(), found(&desk)), (vec!["On heaps".to_string()], 1));
    assert!(block_on(desk.api().deleted_dialogues()).expect("trash").is_empty());
    assert_eq!(desk.done(id).turns, before.turns);
    desk.quit();
}

/// Deleted in mid-reply: the reply stops, and what had come of it is kept.
#[test]
fn deleting_stops_the_reply() {
    let desk = Desk::new(vec![ScriptedReply::Delay(Duration::from_secs(60)), says("Too late.")]);
    let id = desk.say("What is a heap?");
    block_on(desk.api().delete_dialogue(id)).expect("deleted");
    let v = desk.done(id);
    assert_eq!((v.turns.len(), v.turns[1].status), (2, TurnStatus::Cancelled));
    desk.quit();
}

/// A better answer: thought about, then checked. Only the checked text is the reply, for the reader and for the model.
#[test]
fn thinking_twice_tests_the_draft_before_it_is_shown() {
    let twice = |s: &mut Settings| s.dialogue.depth = Depth::ThinkTwice;
    let script = ["A draft.", "A pile has no edge.", "A sharper answer.", "Next draft.", "It holds."];
    let desk = Desk::with(script.map(says).into(), twice);
    let events = desk.api().subscribe();
    let id = desk.say("What is a heap?");
    let v = desk.done(id);
    assert_eq!((v.turns.len(), replies(&v)), (2, vec!["A sharper answer."]));
    let sent: Vec<_> = desk.ollama.requests().into_iter().filter(|r| r.path == "/api/chat").collect();
    let chats: Vec<_> = sent.iter().filter(|r| r.body["messages"].as_array().is_some_and(|m| !m.is_empty())).collect();
    assert_eq!(chats.len(), 3);
    for (r, thinks) in chats.iter().zip([true, false, true]) {
        assert_eq!(r.body["think"], thinks);
        assert_eq!(r.body["options"]["num_predict"], if thinks { 4096 } else { 220 });
        assert_eq!(r.body["options"]["num_ctx"], chats[0].body["options"]["num_ctx"], "or the model is loaded again");
        assert_eq!(r.body["model"], "qwen3.5:9b");
    }
    let asked = desk.asked();
    assert_eq!(asked[2][1], ("assistant".into(), "A draft.".into()));
    assert!(asked[2][2].1.contains("A pile has no edge."));

    // Where it was is told in order, and nothing of the text.
    let (mut steps, mut begun) = (Vec::new(), 0);
    while let Some(e) = events.try_next() {
        match e {
            CoreEvent::Dialogue(DialogueEvent::Working { now, .. }) => steps.push(now.step),
            CoreEvent::Dialogue(DialogueEvent::TurnStarted { .. }) => begun += 1,
            CoreEvent::Dialogue(DialogueEvent::Delta { .. }) => panic!("a piece of the text"),
            _ => {}
        }
    }
    steps.retain(|s| !s.is_waiting());
    steps.dedup();
    assert_eq!(steps[steps.len() - 3..], [WorkStep::Writing, WorkStep::Testing, WorkStep::Rewriting], "{steps:?}");
    assert_eq!(begun, 1);
    // It is known now how long that takes, and only that.
    let times = block_on(desk.api().expected_times()).expect("times");
    assert!(times.iter().is_sorted_by_key(|(_, ms)| *ms) && times.len() == 4, "{times:?}");

    block_on(desk.api().send_turn(id, "And a pile?".into(), TurnOptions::default())).expect("sent");
    assert_eq!(replies(&desk.done(id)), ["A sharper answer.", "Next draft."], "nothing speaks against that one");
    let later = &desk.asked()[3];
    assert_eq!(later[1].1, "A sharper answer.");
    assert!(!later.iter().any(|(_, t)| t.contains("draft")), "nothing of the testing stays: {later:?}");
    desk.quit();
}

/// Three lines, the reply from the best one, the objection, the reply written again.
#[test]
fn taking_its_time_weighs_three_lines_first() {
    let lines = r#"{"replies": ["It is vague.", "It has no edge.", "It is a count."], "best": 2}"#;
    let desk = Desk::new([lines, "A draft.", "Nobody counts.", "A sharper answer."].map(says).into());
    let id = desk.say_with("What is a heap?", Some(Depth::TakeYourTime));
    assert_eq!(replies(&desk.done(id)), ["A sharper answer."]);
    let asked = desk.asked();
    assert_eq!(asked.len(), 4);
    assert!(asked[1][0].1.contains("It has no edge.") && !asked[1][0].1.contains("It is a count."));
    desk.quit();
}

/// With a deeper model it writes the reply, and goes when the next one does not need it. One that is not there is
/// done without.
#[test]
fn the_deeper_model_is_opened_for_the_replies_that_want_it() {
    let lines = r#"{"replies": ["It is vague.", "It has no edge.", "It is a count."], "best": 2}"#;
    let script = || [lines, "A draft.", "It holds.", "Plain."].map(says).to_vec();
    let deep = cb_types::ModelProfile::recommended_deep();
    for installed in [true, false] {
        let rt = tokio::runtime::Runtime::new().expect("rt");
        let mut models = vec![model("qwen3.5:9b"), model("qwen3.5:4b")];
        models.extend(installed.then(|| model(&deep.name)));
        let ollama = rt.block_on(FakeOllama::start(OllamaScript {
            models,
            replies: vec![(String::new(), script())],
            ..OllamaScript::default()
        }));
        let tmp = tempfile::tempdir().expect("tempdir");
        let core = boot(tmp.path(), ollama.base_url(), |s| s.models.deep = Some(deep.clone()));
        let desk = Desk { core, ollama, _rt: rt, _tmp: tmp };
        let id = desk.say_with("What is a heap?", Some(Depth::TakeYourTime));
        assert_eq!(replies(&desk.done(id)), ["A draft."]);
        block_on(desk.api().send_turn(id, "And a pile?".into(), TurnOptions::default())).expect("sent");
        assert_eq!(replies(&desk.done(id)), ["A draft.", "Plain."]);
        let requests = desk.ollama.requests();
        let asked = requests.iter().filter(|r| r.path == "/api/chat" && r.body["messages"].as_array().is_some_and(|m| !m.is_empty()));
        let by: Vec<_> = asked.map(|r| r.body["model"].as_str().unwrap_or_default()).collect();
        let takes_its_time = if installed { deep.name.as_str() } else { "qwen3.5:9b" };
        assert_eq!(by, [takes_its_time, takes_its_time, takes_its_time, "qwen3.5:9b"]);
        desk.quit();
    }
}

/// The model this PC can run has less room than the one in the settings: a long conversation is fitted to that.
#[test]
fn a_long_dialogue_fits_the_model_that_is_really_used() {
    let rt = tokio::runtime::Runtime::new().expect("rt");
    let ollama = rt.block_on(FakeOllama::start(OllamaScript {
        models: vec![model("qwen3.5:4b")],
        replies: vec![(String::new(), vec![says("One."), says("Two."), says("Three."), says("Four.")])],
        ..OllamaScript::default()
    }));
    let tmp = tempfile::tempdir().expect("tempdir");
    let core = boot(tmp.path(), ollama.base_url(), |_| {});
    let desk = Desk { core, ollama, _rt: rt, _tmp: tmp };
    let id = desk.say("What is a heap?");
    let v = desk.done(id);
    let room = v.context.num_ctx;
    let set = cb_settings::recommended(&dirs(desk._tmp.path())).models.primary.num_ctx;
    assert!(room < set, "the context that is shown is the real one: {room}");
    for depth in [Depth::RightAway, Depth::RightAway, Depth::ThinkFirst] {
        let long = "A heap is nothing over and above its grains. ".repeat(260);
        let o = TurnOptions { depth: Some(depth), ..TurnOptions::default() };
        block_on(desk.api().send_turn(id, long, o)).expect("sent");
        let v = desk.done(id);
        let last = v.turns.last().expect("a reply");
        assert_eq!((last.status, last.problem.as_deref()), (TurnStatus::Complete, None));
    }
    for r in desk.ollama.requests().iter().filter(|r| r.path == "/api/chat") {
        assert_eq!(r.body["options"]["num_ctx"], room);
        let chars: usize = r.body["messages"].as_array().into_iter().flatten().map(|m| m["content"].to_string().len()).sum();
        assert!(chars < room as usize * 4, "{chars} characters");
    }
    desk.quit();
}

/// Answered again: whatever happens before there is a whole new reply, the old one is still there.
#[test]
fn the_old_reply_stays_until_there_is_a_new_one() {
    let mut script = vec![says("The old one.")];
    script.extend((0..6).map(|_| ScriptedReply::MidStreamError("runner crashed".into())));
    script.extend([ScriptedReply::Delay(Duration::from_secs(60)), says("Too late.")]);
    let desk = Desk::new(script);
    let id = desk.say("What is a heap?");
    let old = desk.done(id).turns[1].clone();
    let events = desk.api().subscribe();

    let new = block_on(desk.api().regenerate(id, TurnOptions::default())).expect("again");
    let v = block_on(desk.api().dialogue(id)).expect("view");
    assert_eq!((v.turns.len(), v.turns[1].id), (2, new), "the new one stands in its place meanwhile");
    assert_eq!(desk.done(id).turns[1], old);
    let told = std::iter::from_fn(|| events.try_next()).find_map(|e| match e {
        CoreEvent::Dialogue(DialogueEvent::TurnFinished { turn, status, .. }) => Some((turn, status)),
        _ => None,
    });
    assert_eq!(told, Some((new, TurnStatus::Failed)), "and it is said what became of it");

    // Closed while the model is at it: the runtime goes with the reply in it.
    let before = desk.asked().len();
    block_on(desk.api().regenerate(id, TurnOptions::default())).expect("again");
    let until = Instant::now() + Duration::from_secs(20);
    while desk.asked().len() == before {
        assert!(Instant::now() < until, "the model was never asked");
        std::thread::sleep(Duration::from_millis(20));
    }
    let Desk { core, ollama, _rt, _tmp } = desk;
    core.release_runtime(Duration::from_millis(200));
    // The model it left loaded counts as somebody else's now; it may be unloaded.
    let core = boot(_tmp.path(), ollama.base_url(), |s| s.models.allow_evict_foreign = Some(true));
    let desk = Desk { core, ollama, _rt, _tmp };
    let v = desk.done(id);
    assert_eq!(v.turns[1..], [old.clone()]);

    block_on(desk.api().regenerate(id, TurnOptions::default())).expect("again");
    let v = desk.done(id);
    assert_eq!((v.turns.len(), replies(&v)), (2, vec!["Too late."]));
    desk.quit();
}

/// "Answer now" while it thinks: the thinking ends, and the reply is written from the notes.
#[test]
fn answer_now_ends_the_thinking() {
    let thinks = ScriptedReply::WithThinking {
        thinking: "grain ".repeat(400),
        content: "Never read.".into(),
    };
    let slow = OllamaScript {
        models: vec![model("qwen3.5:9b"), model("qwen3.5:4b")],
        replies: vec![(String::new(), vec![thinks, says("A heap is its grains.")])],
        tokens_per_s: 40.0,
        ..OllamaScript::default()
    };
    let rt = tokio::runtime::Runtime::new().expect("rt");
    let ollama = rt.block_on(FakeOllama::start(slow));
    let tmp = tempfile::tempdir().expect("tempdir");
    let core = boot(tmp.path(), ollama.base_url(), |_| {});
    let desk = Desk { core, ollama, _rt: rt, _tmp: tmp };
    let id = desk.say_with("What is a heap?", Some(Depth::ThinkTwice));
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        let now = block_on(desk.api().dialogue(id)).expect("view").writing.expect("at it");
        if now.step == WorkStep::Thinking && now.signs > 5 {
            assert!(now.can_hurry && now.expected_ms.is_some(), "{now:?}");
            break;
        }
        assert!(Instant::now() < until, "it never began: {now:?}");
        std::thread::sleep(Duration::from_millis(50));
    }
    block_on(desk.api().hurry_turn(id)).expect("hurried");
    let v = desk.done(id);
    assert_eq!((replies(&v), v.turns[1].status), (vec!["A heap is its grains."], TurnStatus::Complete));
    let asked = desk.asked();
    assert_eq!(asked.len(), 2, "it is not tested any more");
    assert!(asked[1][0].1.contains("<notes>grain"));
    // Nothing to hurry.
    block_on(desk.api().hurry_turn(id)).expect("no matter");
    desk.quit();
}

/// The check fails: the draft is the answer. Off again, a reply is one plain call.
#[test]
fn the_draft_stands_when_it_cannot_be_checked() {
    let mut script = vec![says("A draft.")];
    script.extend((0..3).map(|_| ScriptedReply::MidStreamError("runner crashed".into())));
    script.push(says("Plain."));
    let desk = Desk::with(script, |s| s.dialogue.depth = Depth::ThinkTwice);
    let id = desk.say("What is a heap?");
    let v = desk.done(id);
    assert_eq!((replies(&v), v.turns[1].status, v.turns[1].problem.clone()), (vec!["A draft."], TurnStatus::Complete, None));
    let off = SettingsEdit::set("/dialogue/depth", "right_away".into());
    block_on(desk.api().update_settings(off)).expect("switched off");
    let before = desk.asked().len();
    block_on(desk.api().send_turn(id, "And a pile?".into(), TurnOptions::default())).expect("sent");
    assert_eq!(replies(&desk.done(id)), ["A draft.", "Plain."]);
    assert_eq!(desk.asked().len(), before + 1);
    desk.quit();
}
