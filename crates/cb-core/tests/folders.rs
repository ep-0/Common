//! Folders of essays on the real core, with what Explorer does to them meanwhile. Everything is in a temporary folder.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use cb_api::CoreApi;
use cb_core::{CoreConfig, CoreHandle, KillSwitch, new_recovery_registry, start};
use cb_settings::AppDirs;
use cb_types::{DocId, DocMeta, SaveReason, SearchHitKind, Secrets, Shelf, ShelfEssay};
use futures::executor::block_on;

const TIME: &str = "Time passes whether anybody watches or not, and presentism says that only what exists now is real.";
const REEFS: &str = "Coral grows slowly; divers photographed reefs near Belize during several warm winters, happily.";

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

    /// Open in an editor, with `text` in its file.
    fn open(&self, dir: &Path, title: &str, text: &str) -> DocMeta {
        let doc = block_on(self.api.new_doc(Some(dir.to_path_buf()), title.into())).expect("new").meta.id;
        self.save(doc, text)
    }

    fn save(&self, doc: DocId, text: &str) -> DocMeta {
        block_on(self.api.save_doc(doc, text.into(), SaveReason::Autosave)).expect("saved").meta
    }

    fn folder(&self, name: &str) -> PathBuf {
        block_on(self.api.create_folder(self.library.clone(), name.into())).expect("a folder")
    }

    fn shelf(&self) -> Shelf {
        block_on(self.api.shelf()).expect("the shelf")
    }

    fn versions(&self, doc: DocId) -> Vec<String> {
        let all = block_on(self.api.snapshots(doc)).expect("versions");
        all.iter().map(|s| block_on(self.api.snapshot_text(doc, s.id)).expect("a version")).collect()
    }
}

fn essay(shelf: &Shelf, doc: DocId) -> &ShelfEssay {
    shelf.essays.iter().find(|e| e.id == doc).expect("on the shelf")
}

fn at<'a>(shelf: &'a Shelf, path: &Path) -> &'a ShelfEssay {
    shelf.essays.iter().find(|e| e.path == path && e.exists).expect("on the shelf")
}

/// The essays on disk, in the folder and those in it, without the trash.
fn files(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir).expect("read") {
        let path = entry.expect("entry").path();
        match path.is_dir() {
            true if path.ends_with(".trash") => {}
            true => found.extend(files(&path)),
            false => found.push(path),
        }
    }
    found.sort();
    found
}

#[test]
fn the_rules_for_folders_are_those_of_the_stand_in() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let app = app(tmp.path());
    for (case, result) in block_on(cb_api::conformance::run_folders(Arc::clone(&app.api))) {
        assert_eq!(result, Ok(()), "{case}");
    }
    app.stop();
}

#[test]
fn an_essay_is_followed_where_it_was_moved_or_renamed_outside() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let app = app(tmp.path());
    let time = app.folder("Time");
    let open = app.open(&app.library, "Presentism", TIME);
    let other = app.open(&time, "Reefs", REEFS);
    block_on(app.api.snapshot_now(other.id, REEFS.into())).expect("kept");
    let copied = app.open(&app.library, "Copied", "A text of its own.");

    // Moved while it is open: the next save finds it, and there is one file.
    let there = time.join("Presentism.md");
    fs::rename(&open.path, &there).expect("moved");
    let longer = format!("{TIME} Or so it seems.");
    assert_eq!(app.save(open.id, &longer).path, there);
    assert_eq!(fs::read_to_string(&there).expect("read"), longer);

    // Renamed and copied, seen when the window comes back.
    let renamed = time.join("On coral.md");
    fs::rename(&other.path, &renamed).expect("renamed");
    let copy = time.join("Copied.md");
    fs::copy(&copied.path, &copy).expect("copied");
    let shelf = app.shelf();
    let e = essay(&shelf, other.id);
    assert_eq!((e.title.as_str(), &e.path, e.exists), ("On coral", &renamed, true));
    assert_eq!(app.versions(other.id), [REEFS]);
    assert_eq!(essay(&shelf, copied.id).path, copied.path, "the one that was there stays the same");
    assert_ne!(at(&shelf, &copy).id, copied.id);
    assert_eq!(shelf.essays.len(), 4);
    assert_eq!(files(&app.library).len(), 4);

    // A folder that is renamed takes its essays along, and an open one is saved there.
    let duration = app.library.join("Duration");
    fs::rename(&time, &duration).expect("renamed");
    assert_eq!(app.save(open.id, TIME).path, duration.join("Presentism.md"));
    assert!(!time.exists());
    let shelf = app.shelf();
    assert_eq!(essay(&shelf, other.id).path, duration.join("On coral.md"));
    assert!(shelf.essays.iter().all(|e| e.exists), "{:?}", shelf.essays);
    app.stop();
}

