//! `fsx` against real files (DESIGN §12 cb-settings): ReplaceFileW for existing targets, MoveFileExW for new ones,
//! retries while another handle holds the target without FILE_SHARE_DELETE, and `Retry::None` making one attempt
//! without sleeping.

use std::fs::{self, File, OpenOptions};
use std::os::windows::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use cb_settings::fsx::{self, Retry};
use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE};

fn tmp_of(path: &Path) -> PathBuf {
    let mut name = path.file_name().expect("file name").to_os_string();
    name.push(".cb-tmp");
    path.with_file_name(name)
}

/// Opens `path` the way an antivirus scanner or sync client might: readable and writable by others, but not
/// deletable or replaceable (no FILE_SHARE_DELETE).
fn hold(path: &Path) -> File {
    OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .open(path)
        .expect("open the target without FILE_SHARE_DELETE")
}

/// Holds `path` on another thread until the returned sender is used (or dropped), or until `for_at_most` passes.
fn hold_on_thread(
    path: &Path,
    for_at_most: Duration,
) -> (mpsc::Sender<()>, thread::JoinHandle<()>) {
    let path = path.to_path_buf();
    let (ready_tx, ready_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let handle = thread::spawn(move || {
        let file = hold(&path);
        ready_tx.send(()).expect("signal");
        let _ = release_rx.recv_timeout(for_at_most);
        drop(file);
    });
    ready_rx.recv().expect("holder is ready");
    (release_tx, handle)
}

#[test]
fn creates_a_new_file_and_replaces_an_existing_one() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("notes.md");
    fsx::atomic_write(&path, b"first").expect("create");
    assert_eq!(fs::read(&path).expect("read"), b"first");
    fsx::atomic_write(&path, b"second, longer than the first").expect("replace");
    assert_eq!(
        fs::read(&path).expect("read"),
        b"second, longer than the first"
    );
    fsx::atomic_write(&path, b"").expect("empty");
    assert!(fs::read(&path).expect("read").is_empty());
    assert!(
        !tmp_of(&path).exists(),
        "no temp file is left after success"
    );
}

/// ReplaceFileW keeps what MoveFileExW would lose, for example an alternate data stream on the target (§4.3: an
/// existing target keeps its identity).
#[test]
fn replacing_an_existing_file_keeps_its_alternate_data_streams() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("essay.md");
    fs::write(&path, b"old").expect("write");
    let stream = PathBuf::from(format!("{}:cb.meta", path.display()));
    fs::write(&stream, b"zone info").expect("write an alternate data stream (NTFS)");

    fsx::atomic_write(&path, b"new").expect("replace");
    assert_eq!(fs::read(&path).expect("read"), b"new");
    assert_eq!(
        fs::read(&stream).expect("the stream survived the replace"),
        b"zone info"
    );
}

#[test]
fn replace_with_retry_moves_a_prepared_temp_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let dst = dir.path().join("draft.json");
    let tmp = dir.path().join("draft.json.cb-tmp");
    fs::write(&tmp, b"{\"v\":1}").expect("write");
    fsx::replace_with_retry(&tmp, &dst, Retry::None).expect("new target");
    assert!(!tmp.exists());
    fs::write(&tmp, b"{\"v\":1,\"x\":2}").expect("write");
    fsx::replace_with_retry(&tmp, &dst, Retry::Standard).expect("existing target");
    assert_eq!(fs::read(&dst).expect("read"), b"{\"v\":1,\"x\":2}");
    assert!(!tmp.exists());
}

#[test]
fn a_target_held_for_300_ms_is_replaced_after_retries() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("settings.json");
    fs::write(&path, b"old").expect("write");
    let (_release, holder) = hold_on_thread(&path, Duration::from_millis(300));

    let started = Instant::now();
    fsx::atomic_write(&path, b"new").expect("succeeds once the holder lets go");
    let elapsed = started.elapsed();
    holder.join().expect("holder");

    assert_eq!(fs::read(&path).expect("read"), b"new");
    assert!(!tmp_of(&path).exists());
    assert!(
        elapsed >= Duration::from_millis(150),
        "the first attempts must have failed and waited: {elapsed:?}"
    );
    assert!(elapsed < Duration::from_millis(1600), "{elapsed:?}");
}

