//! Boots the real core with an unreachable Ollama (never spawns one) and exercises capture, query, documents and
//! quit. No model is contacted.

use std::time::Duration;

use cb_core::{CoreConfig, KillSwitch, new_recovery_registry, start};
use cb_settings::AppDirs;
use cb_types::{Capture, EntryId, EntryOrigin, EntryQuery, SaveReason, Secrets, TrashRef};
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

/// End to end against FakeOllama: a capture is read and reworded in one request; the original is never changed.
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
            "look after entries in a private commonplace book".into(),
            vec![ScriptedReply::Content(
                r#"{"kind":"thought","author":"","work":"","rewrite":"I think walking helps me think more clearly than sitting does.","title":"Walking and thinking","entities":[],"tags":["walking"],"domains":["personal"],"keyword_queries":[],"semantic_query":""}"#.into(),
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
    assert!(r.text.contains("sitting does"));
    let d = block_on(api.entry_detail(s.id)).expect("detail").expect("exists");
    assert_eq!(d.originals[0].text, text, "the original is immutable");
    assert_eq!(d.summary.title, "Walking and thinking");
    let asked: Vec<_> = fake.requests().into_iter().filter(|r| r.path == "/api/chat").collect();
    let read: Vec<_> = asked.iter().filter(|r| r.body["messages"].as_array().is_some_and(|m| !m.is_empty())).collect();
    assert_eq!(read.len(), 1, "one request does it all");
    assert_eq!(read[0].body["model"], "qwen3.5:4b");

    let report = block_on(api.shutdown(Duration::from_secs(3))).expect("shutdown");
    assert!(!report.killed);
    core.release_runtime(Duration::from_secs(1));
    drop(fake);
}

/// What the sidebar does with essays: naming, renaming, deleting and bringing them back.
#[test]
fn an_essay_is_renamed_deleted_and_brought_back() {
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
    let listed = || -> Vec<(String, bool)> {
        let recent = block_on(api.recent_docs(500)).expect("recent");
        recent.into_iter().map(|d| (d.meta.title, d.exists)).collect()
    };
    let found = |q: &str| block_on(api.search_everything(q.into(), 20)).expect("search").len();
    let stem = |p: &std::path::Path| p.file_stem().expect("stem").to_string_lossy().into_owned();

    let essay = block_on(api.new_doc(None, "Untitled".into())).expect("new").meta;
    block_on(api.save_doc(essay.id, "Haecceity is thisness.".into(), SaveReason::Autosave)).expect("save");

    // A title is free text; what Windows cannot have in a file name is left out of that only.
    let named = block_on(api.rename_path(essay.path.clone(), "What is time? A sketch: part 1".into())).expect("rename");
    assert_eq!(stem(&named), "What is time A sketch- part 1");
    assert_eq!(listed(), [("What is time? A sketch: part 1".to_owned(), true)]);
    assert!(!essay.path.exists());

    // A save goes to the new file and makes no second essay.
    let saved = block_on(api.save_doc(essay.id, "Haecceity, again.".into(), SaveReason::Autosave)).expect("save");
    assert_eq!((saved.meta.id, &saved.meta.path), (essay.id, &named));
    assert_eq!(listed().len(), 1);
    assert!(!essay.path.exists());

    // Saves and renames at the same moment never leave a file under the old name.
    let mut path = named;
    for n in 0..20 {
        let save = api.save_doc(essay.id, format!("Haecceity, version {n}."), SaveReason::Autosave);
        let rename = api.rename_path(path.clone(), format!("Thisness {n}"));
        let save2 = api.save_doc(essay.id, format!("Haecceity, version {n}, more."), SaveReason::Autosave);
        path = block_on(rename).expect("rename");
        block_on(save).expect("save");
        block_on(save2).expect("save");
    }
    assert_eq!(listed(), [("Thisness 19".to_owned(), true)]);
    let files = std::fs::read_dir(path.parent().expect("dir")).expect("dir").filter_map(Result::ok);
    assert_eq!(files.filter(|f| f.path().is_file()).count(), 1);

    // A taken name gets a number.
    let other = block_on(api.new_doc(None, "Substance".into())).expect("new").meta;
    let second = block_on(api.rename_path(path, "Substance".into())).expect("rename");
    assert_eq!(stem(&second), "Substance 2");
    assert!(block_on(api.rename_path(second.clone(), "  ".into())).is_err());

    // Deleted: gone from the list and from search, and still in the trash folder with its last words.
    assert_eq!(found("haecceity"), 1);
    let trashed = block_on(api.trash_path(second.clone())).expect("trash");
    block_on(api.save_doc(essay.id, "Haecceity, the last words.".into(), SaveReason::BeforeClose)).expect("save");
    assert_eq!(listed(), [("Substance".to_owned(), true)]);
    assert_eq!(found("haecceity"), 0);
    assert!(!second.exists() && trashed.exists());

    // Brought back, with its text, also when its name was taken meanwhile.
    let dir = second.parent().expect("dir").to_path_buf();
    std::fs::write(&second, "someone else's").expect("write");
    let back = block_on(api.move_path(trashed, dir)).expect("back");
    assert_ne!(back, second);
    assert_eq!(std::fs::read_to_string(&second).expect("read"), "someone else's");
    assert_eq!(std::fs::read_to_string(&back).expect("read"), "Haecceity, the last words.");
    assert_eq!(listed().len(), 2);
    assert_eq!(found("haecceity"), 1);
    assert!(other.path.exists());

    block_on(api.shutdown(Duration::from_secs(3))).expect("shutdown");
    core.release_runtime(Duration::from_secs(1));
}

/// The Trash page: an essay comes back under its own title without touching what took its place, and deleting for good
/// takes only what is in the trash.
#[test]
fn the_trash_gives_back_and_deletes_only_what_is_in_it() {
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
    let trash = || block_on(api.trash()).expect("trash");

    let essay = block_on(api.new_doc(None, "What is time?".into())).expect("new").meta;
    block_on(api.save_doc(essay.id, "The first words.".into(), SaveReason::Autosave)).expect("save");
    let in_trash = block_on(api.trash_path(essay.path.clone())).expect("trash");
    let item = trash().pop().expect("one essay");
    assert_eq!((item.title.as_str(), &item.what), ("What is time?", &TrashRef::File(in_trash.clone())));
    assert!(item.deleted_at.is_some());

    // Another essay has its name by now.
    std::fs::write(&essay.path, "another").expect("write");
    block_on(api.restore_from_trash(item.what)).expect("restore");
    assert!(trash().is_empty());
    assert_eq!(std::fs::read_to_string(&essay.path).expect("read"), "another");
    let back = block_on(api.recent_docs(10)).expect("recent").into_iter().find(|d| d.meta.id == essay.id);
    let back = back.expect("listed again").meta.path;
    assert_eq!(std::fs::read_to_string(&back).expect("read"), "The first words.");

    // Asked to delete essays that are not in the trash, it leaves them alone.
    let live = vec![TrashRef::File(essay.path.clone()), TrashRef::File(back.clone())];
    assert!(block_on(api.delete_for_good(live)).is_err());
    assert!(essay.path.exists() && back.exists());

    let again = block_on(api.trash_path(back)).expect("trash");
    assert_eq!(block_on(api.delete_for_good(vec![TrashRef::File(again.clone())])).expect("delete"), 1);
    assert!(!again.exists() && essay.path.exists());
    assert!(trash().is_empty());

    block_on(api.shutdown(Duration::from_secs(3))).expect("shutdown");
    core.release_runtime(Duration::from_secs(1));
}