#[test]
fn what_was_changed_where_it_was_moved_is_not_written_over() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let app = app(tmp.path());
    let time = app.folder("Time");
    let open = app.open(&app.library, "Presentism", TIME);
    let there = time.join("Presentism.md");
    fs::remove_file(&open.path).expect("moved");
    let theirs = format!("{TIME} Their addition.");
    fs::write(&there, &theirs).expect("changed");

    let ours = format!("{TIME} Our addition.");
    let e = block_on(app.api.save_doc(open.id, ours.clone(), SaveReason::Autosave)).expect_err("changed");
    assert!(e.is_changed_elsewhere(), "{e}");
    assert_eq!(files(&app.library), [there.clone()], "no second copy at the old place");
    assert_eq!(fs::read_to_string(&there).expect("read"), theirs);
    let versions = app.versions(open.id);
    assert!(versions.contains(&ours) && versions.contains(&theirs), "{versions:?}");
    app.stop();
}

#[test]
fn another_text_of_the_same_name_is_another_essay() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let app = app(tmp.path());
    let (a, b) = (app.folder("A"), app.folder("B"));
    let first = app.open(&a, "Introduction", TIME);
    block_on(app.api.close_doc(first.id, None, None)).expect("closed");
    let kept = app.versions(first.id);
    fs::remove_file(&first.path).expect("deleted");
    fs::write(b.join("Introduction.md"), REEFS).expect("another");
    let shelf = app.shelf();
    let grey = essay(&shelf, first.id);
    assert!(!grey.exists && grey.path == first.path && grey.folder.is_some());
    let new = at(&shelf, &b.join("Introduction.md")).id;
    assert_ne!(new, first.id);

    // Moving that one to where the first was leaves each its own versions.
    let moved = block_on(app.api.move_path(b.join("Introduction.md"), a.clone())).expect("moved");
    assert_eq!(moved, a.join("Introduction.md"));
    let shelf = app.shelf();
    assert_eq!(at(&shelf, &moved).id, new);
    assert!(!essay(&shelf, first.id).exists);
    assert_eq!((essay(&shelf, first.id).title.as_str(), app.versions(first.id)), ("Introduction", kept));
    assert!(app.versions(new).is_empty());
    app.stop();
}

#[test]
fn a_new_essay_never_takes_the_place_of_one_whose_file_is_gone() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let app = app(tmp.path());
    let begin = |text: &str| {
        let saved = block_on(app.api.save_new_doc(DocId::new(), text.into(), SaveReason::Autosave)).expect("saved").meta;
        assert_eq!(saved.path, app.library.join("Untitled.md"));
        fs::remove_file(&saved.path).expect("deleted in Explorer");
        saved.id
    };
    // All three are open, and the first has not a word yet.
    let docs = [begin(""), begin("Two."), begin("Three.")];
    for (doc, text) in docs.into_iter().zip(["One.", "Two, and more.", "Three, and more."]) {
        app.save(doc, text);
    }
    let shelf = app.shelf();
    for (doc, text) in docs.into_iter().zip(["One.", "Two, and more.", "Three, and more."]) {
        assert_eq!(fs::read_to_string(&essay(&shelf, doc).path).expect("read"), text);
    }
    assert_eq!((shelf.essays.len(), files(&app.library).len()), (3, 3));
    app.stop();
}

/// Nobody can list this folder, until it is dropped.
struct Locked(PathBuf);

impl Locked {
    fn new(dir: &Path) -> Self {
        let done = Command::new("icacls").arg(dir).args(["/deny", "*S-1-1-0:(RD)"]).output().expect("icacls");
        assert!(done.status.success() && fs::read_dir(dir).is_err());
        Self(dir.to_path_buf())
    }
}

impl Drop for Locked {
    fn drop(&mut self) {
        let _ = Command::new("icacls").arg(&self.0).arg("/reset").output();
    }
}

#[test]
fn a_folder_that_cannot_be_read_is_not_an_empty_one() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let app = app(tmp.path());
    let time = app.folder("Time");
    let inside = app.open(&time, "Presentism", TIME);
    let copy = app.library.join("Presentism.md");
    {
        let _locked = Locked::new(&time);
        fs::remove_file(&inside.path).expect("nobody can tell");
        fs::write(&copy, TIME).expect("the same text elsewhere");
        let shelf = app.shelf();
        let e = essay(&shelf, inside.id);
        assert!(e.exists && e.path == inside.path && e.folder.is_some(), "{e:?}");
        assert_ne!(at(&shelf, &copy).id, inside.id);
    }
    assert!(!essay(&app.shelf(), inside.id).exists, "now it can be told");

    // The whole folder for essays is away: an error, not an empty list, and nothing is made in its place.
    let away = tmp.path().join("away");
    fs::rename(&app.library, &away).expect("away");
    block_on(app.api.shelf()).expect_err("out of reach");
    block_on(app.api.save_doc(inside.id, "Later words.".into(), SaveReason::Autosave)).expect_err("out of reach");
    assert!(!app.library.exists());
    fs::rename(&away, &app.library).expect("back");
    assert_eq!(app.shelf().essays.len(), 2);
    app.stop();
}

