use std::sync::Arc;

use cb_store::{Store, StoreOptions};
use cb_types::{Capture, EntryId, EntryOrigin, Settings};
use jiff::SignedDuration;
use jiff::civil::date;

use super::*;
use crate::{CoreConfig, KillSwitch, StartError, new_recovery_registry};

struct Place {
    dir: tempfile::TempDir,
    dirs: AppDirs,
    library: PathBuf,
}

fn place() -> Place {
    let dir = tempfile::tempdir().expect("tempdir");
    let dirs = AppDirs::under(dir.path()).0;
    let library = dir.path().join("Essays");
    for d in [&dirs.data, &dirs.config, &library] {
        fs::create_dir_all(d).expect("mkdir");
    }
    Place { dir, dirs, library }
}

impl Place {
    fn db(&self) -> PathBuf {
        self.dirs.data.join(DB_FILE)
    }

    fn essay(&self, name: &str, text: &str) -> PathBuf {
        let path = self.library.join(name);
        fs::create_dir_all(path.parent().expect("dir")).expect("mkdir");
        fs::write(&path, text).expect("write");
        path
    }

    /// Starts the real core, offline and with no model server to be found.
    fn start(&self) -> Result<(crate::CoreHandle, Arc<Core>), StartError> {
        let mut settings = Settings { library_dir: self.library.clone(), ..Settings::default() };
        settings.models.allow_spawn = false;
        settings.models.ollama_url = Some("http://127.0.0.1:1".into());
        settings.models.embedding = None;
        settings.network.offline = true;
        crate::start::start_core(CoreConfig {
            dirs: self.dirs.clone(),
            settings,
            secrets: cb_settings::Secrets::default(),
            worker_threads: 2,
            kill: KillSwitch::new(),
            recovery: new_recovery_registry(&self.dirs),
            env_ollama_host: None,
        }, None)
    }
}

/// Waits as the window does: the core has its own threads.
fn block_on<T>(work: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread().build().expect("runtime").block_on(work)
}

fn capture(text: &str) -> Capture {
    Capture {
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
        enrich: false,
        context: None,
    }
}

async fn add(store: &Store, c: Capture) {
    store.entries().create_from_capture(c, 0, cb_types::EntryKind::Thought, "Title".into()).await.expect("note");
}

/// Adds a note to the database as the running app does.
fn write_note(db: &Path, text: &str) -> EntryId {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("runtime");
    rt.block_on(async {
        let store = Store::open(db, StoreOptions::default()).expect("open");
        let c = capture(text);
        let id = c.id;
        add(&store, c).await;
        store.close(Duration::from_secs(10)).await.expect("close");
        id
    })
}

fn notes(db: &Path) -> Vec<String> {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("runtime");
    rt.block_on(async {
        let store = Store::open(db, StoreOptions::default()).expect("open");
        let all = store.entries().query(cb_types::EntryQuery::default()).await.expect("query").items;
        let mut out = Vec::new();
        for e in all {
            let note = store.entries().detail(e.id).await.expect("detail").expect("note");
            out.push(note.originals[0].text.clone());
        }
        store.close(Duration::from_secs(10)).await.expect("close");
        out.sort();
        out
    })
}

fn files(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = fs::read_dir(dir)
        .expect("read")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    out.sort();
    out
}

fn at(text: &str) -> Timestamp {
    text.parse().expect("time")
}

