//! Adversarial review tests (capture durability). Each test states the behaviour the design requires; a failure is a
//! finding, not a broken test.

use std::time::Duration;

use cb_store::{CaptureJournal, Store, StoreOptions};
use cb_types::{Capture, EntryId, EntryKind, EntryOrigin, Timestamp};

fn capture(text: &str) -> Capture {
    Capture {
        id: EntryId::new(),
        text: text.to_owned(),
        origin: EntryOrigin::QuickCapture,
        kind_hint: None,
        author: None,
        work: None,
        locator: None,
        user_source: None,
        tags: Vec::new(),
        private: false,
        enrich: true,
        context: None,
    }
}

/// §4.4 / §5.2: "restoring a backup and replaying the journal never loses a capture". A capture appended (fsync'd)
/// just before the backup starts, whose DB insert was queued on the writer behind the backup, is not in the backup.
/// `replayable(Some(backup_time))` filters committed records by their *append* time, so it is never offered again.
#[tokio::test]
async fn review_capture_committed_after_backup_survives_restore_and_replay() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db = dir.path().join("commonbook.sqlite3");
    let jdir = dir.path().join("capture");
    let backup = dir.path().join("backups").join("daily.sqlite3");
    let s = Store::open(&db, StoreOptions::default()).expect("open");
    let mut j = CaptureJournal::open(&jdir).expect("journal");

    // The capture is journaled first (the user saw nothing yet) ...
    let c = capture("written while the nightly backup was being taken");
    let seq = j.append(&c).expect("append");
    std::thread::sleep(Duration::from_millis(20));
    // ... then the backup runs on the writer (its time is taken when it starts) ...
    let backup_time = Timestamp::now();
    s.maint().backup_to(backup.clone()).await.expect("backup");
    // ... and only then does the queued insert reach the writer and commit.
    s.entries()
        .create_from_capture(c.clone(), seq, EntryKind::Thought, "t".into())
        .await
        .expect("create");
    j.mark_committed(seq).expect("commit");
    s.close(Duration::from_secs(10)).await.expect("close");
    drop(s);

    // Restore the backup and replay the journal forward from the backup's time.
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(dir.path().join(format!("commonbook.sqlite3{suffix}")));
    }
    std::fs::copy(&backup, &db).expect("restore");
    let s = Store::open(&db, StoreOptions::default()).expect("open restored");
    let mut j = CaptureJournal::open(&jdir).expect("journal");
    for (seq, rc) in j.replayable(Some(backup_time)).expect("replayable") {
        s.entries()
            .create_from_capture(rc, seq, EntryKind::Thought, "replayed".into())
            .await
            .expect("replay");
        j.mark_committed(seq).expect("commit");
    }
    let found = s.entries().summary(c.id).await.expect("summary");
    s.close(Duration::from_secs(10)).await.expect("close");
    assert!(
        found.is_some(),
        "the capture was committed after the backup was taken, yet replay(since = backup time) did not offer it: \
         it is lost after a restore"
    );
}

/// §0 "no data loss": `create_from_capture` is idempotent for "a retry or a replay of the *same* capture". A
/// different capture that happens to carry an already-used `journal_seq` (journal lost or reset while the clock was
/// behind, data folder copied from another machine) must not be silently swallowed and answered with another entry.
#[tokio::test]
async fn review_journal_seq_collision_never_drops_a_different_capture() {
    let (s, _dir) = Store::open_temp().expect("store");
    let first = capture("the first note");
    let a = s
        .entries()
        .create_from_capture(first.clone(), 1_000, EntryKind::Thought, "first".into())
        .await
        .expect("first");
    assert_eq!(a.id, first.id);

    let second = capture("a completely different note, same journal sequence");
    let b = s
        .entries()
        .create_from_capture(second.clone(), 1_000, EntryKind::Thought, "second".into())
        .await;
    let stored = s.entries().summary(second.id).await.expect("summary");
    s.close(Duration::from_secs(10)).await.expect("close");
    // An explicit error would at least keep the record uncommitted in the journal; Ok must mean "stored".
    if let Ok(summary) = b {
        assert_eq!(
            summary.id, second.id,
            "create_from_capture answered Ok with ANOTHER entry ({:?}); the caller marks the journal record \
             committed and the second capture is lost",
            summary.display_text
        );
        assert!(stored.is_some(), "the second capture was not stored");
    }
}
