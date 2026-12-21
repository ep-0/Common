//! Related notes by meaning, on the real core with a pretend Ollama whose vectors are near when texts share words.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cb_api::CoreApi;
use cb_core::{CoreConfig, CoreHandle, KillSwitch, new_recovery_registry, start};
use cb_settings::AppDirs;
use cb_testkit::{FakeModel, FakeOllama, OllamaScript, ScriptedReply};
use cb_types::{Capture, EntryId, EntryOrigin, Secrets, Stage, StageState};
use futures::executor::block_on;

fn core(root: &Path, ollama: &FakeOllama) -> (CoreHandle, Arc<dyn CoreApi>) {
    let dirs = AppDirs::under(root).0;
    dirs.ensure().expect("folders");
    let mut settings = cb_settings::recommended(&dirs);
    settings.models.allow_spawn = false;
    settings.models.ollama_url = Some(ollama.base_url());
    settings.network.offline = true;
    // The PC the tests run on may be busy, and then notes wait.
    settings.enrichment.pause_when_busy = false;
    let recovery = new_recovery_registry(&dirs);
    let core = start(CoreConfig {
        dirs,
        settings,
        secrets: Secrets::default(),
        worker_threads: 2,
        kill: KillSwitch::new(),
        recovery,
        env_ollama_host: None,
    })
    .expect("core starts");
    let api = core.api();
    (core, api)
}

fn end(core: CoreHandle) {
    block_on(core.api().shutdown(Duration::from_secs(3))).expect("shutdown");
    core.release_runtime(Duration::from_secs(1));
}

fn until(what: &str, mut there: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !there() {
        assert!(Instant::now() < deadline, "waited too long for: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Keeps a note and waits until it was matched with the others.
fn note(api: &Arc<dyn CoreApi>, text: &str) -> EntryId {
    let note = Capture {
        id: EntryId::new(),
        text: text.into(),
        origin: EntryOrigin::QuickCapture,
        kind_hint: None,
        author: None,
        work: None,
        locator: None,
        user_source: None,
        tags: vec![],
        private: false,
        enrich: true,
        context: None,
    };
    let id = block_on(api.capture(note)).expect("note").id;
    until("its related notes", || {
        let d = block_on(api.entry_detail(id)).expect("detail").expect("the note");
        d.stages.iter().any(|s| s.stage == Stage::Link && s.state == StageState::Done)
    });
    id
}

fn related(api: &Arc<dyn CoreApi>, id: EntryId) -> Vec<EntryId> {
    let d = block_on(api.entry_detail(id)).expect("detail").expect("the note");
    d.related.into_iter().map(|r| r.id).collect()
}

/// A note keeps the eight nearest. A new one with eight nearer ones does not take up an old one it is the nearest to:
/// only when the old one is matched anew do the two find each other, and that happens at the next start.
#[test]
fn an_old_note_finds_a_newer_one_at_the_next_start() {
    let rt = tokio::runtime::Runtime::new().expect("rt");
    let model = |name: &str, does: &str| FakeModel {
        name: name.into(),
        size: 1_000_000,
        capabilities: vec![does.into()],
        thinking_values: vec![],
    };
    // Without a model that reads notes they wait, matching and all.
    let read = r#"{"kind":"thought","author":"","work":"","rewrite":"","title":"Memory","entities":[],"tags":[],"domains":[],"keyword_queries":[],"semantic_query":""}"#;
    let ollama = rt.block_on(FakeOllama::start(OllamaScript {
        models: vec![model("qwen3-embedding:0.6b", "embedding"), model("qwen3.5:4b", "completion"), model("qwen3.5:9b", "completion")],
        replies: vec![(String::new(), vec![ScriptedReply::Content(read.into())])],
        tokens_per_s: 0.0,
        ..OllamaScript::default()
    }));
    let tmp = tempfile::tempdir().expect("tempdir");
    let (running, api) = core(tmp.path(), &ollama);
    let old = note(&api, "memory habit body time promise river clocks and mountains");
    for own in ["apples", "bridges", "candles", "deserts", "engines", "feathers", "gardens", "hammers"] {
        note(&api, &format!("memory habit body time promise river sleeping forgetting {own}"));
    }
    let new = note(&api, "memory habit body time promise river sleeping forgetting");
    assert_eq!(related(&api, new).len(), 8);
    assert!(!related(&api, old).contains(&new), "not yet, or this test shows nothing");
    end(running);

    let (running, api) = core(tmp.path(), &ollama);
    until("the old note to find the new one", || related(&api, old).contains(&new));
    assert!(related(&api, new).contains(&old));
    end(running);
}
