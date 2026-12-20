//! Bringing notes over from the folders of the product's earlier name (`adopt_previous`), on real databases.

use std::collections::BTreeMap;
use std::fs;
use std::os::windows::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use cb_core::{Adopted, CoreConfig, KillSwitch, adopt_previous, new_recovery_registry, start};
use cb_settings::AppDirs;
use cb_types::{Capture, EntryId, EntryOrigin, EntryQuery, Secrets};
use futures::executor::block_on;

const DB: &str = "commonbook.sqlite3";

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

/// The real core on `dirs`, without Ollama and the network.
fn config(dirs: &AppDirs) -> CoreConfig {
    let mut settings = cb_settings::recommended(dirs);
    settings.models.allow_spawn = false;
    settings.models.ollama_url = Some("http://127.0.0.1:1".into());
    settings.models.embedding = None;
    settings.enrichment.auto_enrich = false;
    settings.network.offline = true;
    CoreConfig {
        dirs: dirs.clone(),
        settings,
        secrets: Secrets::default(),
        worker_threads: 2,
        kill: KillSwitch::new(),
        recovery: new_recovery_registry(dirs),
        env_ollama_host: None,
    }
}

/// Starts the real core on `dirs`, keeps `notes`, and returns every note's title.
fn run_app(dirs: &AppDirs, notes: &[&str]) -> Vec<String> {
    let core = start(config(dirs)).expect("the core starts");
    let api = core.api();
    for text in notes {
        block_on(api.capture(capture(text))).expect("capture");
    }
    let page = block_on(api.query_entries(EntryQuery::default())).expect("query");
    let mut titles: Vec<String> = page.items.iter().map(|e| e.title.clone()).collect();
    titles.sort();
    block_on(api.shutdown(Duration::from_millis(1500))).expect("shutdown");
    core.release_runtime(Duration::from_secs(5));
    titles
}

/// Every file below `dir` with its contents, except SQLite's side files and logs.
fn snapshot(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn walk(dir: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if !p.to_string_lossy().ends_with("-shm") {
                out.insert(p.clone(), fs::read(&p).expect("read"));
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, &mut out);
    out
}

/// A profile where the app ran under its earlier name and has two notes, a setting file and a recovery draft.
fn profile() -> (tempfile::TempDir, AppDirs, Vec<AppDirs>) {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (new, previous) = AppDirs::under(tmp.path());
    let old = &previous[0];
    old.ensure().expect("old folders");
    run_app(old, &["The ship of Theseus", "Grounding is not causation"]);
    fs::write(old.config.join("secrets.bin"), b"opaque").expect("write");
    fs::write(old.recovery.join("draft.md"), "unsaved words").expect("write");
    fs::create_dir_all(old.config.join("themes")).expect("mkdir");
    fs::write(old.config.join("themes").join("mine.json"), b"{}").expect("write");
    (tmp, new, previous)
}

fn brought(adopted: &Adopted) -> u64 {
    match adopted {
        Adopted::BroughtOver { notes, .. } => *notes,
        other => panic!("expected the notes to be brought over, got {other:?}"),
    }
}

/// The database opened the way a running app has it: for writing, shared with everyone.
fn open_like_the_app(dirs: &AppDirs) -> fs::File {
    fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(dirs.data.join(DB))
        .expect("open")
}

/// A file opened so that nobody else can open it (a scanner, a backup tool).
fn hold(file: &Path) -> fs::File {
    fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(file)
        .expect("hold")
}

/// Makes `link` a junction to the existing folder `target` (needs no special rights, unlike a symlink).
fn junction(link: &Path, target: &Path) {
    let made = std::process::Command::new("cmd")
        .args(["/d", "/c", "mklink", "/J"])
        .args([link, target])
        .output()
        .expect("cmd");
    assert!(made.status.success(), "{made:?}");
}

/// Moves the folder `dir` to `target` and leaves a junction in its place.
fn relocate(dir: &Path, target: &Path) {
    fs::rename(dir, target).expect("rename");
    junction(dir, target);
}

#[test]
fn everything_comes_over_once_and_the_old_folders_stay_as_they_were() {
    let (tmp, new, previous) = profile();
    let old = &previous[0];
    let before = snapshot(tmp.path());

    assert_eq!(brought(&adopt_previous(&new, &previous)), 2);

    let after = snapshot(tmp.path());
    for (path, bytes) in &before {
        assert!(after.get(path) == Some(bytes), "{} changed", path.display());
    }
    assert_eq!(
        fs::read(new.config.join("secrets.bin")).expect("read"),
        b"opaque"
    );
    assert!(new.config.join("themes").join("mine.json").is_file());
    assert_eq!(
        fs::read_to_string(new.recovery.join("draft.md")).expect("read"),
        "unsaved words"
    );
    assert!(!new.data.join(format!("{DB}-wal")).exists());

    // The app sees both notes and can add to them; the old folders do not follow.
    let titles = run_app(&new, &["A third note"]);
    assert_eq!(titles.len(), 3, "{titles:?}");
    assert_eq!(run_app(old, &[]).len(), 2);

    // Later starts change nothing, even if the old app is used again.
    run_app(old, &["Written in the old app"]);
    assert_eq!(adopt_previous(&new, &previous), Adopted::Nothing);
    assert_eq!(run_app(&new, &[]).len(), 3);
}

#[test]
fn a_new_install_has_nothing_to_bring_over() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (new, previous) = AppDirs::under(tmp.path());
    assert_eq!(adopt_previous(&new, &previous), Adopted::Nothing);
    assert_eq!(
        fs::read_dir(tmp.path()).expect("read").count(),
        0,
        "no folder is made"
    );
}

