//! What another program does to an essay's file, text that was not saved, and the versions kept of both. On the real core,
//! in a temporary folder.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use cb_api::CoreApi;
use cb_core::{CoreConfig, CoreHandle, KillSwitch, new_recovery_registry, start};
use cb_settings::AppDirs;
use cb_types::{DocId, RecoveryChoice, SaveReason, Secrets, kept};
use futures::executor::block_on;

struct App {
    core: CoreHandle,
    api: Arc<dyn CoreApi>,
    library: PathBuf,
}

/// The core on `root`, without a local AI or a connection.
fn app(root: &Path) -> App {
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
    settings.models.ollama_url = Some("http://127.0.0.1:1".into());
    settings.models.embedding = None;
    settings.enrichment.auto_enrich = false;
    settings.network.offline = true;
    let library = dirs.default_library.clone();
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
    App { core, api, library }
}

impl App {
    fn stop(self) {
        block_on(self.api.shutdown(Duration::from_secs(3))).expect("shutdown");
        self.core.release_runtime(Duration::from_secs(1));
    }

    /// An essay that is open, with this text.
    fn essay(&self, title: &str, text: &str) -> (DocId, PathBuf) {
        let meta = block_on(self.api.new_doc(None, title.into())).expect("new").meta;
        block_on(self.api.save_doc(meta.id, text.into(), SaveReason::Autosave)).expect("saved");
        block_on(self.api.close_doc(meta.id, None, None)).expect("closed");
        block_on(self.api.open_essay(meta.id)).expect("open");
        (meta.id, meta.path)
    }

    fn save(&self, doc: DocId, text: &str, reason: SaveReason) -> Result<(), cb_api::CoreError> {
        block_on(self.api.save_doc(doc, text.into(), reason)).map(|_| ())
    }

    /// Why each version was kept and what is in it, the last one first.
    fn versions(&self, doc: DocId) -> Vec<(String, String)> {
        let all = block_on(self.api.snapshots(doc)).expect("versions");
        let text = |id| block_on(self.api.snapshot_text(doc, id)).expect("a version");
        all.into_iter().map(|s| (s.reason, text(s.id))).collect()
    }
}

fn pairs(of: &[(String, String)]) -> Vec<(&str, &str)> {
    of.iter().map(|(why, text)| (why.as_str(), text.as_str())).collect()
}

fn on_disk(path: &Path) -> String {
    std::fs::read_to_string(path).expect("the file")
}

#[test]
fn what_another_program_wrote_is_never_replaced_without_asking() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let app = app(tmp.path());
    let (doc, path) = app.essay("On attention", "First.\n");
    app.save(doc, "Second.\n", SaveReason::Autosave).expect("saved");
    app.save(doc, "Third.\n", SaveReason::Autosave).expect("two saves in a row are no change");

    std::fs::write(&path, "Theirs.\n").expect("another program");
    for (text, why) in [("Mine.\n", SaveReason::Autosave), ("Mine, longer.\n", SaveReason::Explicit)] {
        assert!(app.save(doc, text, why).expect_err("not over it").is_changed_elsewhere());
        assert_eq!(on_disk(&path), "Theirs.\n");
    }
    let kept = app.versions(doc);
    assert_eq!(pairs(&kept)[..2], [(kept::OURS, "Mine.\n"), (kept::ELSEWHERE, "Theirs.\n")], "both, and once");

    // Closed without an answer: nothing is written over, and the text is offered the next time.
    let closed = block_on(app.api.close_doc(doc, Some("Mine, to the end.\n".into()), None));
    assert!(closed.expect_err("not over it").is_changed_elsewhere());
    assert_eq!(on_disk(&path), "Theirs.\n");
    assert_eq!(app.versions(doc)[0], (kept::OURS.into(), "Mine, to the end.\n".into()));
    let again = block_on(app.api.open_essay(doc)).expect("open");
    assert_eq!(again.text, "Theirs.\n");
    assert_eq!(again.recovery.expect("offered").journal_text, "Mine, to the end.\n");
    app.save(doc, "Mine, to the end.\n", SaveReason::Autosave).expect("brought back");
    assert!(block_on(app.api.open_essay(doc)).expect("open").recovery.is_none());

    std::fs::write(&path, "Theirs once more.\n").expect("another program");
    assert!(app.save(doc, "Mine.\n", SaveReason::Autosave).is_err());
    app.save(doc, "Mine.\n", SaveReason::KeepMine).expect("as asked");
    assert_eq!(on_disk(&path), "Mine.\n");
    assert!(app.versions(doc).contains(&(kept::ELSEWHERE.into(), "Theirs once more.\n".into())));
    app.save(doc, "And on.\n", SaveReason::Autosave).expect("saving goes on");
    app.stop();
}

