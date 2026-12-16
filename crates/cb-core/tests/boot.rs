//! Boots the real core with an unreachable Ollama (never spawns one) and exercises capture, query, documents and
//! quit. No model is contacted.

use std::time::Duration;

use cb_core::{CoreConfig, KillSwitch, new_recovery_registry, start};
use cb_settings::AppDirs;
use cb_types::{Capture, EntryId, EntryOrigin, EntryQuery, SaveReason, Secrets};
use futures::executor::block_on;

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

#[test]
fn boots_captures_saves_and_quits_without_ollama() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let dirs = dirs(tmp.path());
    let mut settings = cb_settings::recommended(&dirs);
    settings.models.allow_spawn = false;
    settings.models.ollama_url = Some("http://127.0.0.1:1".into());
    settings.models.embedding = None;
    settings.enrichment.auto_enrich = false;
    settings.network.offline = true;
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

    let cap = Capture {
        id: EntryId::new(),
        text: "The unexamined life is not worth living.".into(),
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
    let s = block_on(api.capture(cap.clone())).expect("capture");
    // Idempotent by capture id.
    let again = block_on(api.capture(cap)).expect("capture again");
    assert_eq!(s.id, again.id);
    let page = block_on(api.query_entries(EntryQuery::default())).expect("query");
    assert_eq!(page.items.len(), 1);

    let doc = block_on(api.new_doc(None, "Essay".into())).expect("new doc");
    let saved = block_on(api.save_doc(doc.meta.id, "# Essay\n\nHello.".into(), SaveReason::Explicit))
        .expect("save");
    assert_eq!(saved.meta.id, doc.meta.id);
    let tree = block_on(api.library_tree()).expect("tree");
    assert!(!tree.is_empty());

    let report = block_on(api.shutdown(Duration::from_secs(3))).expect("shutdown");
    assert!(!report.killed, "nothing of ours to kill");
    assert!(report.unloaded.is_empty());
    core.release_runtime(Duration::from_secs(1));
}

/// End to end against FakeOllama: a capture is analyzed and refined; the original is never changed.
#[test]
fn capture_is_refined_through_fake_ollama() {
    use cb_testkit::{FakeModel, FakeOllama, OllamaScript, ScriptedReply};
    use cb_types::{CoreEvent, RefinementKind};

    let fake_rt = tokio::runtime::Runtime::new().expect("rt");
    let model = |n: &str| FakeModel {
        name: n.into(),
        size: 1_000_000,
        capabilities: vec!["completion".into()],
        thinking_values: vec![],
    };
    let script = OllamaScript {
        models: vec![model("qwen3.5:9b"), model("qwen3.5:4b")],
        replies: vec![(
            "careful editor for a private notebook".into(),
            vec![ScriptedReply::Content(
                r#"{"rewrite":"Walking helps me think more clearly than sitting does."}"#.into(),
            )],
        )],
        ..OllamaScript::default()
    };
    let fake = fake_rt.block_on(FakeOllama::start(script));

    let tmp = tempfile::tempdir().expect("tempdir");
    let dirs = dirs(tmp.path());
    let mut settings = cb_settings::recommended(&dirs);
    settings.models.allow_spawn = false;
    settings.models.ollama_url = Some(fake.base_url());
    settings.models.embedding = None;
    settings.network.offline = true;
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
    let events = api.subscribe();
    let text = "I think walking helps me think more clearly than sitting.";
    let s = block_on(api.capture(Capture {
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
    }))
    .expect("capture");

    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    let mut refined = None;
    while refined.is_none() && std::time::Instant::now() < deadline {
        match events.try_next() {
            Some(CoreEvent::RefinementReady { entry, refinement }) if entry == s.id => {
                refined = Some(refinement);
            }
            Some(_) => {}
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    let r = refined.expect("a refinement arrives");
    assert!(matches!(r.kind, RefinementKind::Rephrase(_)));
    assert!(r.text.contains("Walking"));
    let d = block_on(api.entry_detail(s.id)).expect("detail").expect("exists");
    assert_eq!(d.originals[0].text, text, "the original is immutable");

    let report = block_on(api.shutdown(Duration::from_secs(3))).expect("shutdown");
    assert!(!report.killed);
    core.release_runtime(Duration::from_secs(1));
    drop(fake);
}