#[test]
fn a_target_held_longer_than_the_retries_fails_cleanly() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("settings.json");
    fs::write(&path, b"old content").expect("write");
    // Held "for 5 s": released by the test once the write has given up (keeps the test fast).
    let (release, holder) = hold_on_thread(&path, Duration::from_secs(5));

    let started = Instant::now();
    let err =
        fsx::atomic_write(&path, b"new content").expect_err("held for the whole retry window");
    let elapsed = started.elapsed();
    release.send(()).expect("release");
    holder.join().expect("holder");

    // ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION or one of ReplaceFileW's own codes: an
    // error the retry loop treats as "held by another process".
    assert!(
        matches!(err.raw_os_error(), Some(5 | 32 | 33 | 1175 | 1176 | 1177)),
        "a retried sharing error is returned: {err:?}"
    );
    assert!(
        elapsed >= Duration::from_millis(1500),
        "six retries with backoff (1575 ms of waits): {elapsed:?}"
    );
    assert!(elapsed < Duration::from_secs(4), "{elapsed:?}");
    assert_eq!(
        fs::read(&path).expect("read"),
        b"old content",
        "old content intact"
    );
    assert_eq!(
        fs::read(tmp_of(&path)).expect("the temp file is left for the next attempt"),
        b"new content"
    );

    // The next attempt, once the file is free, succeeds and cleans up.
    fsx::atomic_write(&path, b"newer content").expect("free now");
    assert_eq!(fs::read(&path).expect("read"), b"newer content");
    assert!(!tmp_of(&path).exists());
}

#[test]
fn retry_none_fails_after_one_attempt_without_sleeping() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("recovery.md");
    fs::write(&path, b"journal").expect("write");
    let _held = hold(&path);
    let tmp = tmp_of(&path);
    fs::write(&tmp, b"flushed text").expect("write temp");

    // The replace step alone: one ReplaceFileW (and no sleep) is well under 5 ms. The best of a few runs is used so
    // a context switch on a busy machine does not fail the test.
    let best = (0..5)
        .map(|_| {
            let started = Instant::now();
            let result = fsx::replace_with_retry(&tmp, &path, Retry::None);
            let elapsed = started.elapsed();
            assert!(result.is_err(), "held target");
            elapsed
        })
        .min()
        .unwrap_or_default();
    assert!(
        best < Duration::from_millis(5),
        "one attempt, no sleep: {best:?}"
    );

    // The whole write (temp file + flush + one replace) stays below the first 25 ms backoff step: no sleep happened.
    let best = (0..3)
        .map(|_| {
            let started = Instant::now();
            let result = fsx::atomic_write_with(&path, b"emergency flush", Retry::None);
            let elapsed = started.elapsed();
            assert!(result.is_err(), "held target");
            elapsed
        })
        .min()
        .unwrap_or_default();
    assert!(best < Duration::from_millis(25), "{best:?}");
    assert_eq!(
        fs::read(&path).expect("read"),
        b"journal",
        "old content intact"
    );
}

#[test]
fn long_paths_work_without_the_long_path_opt_in() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut deep = dir.path().to_path_buf();
    while deep.as_os_str().len() < 300 {
        deep.push("a-rather-long-folder-name-for-a-deep-library");
    }
    fs::create_dir_all(&deep).expect("create deep folders");
    let path = deep.join("essay with spaces.md");
    assert!(path.as_os_str().len() > 260);
    fsx::atomic_write(&path, b"one").expect("create");
    fsx::atomic_write(&path, b"two").expect("replace");
    assert_eq!(fs::read(&path).expect("read"), b"two");
    assert!(!tmp_of(&path).exists());
}