#[test]
fn line_endings_and_a_missing_file_are_no_change() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let app = app(tmp.path());
    let (doc, path) = app.essay("On attention", "One.\n\nTwo.\n");
    std::fs::write(&path, "\u{FEFF}One.\r\n\r\nTwo.\r\n").expect("another program");
    assert!(!block_on(app.api.text_in_file(doc)).expect("read").changed);
    app.save(doc, "One.\n\nTwo and a half.\n", SaveReason::Autosave).expect("saved");
    assert_eq!(on_disk(&path), "\u{FEFF}One.\r\n\r\nTwo and a half.\r\n");

    std::fs::remove_file(&path).expect("deleted elsewhere");
    app.save(doc, "Three.\n", SaveReason::Autosave).expect("written again");
    assert_eq!(on_disk(&path).trim_start_matches('\u{FEFF}'), "Three.\n");
    app.stop();
}

#[test]
fn taking_the_other_text_keeps_the_one_it_replaces() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let app = app(tmp.path());
    let (doc, path) = app.essay("On attention", "Mine.\n");
    std::fs::write(&path, "Theirs.\n").expect("another program");
    let there = block_on(app.api.text_in_file(doc)).expect("read");
    assert!(there.changed);
    block_on(app.api.took_text(doc, there.text, "Mine.\n".into())).expect("taken");
    assert!(!block_on(app.api.text_in_file(doc)).expect("read").changed);
    app.save(doc, "Theirs, and more.\n", SaveReason::Autosave).expect("saving goes on");
    let kept = app.versions(doc);
    assert!(kept.iter().any(|(_, text)| text == "Theirs.\n"));
    // The file was the only place that had it, so it is no version that goes by itself.
    assert!(kept.contains(&(kept::OURS.into(), "Mine.\n".into())), "{kept:?}");
    app.stop();
}

#[test]
fn going_back_to_a_version_keeps_the_text_also_without_a_file() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let app = app(tmp.path());
    let (doc, path) = app.essay("On attention", "First.\n");
    app.save(doc, "Second.\n", SaveReason::Autosave).expect("saved");
    std::fs::remove_file(&path).expect("deleted elsewhere");
    app.save(doc, "First.\n", SaveReason::Restored).expect("restored");
    assert!(app.versions(doc).contains(&(kept::BEFORE_RESTORE.into(), "Second.\n".into())));
    app.stop();
}

#[test]
fn a_new_essay_without_a_file_is_there_at_the_next_start() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let first = app(tmp.path());
    std::fs::remove_dir_all(&first.library).expect("the folder is gone");
    std::fs::write(&first.library, "").expect("and none can be made");
    let closed = first.api.close_doc(DocId::new(), Some("What is it to wait?\n".into()), Some("What is it to wait?".into()));
    assert!(block_on(closed).is_err());
    let library = first.library.clone();
    first.stop();

    std::fs::remove_file(&library).expect("the folder can be made again");
    for _ in 0..2 {
        let again = app(tmp.path());
        let essays = block_on(again.api.recent_docs(0)).expect("recent");
        assert_eq!(essays.iter().map(|d| d.meta.title.as_str()).collect::<Vec<_>>(), ["What is it to wait?"], "once");
        assert_eq!(on_disk(&essays[0].meta.path), "What is it to wait?\n");
        again.stop();
    }
}

#[test]
fn versions_are_kept_without_asking_and_never_the_same_one_twice() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let app = app(tmp.path());
    let (doc, path) = app.essay("On attention", "First.\n");
    let before = app.versions(doc);
    assert_eq!(pairs(&before), [(kept::CLOSED, "First.\n")]);
    app.save(doc, "Second.\n", SaveReason::Autosave).expect("saved");
    app.save(doc, "Third.\n", SaveReason::Explicit).expect("saved");
    app.save(doc, "Third.\n", SaveReason::Explicit).expect("saved");
    block_on(app.api.close_doc(doc, None, None)).expect("closed");
    let kept = app.versions(doc);
    assert_eq!(pairs(&kept), [(kept::SAVED, "Third.\n"), (kept::CLOSED, "First.\n")]);

    // Opened, read and closed: nothing new.
    block_on(app.api.open_essay(doc)).expect("open");
    block_on(app.api.close_doc(doc, None, None)).expect("closed");
    assert_eq!(app.versions(doc), kept);

    block_on(app.api.open_essay(doc)).expect("open");
    app.save(doc, "Fourth.\n", SaveReason::Autosave).expect("saved");
    app.save(doc, "First.\n", SaveReason::Restored).expect("restored");
    assert_eq!(app.versions(doc)[0], (kept::BEFORE_RESTORE.into(), "Fourth.\n".into()));
    assert_eq!(on_disk(&path), "First.\n");
    app.stop();
}

