use std::sync::atomic::AtomicU8;

use cb_api::CoreApi;
use cb_testkit::{FakeLoaded, FakeModel, FakeOllama, OllamaScript};
use cb_types::{Capture, EntryId, EntryOrigin, RefineStyle, SettingsEdit, Stage, StageState};

use super::*;
use crate::{CoreConfig, CoreHandle, KillSwitch, new_recovery_registry};

const PLUGGED_IN: u8 = 0;
const ON_BATTERY: u8 = 1;
const FULL_SCREEN: u8 = 2;

/// The real core with a pretend Ollama and a PC whose state the test sets.
struct Scene {
    _dir: tempfile::TempDir,
    _rt: tokio::runtime::Runtime,
    ollama: FakeOllama,
    pc: Arc<AtomicU8>,
    core: CoreHandle,
    api: Arc<dyn CoreApi>,
}

fn scene(pc: u8, idle: Duration) -> Scene {
    let rt = tokio::runtime::Runtime::new().expect("runtime");
    let model = |n: &str| FakeModel {
        name: n.into(),
        size: 1_000_000,
        capabilities: vec!["completion".into()],
        thinking_values: vec![],
    };
    let models = vec![model("qwen3.5:9b"), model("qwen3.5:4b"), model("someone-elses:1b")];
    let ollama = rt.block_on(FakeOllama::start(OllamaScript { models, ..OllamaScript::default() }));
    let dir = tempfile::tempdir().expect("tempdir");
    let dirs = cb_settings::AppDirs::under(dir.path()).0;
    let mut settings = cb_settings::recommended(&dirs);
    settings.library_dir = dir.path().join("Essays");
    settings.models.allow_spawn = false;
    settings.models.ollama_url = Some(ollama.base_url());
    settings.models.embedding = None;
    settings.network.offline = true;
    let state = Arc::new(AtomicU8::new(pc));
    let seen = Arc::clone(&state);
    let look = move || {
        let state = seen.load(Ordering::SeqCst);
        PcState { on_battery: state == ON_BATTERY, full_screen: state == FULL_SCREEN }
    };
    let recovery = new_recovery_registry(&dirs);
    let cfg = CoreConfig {
        dirs,
        settings,
        secrets: cb_settings::Secrets::default(),
        worker_threads: 2,
        kill: KillSwitch::new(),
        recovery,
        env_ollama_host: None,
    };
    let watch = Watch { look: Arc::new(look), every: Duration::from_millis(50), idle, machine: crate::fit::Machine::default() };
    let (core, _) = crate::start::start_core(cfg, Some(watch)).expect("core starts");
    Scene { _dir: dir, _rt: rt, ollama, pc: state, api: core.api(), core }
}