#[test]
fn a_restore_brings_everything_back_and_overwrites_nothing() {
    let p = place();
    write_note(&p.db(), "first thought");
    let same = p.essay("Same.md", "the same");
    let gone = p.essay("Folder/Gone.md", "still wanted");
    let edited = p.essay("On boredom.md", "the older words");
    fs::write(p.dirs.config.join("settings.json"), "{\"then\": true}").expect("settings");
    let made = make(&p.dirs, &p.library, BackupKind::Daily, at("2026-12-01T12:00:00Z")).expect("backup");
    assert!(made.essays);

    write_note(&p.db(), "second thought");
    fs::remove_file(&gone).expect("remove");
    fs::write(&edited, "newer words").expect("edit");
    let newer = p.essay("Newer.md", "written since");
    fs::write(p.dirs.config.join("settings.json"), "{\"now\": true}").expect("settings");

    assert_eq!(restore_if_asked(&p.dirs, &p.library), AtStart::Nothing);
    ask(&p.dirs, Some(made.id.clone())).expect("ask");
    let AtStart::Done(done) = restore_if_asked(&p.dirs, &p.library) else { panic!("not restored") };
    assert_eq!((done.essays_back, done.essays_beside, done.essays_failed), (1, 1, 0));
    assert_eq!(notes(&p.db()), ["first thought"]);
    assert_eq!(fs::read_to_string(&same).expect("same"), "the same");
    assert_eq!(fs::read_to_string(&gone).expect("gone"), "still wanted");
    assert_eq!(fs::read_to_string(&edited).expect("edited"), "newer words", "nothing is overwritten");
    assert_eq!(fs::read_to_string(&newer).expect("newer"), "written since");
    let beside = p.library.join("On boredom (backup from 2026-12-01).md");
    assert_eq!(fs::read_to_string(&beside).expect("beside"), "the older words");
    let settings = fs::read_to_string(p.dirs.config.join("settings.json")).expect("settings");
    assert_eq!(settings, "{\"now\": true}", "the present settings stay");

    // What was there is a backup of its own, and can be gone back to the same way.
    assert_eq!(restore_if_asked(&p.dirs, &p.library), AtStart::Nothing, "asked for once, done once");
    let all = list(&p.dirs.backups);
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].kind, BackupKind::BeforeRestore);
    let back = restore_backup(&p.dirs, &p.library, &all[0].id).expect("back again");
    assert_eq!(back.essays_back, 0);
    assert_eq!(notes(&p.db()), ["first thought", "second thought"]);
    assert_eq!(fs::read_to_string(&edited).expect("edited"), "newer words");
    // Doing it again finds the older version beside its essay already.
    let again = restore_backup(&p.dirs, &p.library, &made.id).expect("again");
    assert_eq!((again.essays_back, again.essays_beside), (0, 0));
    let left = files(&p.dirs.data);
    assert!(!left.iter().any(|f| f.contains("restoring") || f.contains("replaced") || f == ASKED), "{left:?}");
}

#[test]
fn a_backup_that_is_damaged_leaves_the_present_notes_alone() {
    let p = place();
    write_note(&p.db(), "present");
    let made = make(&p.dirs, &p.library, BackupKind::Daily, at("2026-12-01T12:00:00Z")).expect("backup");
    let copy = p.dirs.backups.join(&made.id).join(DB_FILE);
    let mut bytes = fs::read(&copy).expect("read");
    let middle = bytes.len() / 2;
    bytes[middle..].fill(0x5a);
    fs::write(&copy, bytes).expect("damage");
    let before = fs::read(p.db()).expect("db");

    ask(&p.dirs, Some(made.id)).expect("ask");
    assert!(matches!(restore_if_asked(&p.dirs, &p.library), AtStart::Failed(_)));
    assert_eq!(fs::read(p.db()).expect("db"), before);
    assert_eq!(notes(&p.db()), ["present"]);
    assert_eq!(restore_if_asked(&p.dirs, &p.library), AtStart::Nothing, "a failed restore is not tried at every start");
    for odd in ["", "..", r"..\..\Essays", "C:\\", "no such backup"] {
        assert!(restore_backup(&p.dirs, &p.library, odd).is_err(), "{odd}");
    }
    assert_eq!(notes(&p.db()), ["present"]);
}

/// The write-ahead log of the present database must neither be lost nor end up beside the restored one.
#[test]
fn notes_still_in_the_log_are_in_the_backup_before_a_restore() {
    let p = place();
    write_note(&p.db(), "old");
    let made = make(&p.dirs, &p.library, BackupKind::Daily, at("2026-12-01T12:00:00Z")).expect("backup");
    // A crash leaves the -wal with the newest notes in it.
    let crashed = p.dir.path().join("crashed");
    fs::create_dir_all(&crashed).expect("mkdir");
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("runtime");
    rt.block_on(async {
        let store = Store::open(&p.db(), StoreOptions::default()).expect("open");
        add(&store, capture("only in the log")).await;
        for s in ["", "-wal"] {
            let from = with_suffix(&p.db(), s);
            fs::copy(&from, crashed.join(from.file_name().expect("name"))).expect("copy");
        }
        store.close(Duration::from_secs(10)).await.expect("close");
    });
    for s in ["", "-wal", "-shm"] {
        let to = with_suffix(&p.db(), s);
        let _ = fs::remove_file(&to);
        let _ = fs::copy(crashed.join(to.file_name().expect("name")), &to);
    }
    assert!(size(&with_suffix(&p.db(), "-wal")) > 0);

    restore_backup(&p.dirs, &p.library, &made.id).expect("restore");
    assert_eq!(notes(&p.db()), ["old"]);
    let before = &list(&p.dirs.backups)[0];
    assert_eq!(before.kind, BackupKind::BeforeRestore);
    restore_backup(&p.dirs, &p.library, &before.id.clone()).expect("back");
    assert_eq!(notes(&p.db()), ["old", "only in the log"]);
}

