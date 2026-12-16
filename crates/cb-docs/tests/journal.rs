//! The recovery journal: write, pending, read, clear, and moved() after a rename and a Save As.

use std::fs::{self, File};
use std::path::Path;
use std::time::{Duration, SystemTime};

use cb_docs::{Library, RecoveryJournal};
use cb_types::{DocId, Timestamp};

const HOUR: Duration = Duration::from_secs(3600);

fn set_mtime(path: &Path, t: SystemTime) {
    File::options()
        .write(true)
        .open(path)
        .expect("open for times")
        .set_modified(t)
        .expect("set mtime");
}

fn setup() -> (tempfile::TempDir, Library, RecoveryJournal) {
    let dir = tempfile::tempdir().expect("temp dir");
    let lib_root = dir.path().join("Library");
    fs::create_dir(&lib_root).expect("library dir");
    let lib = Library::open(lib_root).expect("library");
    let journal = RecoveryJournal::open(dir.path().join("data").join("recovery")).expect("journal");
    (dir, lib, journal)
}

#[test]
fn open_creates_the_folder() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("a").join("recovery");
    let journal = RecoveryJournal::open(path.clone()).expect("open");
    assert!(path.is_dir());
    assert_eq!(journal.dir(), path);
    assert!(journal.pending().expect("pending").is_empty());
}

#[test]
fn a_journal_newer_than_its_file_is_pending_until_cleared() {
    let (_dir, lib, journal) = setup();
    let doc = DocId::new();
    let path = lib.create(lib.root(), "Essay").expect("create");
    lib.write_atomic(&path, "saved text\n").expect("save");
    set_mtime(&path, SystemTime::now() - HOUR);

    journal
        .write(doc, &path, "saved text\nand unsaved words\n")
        .expect("journal");
    assert_eq!(
        journal.read(doc).expect("read").as_deref(),
        Some("saved text\nand unsaved words\n")
    );
    let pending = journal.pending().expect("pending");
    assert_eq!(pending.len(), 1);
    let item = &pending[0];
    assert_eq!(item.doc, doc);
    assert_eq!(item.path, path);
    assert_eq!(item.journal_text, "saved text\nand unsaved words\n");
    let file_time = item.file_time.expect("the file exists");
    assert!(item.journal_time > file_time);
    assert!(item.journal_time > Timestamp::now() - jiff::SignedDuration::from_secs(600));

    // Journaling again replaces the text.
    journal.write(doc, &path, "v2").expect("journal again");
    assert_eq!(journal.read(doc).expect("read").as_deref(), Some("v2"));
    assert_eq!(journal.pending().expect("pending")[0].journal_text, "v2");

    // A successful save clears it; clearing twice is fine.
    journal.clear(doc).expect("clear");
    journal.clear(doc).expect("clear again");
    assert_eq!(journal.read(doc).expect("read"), None);
    assert!(journal.pending().expect("pending").is_empty());
    let leftovers: Vec<_> = fs::read_dir(journal.dir())
        .expect("read_dir")
        .filter_map(Result::ok)
        .map(|e| e.file_name())
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

#[test]
fn a_journal_older_than_its_file_is_pending_only_while_their_texts_differ() {
    let (_dir, lib, journal) = setup();
    let doc = DocId::new();
    let path = lib.create(lib.root(), "Saved later").expect("create");
    journal
        .write(doc, &path, "old unsaved text\n")
        .expect("journal");
    // The file changed after the journal (OneDrive brought in an edit from another PC, another editor): the unsaved
    // words are still offered, with the file's time for the Diff dialog.
    lib.write_atomic(&path, "edited elsewhere\n")
        .expect("outside edit");
    set_mtime(&path, SystemTime::now() + HOUR);
    let pending = journal.pending().expect("pending");
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].journal_text, "old unsaved text\n");
    let file_time = pending[0].file_time.expect("the file exists");
    assert!(pending[0].journal_time < file_time);

    // The file was saved with the journal's text (in its own line endings) and the journal was not cleared: nothing
    // to recover, so it is not offered.
    fs::write(&path, b"old unsaved text\r\n").expect("saved");
    set_mtime(&path, SystemTime::now() + HOUR);
    assert!(journal.pending().expect("pending").is_empty());
    // The journal itself is still there until cleared.
    assert_eq!(
        journal.read(doc).expect("read").as_deref(),
        Some("old unsaved text\n")
    );
}