#[test]
fn saving_while_its_folder_gets_another_name_leaves_one_file() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let app = app(tmp.path());
    let mut dir = app.folder("Round 0");
    let doc = app.open(&dir, "Presentism", TIME).id;
    for n in 1..=12 {
        let last = format!("{TIME} {n}");
        let before = app.api.save_doc(doc, format!("{TIME} before {n}"), SaveReason::Autosave);
        let rename = app.api.rename_path(dir.clone(), format!("Round {n}"));
        let look = app.api.shelf();
        let after = app.api.save_doc(doc, last.clone(), SaveReason::Autosave);
        block_on(before).expect("saved");
        dir = block_on(rename).expect("renamed");
        block_on(look).expect("looked");
        assert_eq!(block_on(after).expect("saved").meta.path.parent(), Some(dir.as_path()));
        assert_eq!(files(&app.library), [dir.join("Presentism.md")]);
        assert_eq!(fs::read_to_string(dir.join("Presentism.md")).expect("read"), last);
    }
    let shelf = app.shelf();
    assert_eq!((shelf.folders.len(), shelf.essays.len()), (1, 1));
    app.stop();
}

#[test]
fn an_essay_is_saved_also_when_its_folder_is_gone() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let app = app(tmp.path());
    let time = app.folder("Time");
    let open = app.open(&time, "Presentism", TIME);
    let draft = DocId::new();
    block_on(app.api.draft_in(draft, time.clone())).expect("noted");
    fs::remove_dir_all(&time).expect("deleted in Explorer");

    // A draft has no place to keep to. The open essay has.
    let made = block_on(app.api.save_new_doc(draft, "Begun in it.".into(), SaveReason::Autosave)).expect("saved");
    assert_eq!(made.meta.path.parent(), Some(app.library.as_path()));
    let again = format!("{TIME} Still here.");
    assert_eq!(app.save(open.id, &again).path, open.path);
    assert_eq!(fs::read_to_string(&open.path).expect("read"), again);
    app.stop();
}

#[test]
fn files_put_in_the_folder_become_essays() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let first = app(tmp.path());
    let newest = first.open(&first.library, "Written here", "Ours.").id;
    let time = first.library.join("Time");
    for dir in [time.join("Deep"), time.join(".obsidian"), first.library.join("Pictures")] {
        fs::create_dir_all(dir).expect("folders");
    }
    fs::write(time.join("Deep").join("Reefs.md"), REEFS).expect("write");
    fs::write(time.join(".obsidian").join("theirs.md"), "Not an essay.").expect("write");
    fs::write(first.library.join("Pictures").join("a.png"), "png").expect("write");
    // As one that is only in the cloud looks.
    let far = time.join("Far away.md");
    fs::write(&far, "Zanzibar").expect("write");
    assert!(Command::new("attrib").arg("+O").arg(&far).output().is_ok_and(|o| o.status.success()));
    let blank = time.join("Untitled.md");
    let file = fs::File::create(&blank).expect("write");
    file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000)).expect("an old file");
    drop(file);

    let shelf = first.shelf();
    let folders: Vec<_> = shelf.folders.iter().map(|f| (f.name.as_str(), f.parent, f.only_other_files)).collect();
    assert_eq!(folders, [("Pictures", None, true), ("Time", None, false), ("Deep", Some(1), false)]);
    let titles: Vec<_> = shelf.essays.iter().map(|e| (e.title.as_str(), e.folder)).collect();
    assert_eq!(titles.len(), 4, "{titles:?}");
    assert_eq!(titles.last(), Some(&("Untitled", Some(1))), "the oldest file is the last");
    let reefs = at(&shelf, &time.join("Deep").join("Reefs.md")).id;
    assert!(shelf.essays.iter().any(|e| e.id == newest && e.folder.is_none()));

    // Its text is found without anybody opening it.
    let started = Instant::now();
    while !block_on(first.api.search_everything("Belize".into(), 10))
        .expect("searched")
        .iter()
        .any(|h| h.kind == SearchHitKind::Doc(reefs))
    {
        assert!(started.elapsed() < Duration::from_secs(20), "the text was never read");
        std::thread::sleep(Duration::from_millis(20));
    }
    let hits = block_on(first.api.search_everything("Zanzibar".into(), 10)).expect("searched");
    assert!(hits.is_empty() && at(&shelf, &far).title == "Far away", "it was downloaded: {hits:?}");

    // A blank one that another program made is not put away when it is closed.
    let theirs = at(&shelf, &blank).id;
    block_on(first.api.open_essay(theirs)).expect("opened");
    block_on(first.api.close_doc(theirs, None, None)).expect("closed");
    assert!(blank.is_file());
    first.stop();

    let again = app(tmp.path());
    assert_eq!(again.shelf(), shelf, "a second look, and a second start, find nothing new");
    again.stop();
}