#[test]
fn a_database_that_cannot_be_opened_is_kept_and_replaced() {
    let p = place();
    write_note(&p.db(), "safe in the backup");
    let older = make(&p.dirs, &p.library, BackupKind::Daily, at("2026-12-01T12:00:00Z")).expect("backup");
    let newer = make(&p.dirs, &p.library, BackupKind::Daily, at("2026-12-02T12:00:00Z")).expect("backup");
    fs::write(p.dirs.backups.join(&newer.id).join(DB_FILE), b"not a database").expect("damage");
    // The log holds the newest pages until it is written back, and would hide the damage.
    for s in ["-wal", "-shm"] {
        let _ = fs::remove_file(with_suffix(&p.db(), s));
    }
    fs::write(p.db(), b"this is not a database at all, but it is all there is").expect("damage");

    let failed = p.start().map(|_| ());
    assert!(matches!(failed, Err(StartError::Database { .. })), "{failed:?}");
    let best = newest_good_backup(&p.dirs).expect("a good one");
    assert_eq!(best.id, older.id, "the newest one that can be used");
    restore_backup(&p.dirs, &p.library, &best.id).expect("restore");
    assert_eq!(notes(&p.db()), ["safe in the backup"]);
    let kept = files(&p.dirs.data).into_iter().find(|f| f.starts_with("commonbook.replaced-")).expect("kept");
    let kept = fs::read_to_string(p.dirs.data.join(kept)).expect("read");
    assert!(kept.starts_with("this is not a database"), "what could not be backed up is not thrown away");
}

/// What a person sees: go back to a backup, and what was written since is still there.
#[test]
fn after_a_restart_later_notes_and_every_essay_are_there() {
    let p = place();
    p.essay("Known.md", "known");
    let (handle, core) = p.start().expect("start");
    let api = handle.api();
    let said = |text: &str| block_on(api.capture(capture(text))).expect("capture");
    said("before the backup");
    block_on(api.back_up_now()).expect("backup");
    let shown = block_on(api.backups()).expect("backups");
    assert_eq!((shown.list.len(), shown.list[0].kind), (1, BackupKind::ByHand));
    assert_eq!(shown.problem, None);
    said("after the backup");
    let late = block_on(api.new_doc(Some(p.library.clone()), "Written since".into())).expect("essay");
    block_on(api.restore_at_next_start(Some(shown.list[0].id.clone()))).expect("ask");
    assert_eq!(block_on(api.backups()).expect("backups").pending.as_ref(), Some(&shown.list[0].id));
    let _ = block_on(api.shutdown(Duration::from_secs(10)));
    drop(core);
    drop(handle);

    assert!(matches!(restore_if_asked(&p.dirs, &p.library), AtStart::Done(_)));
    let (handle, _core) = p.start().expect("start again");
    let api = handle.api();
    let shown = block_on(api.backups()).expect("backups");
    assert_eq!(shown.pending, None);
    assert!(shown.restored.is_some());
    let all = block_on(api.query_entries(cb_types::EntryQuery::default())).expect("notes");
    assert_eq!(all.items.len(), 2, "the note written after the backup was added again");
    let essays: Vec<PathBuf> =
        block_on(api.recent_docs(0)).expect("essays").into_iter().map(|d| d.meta.path).collect();
    assert!(essays.contains(&late.meta.path), "an essay the backup does not know is listed: {essays:?}");
    assert!(essays.iter().any(|e| e.ends_with("Known.md")), "{essays:?}");
    let _ = block_on(api.shutdown(Duration::from_secs(10)));
    drop(handle);

    // Once: a note removed after that does not come back at every start.
    assert_eq!(add_since(&p.dirs), None);
}

#[test]
fn the_app_makes_the_days_backup_by_itself_and_only_one() {
    let p = place();
    write_note(&p.db(), "a note");
    let (handle, core) = p.start().expect("start");
    let tick = Duration::from_millis(50);
    let rt = tokio::runtime::Runtime::new().expect("runtime");
    rt.spawn(every_day(Arc::downgrade(&core), Duration::ZERO, tick));
    let wait = std::time::Instant::now();
    while list(&p.dirs.backups).is_empty() {
        assert!(wait.elapsed() < Duration::from_secs(20), "no backup");
        std::thread::sleep(tick);
    }
    std::thread::sleep(tick * 8);
    let made = list(&p.dirs.backups);
    assert_eq!((made.len(), made[0].kind), (1, BackupKind::Daily));
    let _ = block_on(handle.api().shutdown(Duration::from_secs(10)));
}