#[test]
fn a_damaged_database_is_reported_and_leaves_no_half_copy() {
    let (_tmp, new, previous) = profile();
    let db = previous[0].data.join(DB);
    fs::remove_file(previous[0].data.join(format!("{DB}-wal"))).ok();
    fs::write(&db, vec![0x5A; 40_000]).expect("damage");

    let adopted = adopt_previous(&new, &previous);
    assert!(
        matches!(&adopted, Adopted::Failed { previous: p, .. } if **p == previous[0]),
        "{adopted:?}"
    );
    assert!(!new.data.exists() && !new.config.exists());
    assert!(!new.data.with_extension("incoming").exists());
    assert_eq!(fs::read(&db).expect("read").len(), 40_000);
}

#[test]
fn an_interrupted_move_is_started_again() {
    let (_tmp, new, previous) = profile();
    // What a power cut can leave: partial copies, and the config already in place but no data.
    let half = new.data.with_extension("incoming");
    fs::create_dir_all(&half).expect("mkdir");
    fs::write(half.join(DB), b"half a database").expect("write");
    fs::create_dir_all(&new.config).expect("mkdir");
    fs::write(new.config.join("secrets.bin"), b"half").expect("write");
    // And a first start that got as far as writing a log.
    fs::create_dir_all(&new.logs).expect("mkdir");
    fs::write(new.logs.join("common.log"), b"log").expect("write");

    assert_eq!(brought(&adopt_previous(&new, &previous)), 2);
    assert_eq!(
        fs::read(new.config.join("secrets.bin")).expect("read"),
        b"opaque"
    );
    assert!(!half.exists());
    assert_eq!(run_app(&new, &[]).len(), 2);
    // Nothing that was there is deleted, only set aside.
    let parent = new.data.parent().expect("parent");
    let kept = fs::read_dir(parent)
        .expect("read")
        .flatten()
        .find(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("data.before-move-")
        })
        .expect("the earlier data folder is kept");
    assert!(kept.path().join("logs").join("common.log").is_file());
}

#[test]
fn waits_for_the_old_app_to_be_closed() {
    let (_tmp, new, previous) = profile();
    let open = open_like_the_app(&previous[0]);
    assert_eq!(adopt_previous(&new, &previous), Adopted::OldAppRunning);
    assert!(!new.data.exists());
    drop(open);
    assert_eq!(brought(&adopt_previous(&new, &previous)), 2);
}

#[test]
fn two_copies_started_together_move_the_notes_once() {
    let (_tmp, new, previous) = profile();
    let results: Vec<Adopted> = std::thread::scope(|s| {
        let runs: Vec<_> = (0..4)
            .map(|_| s.spawn(|| adopt_previous(&new, &previous)))
            .collect();
        runs.into_iter().map(|r| r.join().expect("join")).collect()
    });
    let moved = results
        .iter()
        .filter(|r| matches!(r, Adopted::BroughtOver { .. }))
        .count();
    let rest = results.iter().filter(|r| **r == Adopted::Nothing).count();
    assert_eq!((moved, rest), (1, 3), "{results:?}");
    assert_eq!(run_app(&new, &[]).len(), 2);
}

#[test]
fn notes_are_not_resurrected_after_the_move() {
    let (_tmp, new, previous) = profile();
    brought(&adopt_previous(&new, &previous));
    for suffix in ["", "-wal", "-shm"] {
        fs::remove_file(new.data.join(format!("{DB}{suffix}"))).ok();
    }
    assert_eq!(adopt_previous(&new, &previous), Adopted::Nothing);
}

#[test]
fn a_program_that_only_reads_the_old_database_is_not_taken_for_the_old_app() {
    let (_tmp, new, previous) = profile();
    let _reader = fs::File::open(previous[0].data.join(DB)).expect("open");
    assert_eq!(brought(&adopt_previous(&new, &previous)), 2);
}