impl Scene {
    fn note(&self, text: &str) -> EntryId {
        let capture = Capture {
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
        futures::executor::block_on(self.api.capture(capture)).expect("capture").id
    }

    fn state(&self, id: EntryId, stage: Stage) -> Option<StageState> {
        let d = futures::executor::block_on(self.api.entry_detail(id)).expect("detail").expect("the note");
        d.stages.into_iter().find(|s| s.stage == stage).map(|s| s.state)
    }

    fn questions(&self) -> usize {
        self.ollama.requests().iter().filter(|r| r.path == "/api/chat" && r.body["messages"].as_array().is_some_and(|m| !m.is_empty())).count()
    }

    fn end(self) {
        futures::executor::block_on(self.api.shutdown(Duration::from_secs(3))).expect("shutdown");
        self.core.release_runtime(Duration::from_secs(1));
    }
}

fn wait(what: &str, mut done: impl FnMut() -> bool) {
    for _ in 0..1500 {
        if done() {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("timed out waiting for: {what}");
}

fn waits(state: Option<StageState>) -> Option<WaitReason> {
    match state {
        Some(StageState::Waiting(why)) => Some(why),
        _ => None,
    }
}

fn over(state: Option<StageState>) -> bool {
    !matches!(state, None | Some(StageState::Pending | StageState::Waiting(_) | StageState::Running { .. }))
}

#[test]
fn notes_wait_on_battery_and_go_on_by_themselves() {
    let s = scene(ON_BATTERY, Duration::from_secs(600));
    // More than there are workers, so waiting ones cannot be in the way of what the person asks for.
    let notes: Vec<EntryId> = (0..8).map(|n| s.note(&format!("I think walking helps me think, {n}."))).collect();
    for id in &notes {
        wait("the note to wait", || waits(s.state(*id, Stage::Refine)) == Some(WaitReason::OnBattery));
        assert_eq!(waits(s.state(*id, Stage::Analyze)), Some(WaitReason::OnBattery));
    }
    assert_eq!(s.questions(), 0, "the AI was left alone");

    // Asked for by hand: done at once.
    futures::executor::block_on(s.api.refine(notes[0], RefineStyle::Clarify)).expect("refine");
    wait("the rewording asked for", || over(s.state(notes[0], Stage::Refine)));
    assert!(s.questions() > 0);
    assert_eq!(waits(s.state(notes[1], Stage::Refine)), Some(WaitReason::OnBattery));

    // Another reason, then none.
    s.pc.store(FULL_SCREEN, Ordering::SeqCst);
    wait("the new reason", || waits(s.state(notes[1], Stage::Refine)) == Some(WaitReason::FullScreen));
    s.pc.store(PLUGGED_IN, Ordering::SeqCst);
    for id in &notes {
        wait("the note to be done", || over(s.state(*id, Stage::Refine)) && over(s.state(*id, Stage::Analyze)));
    }
    s.end();
}

#[test]
fn the_checkbox_works_at_once_and_the_persons_own_pause_stays() {
    let s = scene(ON_BATTERY, Duration::from_secs(600));
    let set = |field: &str, on: bool| {
        futures::executor::block_on(s.api.update_settings(SettingsEdit::set(field, on.into()))).expect("setting");
    };
    set("/enrichment/paused", true);
    let id = s.note("I think walking helps me think.");
    wait("the note to wait", || waits(s.state(id, Stage::Refine)) == Some(WaitReason::Paused));
    s.pc.store(PLUGGED_IN, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(waits(s.state(id, Stage::Refine)), Some(WaitReason::Paused), "plugging in does not undo that");

    s.pc.store(ON_BATTERY, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(200));
    set("/enrichment/paused", false);
    wait("the note to wait", || waits(s.state(id, Stage::Refine)) == Some(WaitReason::OnBattery));
    set("/enrichment/pause_when_busy", false);
    wait("the note to be done", || over(s.state(id, Stage::Refine)));
    s.end();
}

#[test]
fn memory_is_freed_when_nothing_needs_the_models() {
    let s = scene(PLUGGED_IN, Duration::from_millis(2500));
    // On the processor: notes would wait for a model on the graphics card that is not ours.
    s.ollama.add_loaded(FakeLoaded {
        name: "someone-elses:1b".into(),
        size: 1,
        size_vram: 0,
        context_length: 4096,
        expires_at: None,
        foreign: true,
    });
    let unloaded = || -> Vec<String> {
        let gone = |r: &cb_testkit::RecordedRequest| r.body["keep_alive"] == 0 || r.body["keep_alive"] == "0";
        let names = s.ollama.requests().into_iter().filter(gone);
        names.map(|r| r.body["model"].as_str().unwrap_or_default().to_owned()).collect()
    };
    let id = s.note("I think walking helps me think.");
    wait("the note to be done", || over(s.state(id, Stage::Refine)));
    assert_eq!(unloaded(), Vec::<String>::new(), "still warm for the next note");
    wait("the models to go", || !unloaded().is_empty());
    std::thread::sleep(Duration::from_millis(300));
    let first = unloaded();
    assert!(first.iter().all(|m| m.starts_with("qwen3.5")), "{first:?}");

    // Once, and again only after they were used again.
    std::thread::sleep(Duration::from_millis(3000));
    assert_eq!(unloaded(), first);
    let id = s.note("Sitting does not.");
    wait("the note to be done", || over(s.state(id, Stage::Refine)));
    // A game does not have to wait for the ten minutes.
    let before = unloaded().len();
    s.pc.store(FULL_SCREEN, Ordering::SeqCst);
    let asked = std::time::Instant::now();
    wait("the models to go", || unloaded().len() > before);
    assert!(asked.elapsed() < Duration::from_millis(2200), "{:?}", asked.elapsed());
    assert!(s.ollama.foreign_evictions().is_empty());
    s.end();
}