#[test]
fn keeps_seven_days_and_four_weeks() {
    let utc = TimeZone::UTC;
    let start = at("2026-12-18T09:00:00Z");
    // Two a day for ten weeks (the app was reinstalled twice a day, say), newest first.
    let mut all: Vec<BackupView> = (0..140)
        .map(|n| BackupView {
            id: format!("d{n}"),
            kind: BackupKind::Daily,
            taken_at: start - SignedDuration::from_hours(12 * n),
            essays: true,
        })
        .collect();
    let gone = surplus(&all, &utc);
    all.retain(|b| !gone.contains(&b.id));
    let dates: Vec<_> = all.iter().map(|b| b.taken_at.to_zoned_datetime(utc.clone()).date()).collect();
    assert_eq!(
        dates,
        [
            date(2026, 12, 18),
            date(2026, 12, 17),
            date(2026, 12, 16),
            date(2026, 12, 15),
            date(2026, 12, 14),
            date(2026, 12, 13),
            date(2026, 12, 12),
            date(2026, 12, 11),
            date(2026, 12, 6),
            date(2026, 11, 29),
            date(2026, 11, 22),
        ]
    );
    assert!(surplus(&all, &utc).is_empty());
    // Day after day, an older one stays until it is four weeks and a half old.
    for day in 1..60 {
        let taken_at = start + SignedDuration::from_hours(24 * day);
        all.insert(0, BackupView { id: format!("n{day}"), kind: BackupKind::Daily, taken_at, essays: true });
        let gone = surplus(&all, &utc);
        all.retain(|b| !gone.contains(&b.id));
        assert_eq!(all.len(), DAYS + WEEKS, "day {day}");
        let oldest = taken_at.duration_since(all.last().expect("one").taken_at).as_hours() / 24;
        assert!((21..=42).contains(&oldest), "day {day}: {oldest}");
    }

    let of = |kind| {
        (0..8).map(move |n| BackupView { id: format!("{kind:?}{n}"), kind, taken_at: start, essays: true })
    };
    let others: Vec<_> =
        of(BackupKind::ByHand).chain(of(BackupKind::BeforeRestore)).chain(of(BackupKind::BeforeUpdate)).collect();
    assert_eq!(
        surplus(&others, &utc),
        ["ByHand5", "ByHand6", "ByHand7", "BeforeRestore5", "BeforeRestore6", "BeforeRestore7"]
    );
}

#[test]
fn a_new_day_is_due_by_the_clock_on_the_wall() {
    let zone = TimeZone::fixed(jiff::tz::offset(-5));
    let one = |kind| [BackupView { id: "x".into(), kind, taken_at: at("2026-12-18T03:00:00Z"), essays: true }];
    let daily = one(BackupKind::Daily);
    assert!(due(&[], at("2026-12-18T03:00:00Z"), &zone));
    assert!(!due(&daily, at("2026-12-18T04:59:00Z"), &zone), "still the 17th in New York");
    assert!(due(&daily, at("2026-12-18T05:01:00Z"), &zone));
    assert!(!due(&one(BackupKind::ByHand), at("2026-12-18T04:00:00Z"), &zone));
    assert!(due(&one(BackupKind::BeforeRestore), at("2026-12-18T04:00:00Z"), &zone));
}

#[test]
fn an_unfinished_backup_is_not_one() {
    let p = place();
    let work = p.dirs.backups.join(UNFINISHED);
    fs::create_dir_all(&work).expect("mkdir");
    fs::write(work.join(DB_FILE), b"half").expect("write");
    fs::create_dir_all(p.dirs.backups.join("something else")).expect("mkdir");
    assert_eq!(list(&p.dirs.backups), []);
    write_note(&p.db(), "a note");
    let now = Timestamp::now();
    let one = make(&p.dirs, &p.library, BackupKind::ByHand, now).expect("backup");
    let two = make(&p.dirs, &p.library, BackupKind::ByHand, now).expect("the same second");
    assert_ne!(one.id, two.id);
    assert_eq!(list(&p.dirs.backups).len(), 2);
    assert!(!work.exists());
}

#[test]
fn notes_of_an_old_folder_are_added_once() {
    let p = place();
    let old = p.dir.path().join("old PC").join("CommonBook").join("data").join(DB_FILE);
    write_note(&old, "from the old PC");
    let (handle, core) = p.start().expect("start");
    let api = handle.api();
    block_on(api.capture(capture("from this one"))).expect("capture");
    let added = |folder: &str| block_on(api.bring_in_notes(p.dir.path().join(folder)));
    assert_eq!(added("old PC").expect("add").notes, 1);
    assert_eq!(added("old PC").expect("again").notes, 0);
    assert!(added("Essays").expect_err("nothing there").title.contains("No other notes"));
    let all = block_on(api.query_entries(cb_types::EntryQuery::default())).expect("notes");
    assert_eq!(all.items.len(), 2);
    assert!(!p.dirs.data.join("bringing-in").exists());
    let _ = block_on(api.shutdown(Duration::from_secs(10)));
    drop(core);
}