/// Runs `meanwhile` while a move is held up: by `held` being open, from the moment `reached` exists.
fn during_the_move(
    (new, previous): (&AppDirs, &[AppDirs]),
    held: &Path,
    reached: &Path,
    meanwhile: impl FnOnce(),
) -> Adopted {
    let held = hold(held);
    std::thread::scope(|s| {
        let running = s.spawn(|| adopt_previous(new, previous));
        while !reached.exists() {
            assert!(
                !running.is_finished(),
                "the move ended before {}",
                reached.display()
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        meanwhile();
        drop(held);
        running.join().expect("join")
    })
}

#[test]
fn the_old_app_started_during_the_move_stops_it() {
    let (_tmp, new, previous) = profile();
    let old = &previous[0];
    let mut app = None;
    let adopted = during_the_move(
        (&new, &previous),
        &old.recovery.join("draft.md"),
        &new.data.with_extension("incoming").join("recovery"),
        || app = Some(open_like_the_app(old)),
    );
    assert_eq!(adopted, Adopted::OldAppRunning);
    assert!(!new.data.exists() && !new.config.exists());
    drop(app);

    run_app(old, &["Written after the first try"]);
    assert_eq!(brought(&adopt_previous(&new, &previous)), 3);
}

#[test]
fn a_note_written_in_the_old_app_during_the_copy_is_not_left_behind() {
    let (_tmp, new, previous) = profile();
    let old = &previous[0];
    // The database is already copied when the old app is opened, used and closed again.
    let adopted = during_the_move(
        (&new, &previous),
        &old.recovery.join("draft.md"),
        &new.data.with_extension("incoming").join("recovery"),
        || assert_eq!(run_app(old, &["Written during the copy"]).len(), 3),
    );
    assert_eq!(adopted, Adopted::OldAppRunning);
    assert!(!new.data.exists() && !new.config.exists());
    assert_eq!(brought(&adopt_previous(&new, &previous)), 3);
}

#[test]
fn a_note_written_in_the_old_app_before_the_last_step_is_not_left_behind() {
    let (_tmp, new, previous) = profile();
    let old = &previous[0];
    // Everything is copied; only an earlier settings folder that is still in use holds up the end.
    fs::create_dir_all(&new.config).expect("mkdir");
    let other = new.config.join("other.json");
    fs::write(&other, b"{}").expect("write");
    let adopted = during_the_move(
        (&new, &previous),
        &other,
        &new.data
            .with_extension("incoming")
            .join("brought-over.json"),
        || {
            // Past the first check, so that only the second one can notice.
            std::thread::sleep(Duration::from_millis(300));
            assert_eq!(run_app(old, &["Written at the last moment"]).len(), 3);
        },
    );
    assert_eq!(adopted, Adopted::OldAppRunning);
    assert!(!new.data.exists());
    assert_eq!(brought(&adopt_previous(&new, &previous)), 3);
}

#[test]
fn settings_that_cannot_be_put_in_place_keep_the_notes_back_too() {
    let (_tmp, new, previous) = profile();
    // A first start left a settings folder, and another program has a file in it open.
    fs::create_dir_all(&new.config).expect("mkdir");
    let other = new.config.join("other.json");
    fs::write(&other, b"{}").expect("write");
    let held = hold(&other);
    let adopted = adopt_previous(&new, &previous);
    assert!(matches!(adopted, Adopted::Failed { .. }), "{adopted:?}");
    assert!(!new.data.exists(), "notes without their settings");
    drop(held);
    assert_eq!(brought(&adopt_previous(&new, &previous)), 2);
    assert!(new.config.join("secrets.bin").is_file());
}

#[test]
fn after_a_failure_the_old_folders_are_used_and_everything_comes_over_later() {
    let (_tmp, new, previous) = profile();
    let held = hold(&previous[0].recovery.join("draft.md"));
    let Adopted::Failed { previous: used, .. } = adopt_previous(&new, &previous) else {
        panic!("a file that cannot be read fails the move");
    };
    assert!(!new.data.exists() && !new.config.exists());
    drop(held);
    assert_eq!(run_app(&used, &["Written after the failure"]).len(), 3);
    assert_eq!(brought(&adopt_previous(&new, &previous)), 3);
    assert_eq!(run_app(&new, &[]).len(), 3);
}

#[test]
fn folders_that_were_moved_to_another_place_come_over_through_their_junctions() {
    let (tmp, new, previous) = profile();
    let old = &previous[0];
    relocate(&old.recovery, &tmp.path().join("elsewhere-1"));
    relocate(&old.config.join("themes"), &tmp.path().join("elsewhere-2"));
    relocate(&old.data, &tmp.path().join("elsewhere-3"));

    assert_eq!(brought(&adopt_previous(&new, &previous)), 2);
    assert!(new.recovery.join("draft.md").is_file());
    assert!(new.config.join("themes").join("mine.json").is_file());
    // Copies, not links: the old folders can be deleted later.
    assert!(
        !fs::symlink_metadata(&new.recovery)
            .expect("meta")
            .is_symlink()
    );
}

#[test]
fn old_folders_on_a_drive_that_is_missing_are_a_failure_not_an_empty_book() {
    for which in ["product", "data", "config"] {
        let (tmp, new, previous) = profile();
        let old = &previous[0];
        let moved = match which {
            "product" => old.data.parent().expect("parent"),
            "data" => &old.data,
            _ => &old.config,
        };
        let (drive, unplugged) = (tmp.path().join("drive"), tmp.path().join("unplugged"));
        relocate(moved, &drive);
        fs::rename(&drive, &unplugged).expect("unplug");
        let adopted = adopt_previous(&new, &previous);
        assert!(
            matches!(adopted, Adopted::Failed { .. }),
            "{which}: {adopted:?}"
        );
        assert!(!new.data.exists() && !new.config.exists(), "{which}");

        fs::rename(&unplugged, &drive).expect("plug in");
        assert_eq!(brought(&adopt_previous(&new, &previous)), 2, "{which}");
        assert!(new.config.join("secrets.bin").is_file(), "{which}");
    }
}

#[test]
fn a_new_data_folder_on_a_drive_that_is_missing_is_not_replaced_by_the_old_notes() {
    let (tmp, new, previous) = profile();
    brought(&adopt_previous(&new, &previous));
    run_app(&new, &["Only in the new folder"]);
    let (drive, unplugged) = (tmp.path().join("drive"), tmp.path().join("unplugged"));
    relocate(&new.data, &drive);
    fs::rename(&drive, &unplugged).expect("unplug");

    assert_eq!(adopt_previous(&new, &previous), Adopted::Nothing);
    new.ensure()
        .expect_err("the start stops at the missing folder");

    fs::rename(&unplugged, &drive).expect("plug in");
    assert_eq!(run_app(&new, &[]).len(), 3);
}

#[test]
fn a_file_whose_size_in_the_folder_listing_is_out_of_date_is_copied() {
    let (tmp, new, previous) = profile();
    // Windows updates the size in a folder listing lazily: not for a write through another hard link, nor for one that
    // was still open when the power went.
    let file = previous[0].recovery.join("linked.md");
    fs::write(&file, "old").expect("write");
    let other = tmp.path().join("other.md");
    fs::hard_link(&file, &other).expect("link");
    fs::write(&other, "newer and longer").expect("write");

    assert_eq!(brought(&adopt_previous(&new, &previous)), 2);
    assert_eq!(
        fs::read_to_string(new.recovery.join("linked.md")).expect("read"),
        "newer and longer"
    );
}

#[test]
fn read_only_files_come_over_writable_and_keep_their_dates() {
    let (_tmp, new, previous) = profile();
    let name = "backup.sqlite3";
    fs::create_dir_all(&previous[0].backups).expect("mkdir");
    let file = previous[0].backups.join(name);
    fs::write(&file, b"backup").expect("write");
    let taken = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    fs::File::options()
        .write(true)
        .open(&file)
        .and_then(|f| f.set_modified(taken))
        .expect("date");
    let mut rights = fs::metadata(&file).expect("meta").permissions();
    rights.set_readonly(true);
    fs::set_permissions(&file, rights).expect("read-only");

    assert_eq!(brought(&adopt_previous(&new, &previous)), 2);
    let copy = fs::metadata(new.backups.join(name)).expect("meta");
    // The list of backups shows this date.
    assert_eq!(copy.modified().expect("date"), taken);
    assert!(!copy.permissions().readonly());
    assert!(fs::metadata(&file).expect("meta").permissions().readonly());
}

#[test]
fn a_capture_that_was_not_saved_yet_is_added_once_and_the_library_folder_stays() {
    let (tmp, new, previous) = profile();
    let old = &previous[0];
    // The old app was killed after it wrote the journal and before the database.
    cb_store::CaptureJournal::open(&old.capture)
        .and_then(|mut j| j.append(&capture("Caught at the last moment")))
        .expect("journal");
    let library = tmp.path().join("My essays");
    let mut settings = cb_settings::recommended(old);
    settings.library_dir.clone_from(&library);
    cb_settings::SettingsStore::new(old)
        .save(&settings)
        .expect("save");

    assert_eq!(brought(&adopt_previous(&new, &previous)), 2);
    for dirs in [&new, &new, old, old] {
        assert_eq!(run_app(dirs, &[]).len(), 3, "{}", dirs.data.display());
    }
    let settings = cb_settings::SettingsStore::new(&new)
        .load_or_default()
        .expect("load");
    assert_eq!(settings.library_dir, library);
}