#[test]
fn text_from_before_a_crash_stays_whatever_is_chosen() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let app = app(tmp.path());
    let (doc, path) = app.essay("On attention", "Saved.\n");
    let crash = |text: &str| {
        let recovery = app.api.recovery();
        recovery.update(doc, path.clone(), text.into(), 1);
        assert_eq!(recovery.flush_all_sync(), 1);
        recovery.saved(doc, 1);
        block_on(app.api.open_essay(doc)).expect("open").recovery.map(|r| r.journal_text)
    };
    assert_eq!(crash("Lost?\n").as_deref(), Some("Lost?\n"));
    block_on(app.api.resolve_recovery(doc, RecoveryChoice::Discard)).expect("discarded");
    assert_eq!(app.versions(doc)[0], (kept::UNSAVED.into(), "Lost?\n".into()));
    assert!(block_on(app.api.open_essay(doc)).expect("open").recovery.is_none());

    // Written on without choosing.
    assert_eq!(crash("And this?\n").as_deref(), Some("And this?\n"));
    app.save(doc, "Saved, and more.\n", SaveReason::Autosave).expect("saved");
    assert!(app.versions(doc).contains(&(kept::UNSAVED.into(), "And this?\n".into())));
    assert_eq!(crash("Saved, and more.\n"), None, "that is what the file says");
    app.stop();
}

#[test]
fn what_is_put_aside_stays_with_its_essay() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let app = app(tmp.path());
    let (doc, path) = app.essay("On attention", "Text.\n");
    let first = block_on(app.api.put_aside(doc, "A *first* passage.".into())).expect("kept");
    let second = block_on(app.api.put_aside(doc, "Another.".into())).expect("kept");
    let aside = || block_on(app.api.cuttings(doc)).expect("listed").into_iter().map(|c| c.id).collect::<Vec<_>>();
    assert_eq!(aside(), [second.id, first.id]);
    block_on(app.api.delete_cutting(second.id)).expect("deleted");
    assert_eq!(aside(), [first.id]);
    block_on(app.api.restore_cutting(second.id)).expect("undone");
    let renamed = block_on(app.api.rename_path(path, "On waiting".into())).expect("renamed");
    let trashed = block_on(app.api.trash_path(renamed)).expect("trashed");
    block_on(app.api.move_path(trashed, app.library.clone())).expect("back");
    assert_eq!(aside(), [second.id, first.id]);
    app.stop();
}

#[test]
fn what_stands_beside_an_essay_stays_with_it() {
    use cb_types::{Beside, BesideKind, Quoted, Standing};
    let tmp = tempfile::tempdir().expect("tempdir");
    let app = app(tmp.path());
    let (doc, path) = app.essay("On attention", "Attention is a kind of waiting.\n");
    let about = Quoted { words: "a kind of waiting".into(), at: 13 };
    let remark = Beside::new(doc, BesideKind::Remark, "Weil says this.".into(), Some(about.clone()), 0);
    let mut objection = Beside::new(doc, BesideKind::Objection, "One can wait without attention.".into(), None, 1);
    for it in [&objection, &remark] {
        block_on(app.api.keep_beside(it.clone())).expect("kept");
    }
    let beside = || block_on(app.api.beside(doc)).expect("listed");
    assert_eq!(beside(), [remark.clone(), objection.clone()], "in their order");
    (objection.standing, objection.answer, objection.follows) = (Standing::Answered, Some(about), true);
    block_on(app.api.keep_beside(objection.clone())).expect("changed");
    block_on(app.api.delete_beside(remark.id)).expect("deleted");
    assert_eq!(beside(), [objection.clone()]);
    block_on(app.api.restore_beside(remark.id)).expect("undone");
    let renamed = block_on(app.api.rename_path(path, "On waiting".into())).expect("renamed");
    let trashed = block_on(app.api.trash_path(renamed)).expect("trashed");
    block_on(app.api.move_path(trashed, app.library.clone())).expect("back");
    assert_eq!(beside(), [remark, objection]);
    app.stop();
}