/// The quit and panic flush (`fsx::Retry::None`) never waits: a journal another process holds fails at once, and
/// the next attempt succeeds once it is free.
#[test]
fn write_with_no_retry_fails_at_once_on_a_held_journal() {
    use std::os::windows::fs::OpenOptionsExt as _;
    use std::time::Instant;

    use cb_settings::fsx::Retry;

    let (_dir, lib, journal) = setup();
    let doc = DocId::new();
    let path = lib.root().join("Held.md");
    journal.write(doc, &path, "first").expect("journal");
    // Held without FILE_SHARE_DELETE (FILE_SHARE_READ | FILE_SHARE_WRITE), so it cannot be replaced.
    let held = File::options()
        .read(true)
        .share_mode(0x1 | 0x2)
        .open(journal.dir().join(format!("{doc}.md")))
        .expect("hold");
    let started = Instant::now();
    let result = journal.write_with(doc, &path, "flushed", Retry::None);
    let took = started.elapsed();
    assert!(result.is_err(), "the held journal cannot be replaced");
    assert!(
        took < Duration::from_millis(1000),
        "Retry::None must not sleep (took {took:?}; Retry::Standard sleeps 1.6 s)"
    );
    drop(held);
    journal
        .write_with(doc, &path, "flushed", Retry::None)
        .expect("free again");
    assert_eq!(journal.read(doc).expect("read").as_deref(), Some("flushed"));
    let pending = journal.pending().expect("pending");
    assert_eq!(pending[0].path, path);
}

#[test]
fn a_missing_file_has_no_file_time() {
    let (_dir, lib, journal) = setup();
    let doc = DocId::new();
    let path = lib.root().join("Never saved.md");
    journal
        .write(doc, &path, "text of a new document")
        .expect("journal");
    let pending = journal.pending().expect("pending");
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].path, path);
    assert_eq!(pending[0].file_time, None);
}

#[test]
fn moved_follows_a_rename_and_a_save_as() {
    let (dir, lib, journal) = setup();
    let doc = DocId::new();
    let path = lib.create(lib.root(), "Draft").expect("create");
    set_mtime(&path, SystemTime::now() - HOUR);
    journal.write(doc, &path, "unsaved").expect("journal");

    // Rename: the journal now points at the new name.
    let renamed = lib.rename(&path, "Final").expect("rename");
    journal.moved(doc, &renamed).expect("moved");
    let pending = journal.pending().expect("pending");
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].path, renamed);
    assert!(pending[0].file_time.is_some());

    // Save As outside the library: the new file was written, then the journal moved.
    let elsewhere = dir.path().join("Exports").join("Final copy.md");
    fs::create_dir_all(elsewhere.parent().expect("parent")).expect("dir");
    lib.write_atomic(&elsewhere, "saved elsewhere")
        .expect("save as");
    set_mtime(&elsewhere, SystemTime::now() - HOUR);
    journal.moved(doc, &elsewhere).expect("moved");
    let pending = journal.pending().expect("pending");
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].path, elsewhere);
    assert_eq!(pending[0].journal_text, "unsaved");

    // Later journal writes keep the new path.
    journal.write(doc, &elsewhere, "more").expect("journal");
    assert_eq!(journal.pending().expect("pending")[0].path, elsewhere);

    // A document without a journal gets no sidecar.
    let other = DocId::new();
    journal
        .moved(other, &elsewhere)
        .expect("moved without journal");
    assert_eq!(journal.read(other).expect("read"), None);
    assert_eq!(journal.pending().expect("pending").len(), 1);
}

#[test]
fn pending_is_newest_first_and_ignores_foreign_files() {
    let (_dir, lib, journal) = setup();
    let a = DocId::new();
    let b = DocId::new();
    let pa = lib.root().join("a.md");
    let pb = lib.root().join("b.md");
    journal.write(a, &pa, "a").expect("journal a");
    journal.write(b, &pb, "b").expect("journal b");
    set_mtime(
        &journal.dir().join(format!("{a}.md")),
        SystemTime::now() - HOUR,
    );
    fs::write(journal.dir().join("notes.md"), "not a journal").expect("write");
    fs::write(journal.dir().join("readme.txt"), "x").expect("write");
    let pending = journal.pending().expect("pending");
    let docs: Vec<DocId> = pending.iter().map(|i| i.doc).collect();
    assert_eq!(docs, [b, a]);

    // A journal whose sidecar was lost is still offered (its text is the point), without a path.
    fs::remove_file(journal.dir().join(format!("{a}.path"))).expect("remove sidecar");
    let pending = journal.pending().expect("pending");
    let lost = pending.iter().find(|i| i.doc == a).expect("still pending");
    assert_eq!(lost.path, Path::new(""));
    assert_eq!(lost.journal_text, "a");
}
