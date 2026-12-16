//! Capture durability: journal replay exactly once, idempotency by capture id and journal sequence, and restoring a
//! backup followed by a journal replay.

use std::time::Duration;

use cb_types::{EntryKind, Timestamp};

use super::{capture, count, store};
use crate::{CaptureJournal, Store, StoreOptions};

fn days_ago(d: i64) -> Timestamp {
    Timestamp::now()
        .saturating_sub(jiff::SignedDuration::from_hours(d * 24))
        .expect("in range")
}

/// Replays every record `j` offers through `create_from_capture`, marking each committed.
async fn replay(s: &Store, j: &mut CaptureJournal, since: Option<Timestamp>) -> usize {
    let records = j.replayable(since).expect("replayable");
    let n = records.len();
    for (seq, c) in records {
        s.entries()
            .create_from_capture(c, seq, EntryKind::Thought, "replayed".into())
            .await
            .expect("replay");
        j.mark_committed(seq).expect("commit");
    }
    n
}

#[tokio::test]
async fn a_crash_between_append_and_commit_replays_to_exactly_one_entry() {
    let (s, dir) = store();
    let jdir = dir.path().join("capture");
    let c = capture("captured just before the crash");
    {
        let mut j = CaptureJournal::open(&jdir).expect("journal");
        j.append(&c).expect("append");
        // Crash: the DB commit never happened.
    }
    assert_eq!(count(&s, "entries").await, 0);
    let mut j = CaptureJournal::open(&jdir).expect("reopen");
    assert_eq!(replay(&s, &mut j, None).await, 1);
    assert_eq!(count(&s, "entries").await, 1);
    let e = s
        .entries()
        .summary(c.id)
        .await
        .expect("summary")
        .expect("replayed with its id");
    assert_eq!(e.display_text, "captured just before the crash");
    // A second crash after the DB commit but before the commit marker: the record replays again, harmlessly.
    let mut j2 = CaptureJournal::open(&jdir).expect("reopen");
    let c2 = capture("second");
    let seq2 = j2.append(&c2).expect("append");
    s.entries()
        .create_from_capture(c2.clone(), seq2, EntryKind::Thought, "second".into())
        .await
        .expect("commit");
    let mut j3 = CaptureJournal::open(&jdir).expect("reopen");
    assert_eq!(
        replay(&s, &mut j3, None).await,
        1,
        "the uncommitted record is offered again"
    );
    assert_eq!(count(&s, "entries").await, 2, "but creates nothing new");
    assert_eq!(replay(&s, &mut j3, None).await, 0, "now committed");
}

#[tokio::test]
async fn the_same_capture_twice_is_one_entry() {
    let (s, _dir) = store();
    let c = capture("keep once");
    let a = s
        .entries()
        .create(c.clone(), EntryKind::Thought, "t".into())
        .await
        .expect("first");
    let b = s
        .entries()
        .create(c.clone(), EntryKind::Quote, "other".into())
        .await
        .expect("retry");
    assert_eq!(a, b, "a retry returns the existing entry unchanged");
    let c2 = s
        .entries()
        .create_from_capture(c.clone(), 42, EntryKind::Thought, "t".into())
        .await
        .expect("replay by id");
    assert_eq!(c2.id, c.id);
    // A replay of the same journal record is idempotent by id ...
    let d = capture("journaled");
    let first = s
        .entries()
        .create_from_capture(d.clone(), 7, EntryKind::Thought, "j".into())
        .await
        .expect("seq 7");
    let again = s
        .entries()
        .create_from_capture(d.clone(), 7, EntryKind::Thought, "j".into())
        .await
        .expect("seq 7 again");
    assert_eq!(first.id, again.id);
    assert_eq!(count(&s, "entries").await, 2);
    // ... but a different capture that carries a sequence number already used (a journal lost while the clock was
    // behind, a data folder copied between machines) is a new capture: it is stored, never answered with another entry.
    let other = capture("journaled");
    let stored = s
        .entries()
        .create_from_capture(other.clone(), 7, EntryKind::Thought, "j".into())
        .await
        .expect("a colliding sequence");
    assert_eq!(stored.id, other.id);
    assert_ne!(stored.id, first.id);
    assert_eq!(count(&s, "entries").await, 3);
    assert_eq!(count(&s, "entry_originals").await, 3);
    // Replaying it again is still idempotent (by id).
    let replayed = s
        .entries()
        .create_from_capture(other.clone(), 7, EntryKind::Thought, "j".into())
        .await
        .expect("replay of the colliding capture");
    assert_eq!(replayed.id, other.id);
    assert_eq!(count(&s, "entries").await, 3);
}

#[tokio::test]
async fn restoring_a_three_day_old_backup_and_replaying_recreates_later_captures_once() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db = dir.path().join("commonbook.sqlite3");
    let jdir = dir.path().join("capture");
    let backup = dir.path().join("backups").join("daily-3.sqlite3");
    let s = Store::open(&db, StoreOptions::default()).expect("open");
    let mut j = CaptureJournal::open(&jdir).expect("journal");
    let backup_time = days_ago(3);

    // Before the backup: one old capture and one recorded just after the backup time but already in the backup.
    let old = capture("five days old");
    let seq = j.append_at(&old, days_ago(5)).expect("append");
    s.entries()
        .create_from_capture(old.clone(), seq, EntryKind::Thought, "old".into())
        .await
        .expect("create");
    j.mark_committed_at(seq, days_ago(5)).expect("commit");
    let edge_time = backup_time
        .checked_add(jiff::SignedDuration::from_secs(60))
        .expect("ts");
    let edge = capture("in the backup and newer than its time");
    let seq = j.append_at(&edge, edge_time).expect("append");
    s.entries()
        .create_from_capture(edge.clone(), seq, EntryKind::Thought, "edge".into())
        .await
        .expect("create");
    j.mark_committed_at(seq, edge_time).expect("commit");
    s.maint().backup_to(backup.clone()).await.expect("backup");

    // After the backup: two more captures, committed.
    let mut later = Vec::new();
    for (i, d) in [2, 1].into_iter().enumerate() {
        let c = capture(&format!("later capture {i}"));
        let seq = j.append_at(&c, days_ago(d)).expect("append");
        s.entries()
            .create_from_capture(c.clone(), seq, EntryKind::Thought, "later".into())
            .await
            .expect("create");
        j.mark_committed_at(seq, days_ago(d)).expect("commit");
        later.push(c);
    }
    assert_eq!(count(&s, "entries").await, 4);
    s.close(Duration::from_secs(10)).await.expect("close");
    drop(s);

    // Disaster: restore the 3-day-old backup over the database.
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(dir.path().join(format!("commonbook.sqlite3{suffix}")));
    }
    std::fs::copy(&backup, &db).expect("restore");
    let s = Store::open(&db, StoreOptions::default()).expect("open restored");
    assert_eq!(
        count(&s, "entries").await,
        2,
        "the backup predates the later captures"
    );

    let mut j = CaptureJournal::open(&jdir).expect("journal");
    assert_eq!(
        replay(&s, &mut j, Some(backup_time)).await,
        3,
        "edge + two later captures are offered"
    );
    assert_eq!(count(&s, "entries").await, 4, "each recreated exactly once");
    for c in &later {
        assert!(s.entries().summary(c.id).await.expect("summary").is_some());
    }
    // Replaying again changes nothing.
    replay(&s, &mut j, Some(backup_time)).await;
    assert_eq!(count(&s, "entries").await, 4);
    s.close(Duration::from_secs(10)).await.expect("close");
}
