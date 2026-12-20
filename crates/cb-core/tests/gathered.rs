//! A question gathers the notes that bear on it, with a scripted model and without one.

use std::path::Path;
use std::time::Duration;

use cb_api::CoreApi;
use cb_core::{CoreConfig, CoreHandle, KillSwitch, new_recovery_registry, start};
use cb_settings::AppDirs;
use cb_testkit::{FakeModel, FakeOllama, OllamaScript, ScriptedReply};
use cb_types::{Capture, CoreEvent, EntryId, EntryKind, EntryOrigin, EntrySummary, Provenance, Secrets};
use futures::executor::block_on;

struct App {
    core: CoreHandle,
    api: std::sync::Arc<dyn CoreApi>,
}

fn app(root: &Path, ollama: String) -> App {
    let data = root.join("data");
    let dirs = AppDirs {
        config: root.join("config"),
        logs: data.join("logs"),
        recovery: data.join("recovery"),
        capture: data.join("capture"),
        backups: data.join("backups"),
        cache: data.join("cache"),
        default_library: root.join("library"),
        data,
    };
    let mut settings = cb_settings::recommended(&dirs);
    settings.models.allow_spawn = false;
    settings.models.ollama_url = Some(ollama);
    settings.models.embedding = None;
    settings.enrichment.auto_enrich = false;
    settings.network.offline = true;
    // The PC the tests run on may be busy, and then notes wait.
    settings.enrichment.pause_when_busy = false;
    let recovery = new_recovery_registry(&dirs);
    let config = CoreConfig {
        dirs,
        settings,
        secrets: Secrets::default(),
        worker_threads: 2,
        kill: KillSwitch::new(),
        recovery,
        env_ollama_host: None,
    };
    let core = start(config).expect("core starts");
    let api = core.api();
    App { core, api }
}

impl App {
    fn note(&self, text: &str, kind: EntryKind) -> EntryId {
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
        block_on(self.api.capture(capture)).expect("capture").id
    }

    /// A question, three notes that share a word with it, and some that do not.
    fn promises(&self) -> EntryId {
        for text in ["Rain on the roof again.", "The bus was late.", "Bread needs time.", "Blue is cold.", "Walk more."] {
            self.note(text, EntryKind::Observation);
        }
        self.note("A promise gives the other a right to count on me.", EntryKind::Thought);
        self.note("He kept his promise, and it ruined them both.", EntryKind::Observation);
        self.note("The spring had a promise of warmth.", EntryKind::Observation);
        self.note("Who can hold me to a promise?", EntryKind::Question);
        self.note("Must a promise be kept if it harms?", EntryKind::Question)
    }

    fn stop(self) {
        block_on(self.api.shutdown(Duration::from_secs(3))).expect("shutdown");
        self.core.release_runtime(Duration::from_secs(1));
    }
}

fn texts(of: &[EntrySummary]) -> Vec<String> {
    of.iter().map(|e| e.display_text.clone()).collect()
}

/// The notes the model was asked about, request by request.
fn asked(ollama: &FakeOllama) -> Vec<Vec<String>> {
    let chats = ollama.requests().into_iter().filter(|r| r.path == "/api/chat");
    let said = chats.filter_map(|r| r.body["messages"][1]["content"].as_str().map(str::to_owned));
    let notes = |said: String| said.lines().filter_map(|l| l.split_once("] ").filter(|(id, _)| id.starts_with("[n")).map(|(_, t)| t.to_owned())).collect();
    said.map(notes).collect()
}

#[test]
fn the_model_says_once_which_notes_bear_on_a_question() {
    let rt = tokio::runtime::Runtime::new().expect("rt");
    let model = |name: &str| FakeModel {
        name: name.into(),
        size: 1_000_000,
        capabilities: vec!["completion".into()],
        thinking_values: vec![],
    };
    let reply = |parts: [(&str, u8); 3]| {
        let judged = parts.iter().enumerate().map(|(ix, (part, strength))| {
            format!(r#"{{"id":"n{}","part":"{part}","strength":{strength}}}"#, ix + 1)
        });
        ScriptedReply::Content(format!(r#"{{"judgments":[{}]}}"#, judged.collect::<Vec<_>>().join(",")))
    };
    let ollama = rt.block_on(FakeOllama::start(OllamaScript {
        models: vec![model("qwen3.5:9b"), model("qwen3.5:4b")],
        replies: vec![(
            "Judge which of their notes bear on it".into(),
            vec![
                reply([("example", 2), ("none", 1), ("reason", 3)]),
                reply([("none", 0), ("none", 0), ("answer", 2)]),
            ],
        )],
        ..OllamaScript::default()
    }));
    let tmp = tempfile::tempdir().expect("tempdir");
    let app = app(tmp.path(), ollama.base_url());
    let q = app.promises();
    let events = app.api.subscribe();
    assert!(block_on(app.api.gathered(q)).expect("known").is_empty());

    let found = block_on(app.api.gather_for(q)).expect("gathered");
    let first = asked(&ollama);
    assert_eq!(first.len(), 1, "one request for all of them");
    assert_eq!(first[0].len(), 3, "no other question, and nothing that shares no word: {first:?}");
    assert_eq!(texts(&found), [first[0][2].clone(), first[0][0].clone()], "the best first");
    let told = std::iter::from_fn(|| events.try_next()).any(|e| matches!(e, CoreEvent::GatheredChanged(of) if of == q));
    assert!(told);
    assert_eq!(block_on(app.api.gather_for(q)).expect("again"), found);
    assert_eq!(asked(&ollama).len(), 1, "nothing is asked twice");

    block_on(app.api.leave_out(q, found[0].id, true)).expect("left out");
    block_on(app.api.edit_original(q, "Must every promise be kept, whatever it harms?".into())).expect("changed");
    block_on(app.api.gather_for(q)).expect("gathered anew");
    let second = asked(&ollama);
    assert_eq!(second.len(), 2);
    assert_eq!(second[1].len(), 2, "what was left out is settled: {second:?}");
    assert!(!block_on(app.api.gathered(q)).expect("known").iter().any(|e| e.id == found[0].id));
    app.stop();
    drop(ollama);
}

#[test]
fn without_a_model_what_is_known_is_shown() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let app = app(tmp.path(), "http://127.0.0.1:1".into());
    let q = app.promises();
    let own = app.note("What Kant says about lying.", EntryKind::Reference);
    block_on(app.api.put_to(q, own)).expect("put there");
    let found = block_on(app.api.gather_for(q)).expect("no error");
    assert_eq!(texts(&found), ["What Kant says about lying."]);
    app.stop();
}
