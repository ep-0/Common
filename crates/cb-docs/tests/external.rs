//! External-change detection against the hash of the bytes saved last.

use std::fs::{self, File};
use std::io;
use std::time::{Duration, SystemTime};

use cb_docs::{Library, content_hash, encode, external_change};

#[test]
fn unchanged_files_report_nothing_and_edits_report_the_disk_text() {
    let dir = tempfile::tempdir().expect("temp dir");
    let lib = Library::open(dir.path().to_path_buf()).expect("library");
    let path = dir.path().join("essay.md");
    fs::write(&path, b"\xEF\xBB\xBFfirst\r\n").expect("write");
    let format = lib.read(&path).expect("read").format;

    // What the app saved last: the encoded bytes.
    lib.write_atomic(&path, "first\nsecond\n").expect("save");
    let saved = content_hash(&encode("first\nsecond\n", format));
    assert_eq!(saved, content_hash(&fs::read(&path).expect("bytes")));
    assert_eq!(external_change(&path, saved).expect("check"), None);
    // Asking again (served from the remembered stamp) is still unchanged.
    assert_eq!(external_change(&path, saved).expect("check"), None);
    // A different saved hash is never hidden by the remembered stamp.
    assert_eq!(
        external_change(&path, saved ^ 1).expect("check").as_deref(),
        Some("first\nsecond\n")
    );

    // Another editor changes the file: the disk text comes back decoded (LF, no BOM).
    fs::write(&path, b"\xEF\xBB\xBFfirst\r\nsecond, edited elsewhere\r\n").expect("edit");
    File::options()
        .write(true)
        .open(&path)
        .expect("open")
        .set_modified(SystemTime::now() + Duration::from_secs(5))
        .expect("touch");
    assert_eq!(
        external_change(&path, saved).expect("check").as_deref(),
        Some("first\nsecond, edited elsewhere\n")
    );

    // After reloading, the new bytes are the baseline.
    let reloaded = content_hash(&fs::read(&path).expect("bytes"));
    assert_eq!(external_change(&path, reloaded).expect("check"), None);
}

/// An outside edit that keeps the size and the modification time (a file system with 2 s timestamps, a tool that
/// restores the time) is still found: a stamp taken right after a write is not trusted.
#[test]
fn an_edit_that_keeps_size_and_time_is_found() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("essay.md");
    fs::write(&path, b"version one\n").expect("write");
    let saved = content_hash(b"version one\n");
    assert_eq!(external_change(&path, saved).expect("check"), None);
    let modified = fs::metadata(&path)
        .expect("meta")
        .modified()
        .expect("mtime");
    fs::write(&path, b"version two\n").expect("same-size edit");
    File::options()
        .write(true)
        .open(&path)
        .expect("open")
        .set_modified(modified)
        .expect("restore the time");
    assert_eq!(
        external_change(&path, saved).expect("check").as_deref(),
        Some("version two\n")
    );
}

#[test]
fn a_missing_file_or_a_folder_is_an_error() {
    let dir = tempfile::tempdir().expect("temp dir");
    let missing = dir.path().join("gone.md");
    assert_eq!(
        external_change(&missing, 0).expect_err("missing").kind(),
        io::ErrorKind::NotFound
    );
    assert!(external_change(dir.path(), 0).is_err());
}

#[test]
fn content_hash_is_xxh3_of_the_bytes() {
    assert_eq!(content_hash(b""), xxhash_rust::xxh3::xxh3_64(b""));
    assert_ne!(content_hash(b"a\n"), content_hash(b"a\r\n"));
}
