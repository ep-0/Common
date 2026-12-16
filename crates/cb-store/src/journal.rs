//! The capture journal (DESIGN §4.4, §5.2, §11): an append-only, fsync'd JSONL file that makes every capture survive a
//! crash between the keypress and the DB commit.
//!
//! Format: one JSON object per line. A capture record is `{"v":1,"seq":N,"at":"<RFC 3339>","capture":{..}}`; a
//! commit marker, appended by [`CaptureJournal::mark_committed`], is `{"v":1,"seq":N,"at":"..","committed":true}`. A
//! line that cannot be read (truncated by a crash, not JSON, or a version other than 1) is moved to
//! `quarantine.jsonl` beside the journal the next time the journal is read, and reading continues.
//!
//! Sequence numbers are `max(last + 1, now in microseconds since the Unix epoch)`, so they keep increasing even when
//! the file is emptied by [`CaptureJournal::compact`] or lost. They are not relied on for identity: a capture is
//! identified by its `Capture::id`, and `Entries::create_from_capture` never treats a capture with another id as the
//! same capture because a sequence number repeats (a journal lost while the clock was behind, a data folder copied
//! between machines). A record whose sequence number is above [`MAX_SEQ`] (no build writes one; a damaged line that
//! still parses) is quarantined like any unreadable line, so it can never pin the sequence at its maximum.

use std::collections::{HashMap, HashSet};
use std::fs::OpenOptions;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use cb_types::{Capture, Timestamp};
use serde::{Deserialize, Serialize};

/// The record format version written by this build.
const JOURNAL_VERSION: u32 = 1;
/// Committed records are kept this long after their commit (longer than the oldest kept backup, §5.2).
const RETENTION_DAYS: i64 = 35;
/// The largest sequence number a readable record may carry: 2^62 microseconds is about 146,000 years after the Unix
/// epoch, so a real sequence never comes near it, and everything up to `i64::MAX` (the `entries.journal_seq` column)
/// stays free for later appends.
pub(crate) const MAX_SEQ: u64 = 1 << 62;
/// Replay after a restore also offers records committed shortly before the snapshot time, so a clock step or a coarse
/// timestamp between the caller's snapshot time and the commit marker cannot hide a capture. Offering a capture the
/// database already holds is harmless: replay is idempotent by `Capture::id`.
const REPLAY_MARGIN_MINUTES: i64 = 10;

/// Append-only JSONL journal at data\capture\journal.jsonl; versioned records {"v":1,"seq":..,"at":..,"capture":{..}}.
/// append() writes one record and calls File::sync_all() before returning, so a capture survives a crash between keypress
/// and DB commit. compact() keeps committed records for 35 days (longer than the oldest kept backup, §5.2), so
/// restoring a backup and replaying the journal never loses a capture (replay is idempotent by Capture::id).
///
/// Blocking file I/O: use it from the writer thread or a blocking task, never on an async runtime's worker threads.
/// Each append opens the file, writes and syncs one line and closes it again, so no handle is held between calls.
#[derive(Debug)]
pub struct CaptureJournal {
    path: PathBuf,
    quarantine: PathBuf,
    last_seq: u64,
    /// The file does not end with a newline (a write torn by a crash): the next append starts a new line first, so
    /// the torn record stays a separate (quarantined) line instead of swallowing the new one.
    torn_tail: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Record {
    v: u32,
    seq: u64,
    at: Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    capture: Option<Capture>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    committed: bool,
}

/// The parsed journal: readable records (with their raw lines) and unreadable lines.
struct Parsed {
    good: Vec<(String, Record)>,
    bad: Vec<String>,
}

impl CaptureJournal {
    /// Opens (or creates) `journal.jsonl` in `dir` (the `capture` data folder).
    pub fn open(dir: &Path) -> io::Result<Self> {
        std::fs::create_dir_all(dir)?;
        let path = dir.join("journal.jsonl");
        let mut journal = Self {
            quarantine: dir.join("quarantine.jsonl"),
            path,
            last_seq: 0,
            torn_tail: false,
        };
        let parsed = journal.parse()?;
        journal.last_seq = parsed.good.iter().map(|(_, r)| r.seq).max().unwrap_or(0);
        journal.torn_tail = journal.ends_without_newline()?;
        Ok(journal)
    }

    /// Appends one record, syncs it to disk, and returns its sequence number (the `journal_seq` passed to
    /// `Entries::create_from_capture`).
    pub fn append(&mut self, c: &Capture) -> io::Result<u64> {
        self.append_at(c, Timestamp::now())
    }

    /// [`append`](Self::append) with an explicit record time (tests use it to simulate old captures).
    pub(crate) fn append_at(&mut self, c: &Capture, at: Timestamp) -> io::Result<u64> {
        let seq = self.next_seq()?;
        let rec = Record {
            v: JOURNAL_VERSION,
            seq,
            at,
            capture: Some(c.clone()),
            committed: false,
        };
        self.write_record(&rec)?;
        self.last_seq = seq;
        Ok(seq)
    }

    /// Marks record `seq` as committed to the database (appends a synced commit marker).
    ///
    /// The marker carries the time of the call, which is after the database commit: [`replayable`](Self::replayable)
    /// and [`compact`](Self::compact) go by it.
    pub fn mark_committed(&mut self, seq: u64) -> io::Result<()> {
        self.mark_committed_at(seq, Timestamp::now())
    }

    /// [`mark_committed`](Self::mark_committed) with an explicit marker time (tests use it to simulate old commits).
    pub(crate) fn mark_committed_at(&mut self, seq: u64, at: Timestamp) -> io::Result<()> {
        let rec = Record {
            v: JOURNAL_VERSION,
            seq,
            at,
            capture: None,
            committed: true,
        };
        self.write_record(&rec)
    }

    /// Replays committed-or-not records newer than `since` (None = uncommitted only); unreadable records are quarantined.
    ///
    /// `since` is the time the restored snapshot was started. With `Some(t)` the result is every uncommitted capture
    /// plus every committed capture whose commit marker (or capture record) is newer than `t` minus a 10-minute
    /// margin: what a database restored from a snapshot taken at `t` can lack. The commit time decides, not the append
    /// time, because a capture appended before the snapshot can be committed after it (its insert queued behind the
    /// backup, retried, or replayed at start-up). Records are returned in sequence order; replaying them through
    /// `Entries::create_from_capture` is idempotent by `Capture::id`.
    pub fn replayable(&self, since: Option<Timestamp>) -> io::Result<Vec<(u64, Capture)>> {
        let parsed = self.parse()?;
        self.quarantine_bad(&parsed)?;
        let committed = commit_times(&parsed);
        let threshold = since.map(|t| {
            t.saturating_sub(jiff::SignedDuration::from_mins(REPLAY_MARGIN_MINUTES))
                .unwrap_or(Timestamp::MIN)
        });
        let mut seen = HashSet::new();
        let mut out: Vec<(u64, Capture)> = parsed
            .good
            .into_iter()
            .filter_map(|(_, r)| {
                let wanted = match committed.get(&r.seq) {
                    None => true,
                    Some(&marker) => threshold.is_some_and(|t| r.at.max(marker) > t),
                };
                match r.capture {
                    Some(c) if wanted && seen.insert(r.seq) => Some((r.seq, c)),
                    _ => None,
                }
            })
            .collect();
        out.sort_by_key(|(seq, _)| *seq);
        Ok(out)
    }

    /// Drops records committed more than 35 days ago (and their commit markers); uncommitted records are always kept.
    /// Unreadable lines are quarantined. The file is rewritten atomically.
    pub fn compact(&mut self) -> io::Result<()> {
        let parsed = self.parse()?;
        self.quarantine_bad(&parsed)?;
        let cutoff = Timestamp::now()
            .saturating_sub(jiff::SignedDuration::from_hours(RETENTION_DAYS * 24))
            .unwrap_or(Timestamp::MIN);
        let committed = commit_times(&parsed);
        let kept: HashSet<u64> = parsed
            .good
            .iter()
            .filter(|(_, r)| {
                r.capture.is_some()
                    && committed
                        .get(&r.seq)
                        .is_none_or(|&marker| r.at.max(marker) >= cutoff)
            })
            .map(|(_, r)| r.seq)
            .collect();
        let lines: Vec<&str> = parsed
            .good
            .iter()
            .filter(|(_, r)| kept.contains(&r.seq))
            .map(|(raw, _)| raw.as_str())
            .collect();
        self.rewrite(&lines)?;
        self.torn_tail = false;
        Ok(())
    }

    /// The next sequence number; an error rather than a repeated number when the range is exhausted (unreachable in
    /// practice: readable records never carry more than [`MAX_SEQ`]).
    fn next_seq(&self) -> io::Result<u64> {
        let now_us = u64::try_from(Timestamp::now().as_microsecond()).unwrap_or(0);
        self.last_seq
            .checked_add(1)
            .map(|next| next.max(now_us))
            .filter(|&next| i64::try_from(next).is_ok())
            .ok_or_else(|| io::Error::other("the capture journal's sequence numbers are exhausted"))
    }

    fn write_record(&mut self, rec: &Record) -> io::Result<()> {
        let mut line = serde_json::to_string(rec).map_err(io::Error::other)?;
        line.push('\n');
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        if self.torn_tail {
            file.write_all(b"\n")?;
        }
        file.write_all(line.as_bytes())?;
        file.sync_all()?;
        self.torn_tail = false;
        Ok(())
    }

    fn ends_without_newline(&self) -> io::Result<bool> {
        let mut file = match std::fs::File::open(&self.path) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(e),
        };
        let len = file.metadata()?.len();
        if len == 0 {
            return Ok(false);
        }
        file.seek(SeekFrom::Start(len - 1))?;
        let mut last = [0u8; 1];
        file.read_exact(&mut last)?;
        Ok(last[0] != b'\n')
    }

    fn parse(&self) -> io::Result<Parsed> {
        let bytes = match std::fs::read(&self.path) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e),
        };
        let mut parsed = Parsed {
            good: Vec::new(),
            bad: Vec::new(),
        };
        for raw in bytes.split(|b| *b == b'\n') {
            let line = String::from_utf8_lossy(raw);
            let line = line.trim_end_matches('\r');
            if line.trim().is_empty() {
                continue;
            }
            match parse_line(line) {
                Some(rec) => parsed.good.push((line.to_owned(), rec)),
                None => parsed.bad.push(line.to_owned()),
            }
        }
        Ok(parsed)
    }

    /// Appends unreadable lines to `quarantine.jsonl` (synced), then rewrites the journal without them.
    fn quarantine_bad(&self, parsed: &Parsed) -> io::Result<()> {
        if parsed.bad.is_empty() {
            return Ok(());
        }
        tracing::warn!(
            lines = parsed.bad.len(),
            "moving unreadable capture journal records to quarantine.jsonl"
        );
        let mut q = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.quarantine)?;
        for line in &parsed.bad {
            q.write_all(line.as_bytes())?;
            q.write_all(b"\n")?;
        }
        q.sync_all()?;
        let lines: Vec<&str> = parsed.good.iter().map(|(raw, _)| raw.as_str()).collect();
        self.rewrite(&lines)
    }

    fn rewrite(&self, lines: &[&str]) -> io::Result<()> {
        let mut out = String::with_capacity(lines.iter().map(|l| l.len() + 1).sum());
        for l in lines {
            out.push_str(l);
            out.push('\n');
        }
        cb_settings::fsx::atomic_write(&self.path, out.as_bytes())
    }
}

/// Commit-marker time of every committed record (the latest marker when a record was committed more than once).
fn commit_times(parsed: &Parsed) -> HashMap<u64, Timestamp> {
    let mut out: HashMap<u64, Timestamp> = HashMap::new();
    for (_, r) in parsed.good.iter().filter(|(_, r)| r.committed) {
        out.entry(r.seq)
            .and_modify(|t| *t = (*t).max(r.at))
            .or_insert(r.at);
    }
    out
}

/// One readable record, or `None` for a line that must be quarantined (unreadable, another version, or a sequence
/// number above [`MAX_SEQ`]).
fn parse_line(line: &str) -> Option<Record> {
    let value: serde_json::Value = serde_json::from_str(line).ok()?;
    if value.get("v").and_then(serde_json::Value::as_u64) != Some(u64::from(JOURNAL_VERSION)) {
        return None;
    }
    let rec: Record = serde_json::from_value(value).ok()?;
    (rec.capture.is_some() != rec.committed && rec.seq <= MAX_SEQ).then_some(rec)
}

#[cfg(test)]
mod tests {
    use cb_types::{EntryId, EntryOrigin};

    use super::*;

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

    #[test]
    fn append_commit_and_replay() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut j = CaptureJournal::open(dir.path()).expect("open");
        let a = capture("first");
        let b = capture("second");
        let sa = j.append(&a).expect("append");
        let sb = j.append(&b).expect("append");
        assert!(sb > sa, "sequence numbers increase");
        j.mark_committed(sa).expect("commit");
        let pending = j.replayable(None).expect("replay");
        assert_eq!(
            pending,
            vec![(sb, b.clone())],
            "only the uncommitted capture"
        );
        // A reopened journal continues the sequence.
        let mut j2 = CaptureJournal::open(dir.path()).expect("reopen");
        let sc = j2.append(&capture("third")).expect("append");
        assert!(sc > sb);
        let all = j2.replayable(Some(Timestamp::MIN)).expect("replay");
        assert_eq!(
            all.len(),
            3,
            "since = the beginning of time replays everything"
        );
    }

    #[test]
    fn unreadable_records_are_quarantined_and_replay_continues() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut j = CaptureJournal::open(dir.path()).expect("open");
        let a = capture("before");
        let sa = j.append(&a).expect("append");
        // A record from the future and a torn line written by a crash mid-append.
        let mut raw = std::fs::read_to_string(dir.path().join("journal.jsonl")).expect("read");
        raw.push_str("{\"v\":99,\"seq\":5,\"at\":\"2026-01-01T00:00:00Z\",\"capture\":{}}\n");
        raw.push_str("{\"v\":1,\"seq\":6,\"at\":\"2026-01-01T00:0");
        std::fs::write(dir.path().join("journal.jsonl"), raw).expect("write");
        let mut j = CaptureJournal::open(dir.path()).expect("reopen");
        // The next append must not be glued onto the torn line.
        let b = capture("after");
        let sb = j.append(&b).expect("append");
        let pending = j.replayable(None).expect("replay");
        assert_eq!(pending, vec![(sa, a), (sb, b)]);
        let q = std::fs::read_to_string(dir.path().join("quarantine.jsonl")).expect("quarantine");
        assert_eq!(q.lines().count(), 2, "{q}");
        assert!(q.contains("\"v\":99"));
        let journal = std::fs::read_to_string(dir.path().join("journal.jsonl")).expect("journal");
        assert!(!journal.contains("\"v\":99"), "moved out of the journal");
        // A second read finds nothing more to quarantine.
        assert_eq!(j.replayable(None).expect("replay").len(), 2);
        let q2 = std::fs::read_to_string(dir.path().join("quarantine.jsonl")).expect("quarantine");
        assert_eq!(q2.lines().count(), 2);
    }

    #[test]
    fn compact_keeps_committed_records_for_35_days() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut j = CaptureJournal::open(dir.path()).expect("open");
        let now = Timestamp::now();
        let days = |d: i64| {
            now.saturating_sub(jiff::SignedDuration::from_hours(d * 24))
                .expect("in range")
        };
        let old_committed = j
            .append_at(&capture("40 days, committed"), days(40))
            .expect("a");
        let old_pending = j
            .append_at(&capture("40 days, never committed"), days(40))
            .expect("b");
        let recent_committed = j
            .append_at(&capture("34 days, committed"), days(34))
            .expect("c");
        let late_commit = j
            .append_at(&capture("40 days old, committed 2 days ago"), days(40))
            .expect("e");
        let fresh = j.append(&capture("today")).expect("d");
        j.mark_committed_at(old_committed, days(40))
            .expect("commit");
        j.mark_committed_at(recent_committed, days(34))
            .expect("commit");
        j.mark_committed_at(late_commit, days(2)).expect("commit");
        j.mark_committed(fresh).expect("commit");
        j.compact().expect("compact");
        let seqs: Vec<u64> = j
            .replayable(Some(Timestamp::MIN))
            .expect("replay")
            .into_iter()
            .map(|(s, _)| s)
            .collect();
        assert_eq!(
            seqs,
            vec![old_pending, recent_committed, late_commit, fresh],
            "retention counts from the commit, not from the append"
        );
        // Commit markers of kept records survive compaction.
        let pending: Vec<u64> = j
            .replayable(None)
            .expect("replay")
            .into_iter()
            .map(|(s, _)| s)
            .collect();
        assert_eq!(pending, vec![old_pending]);
        // Sequence numbers keep increasing after compaction empties the file.
        let mut j = CaptureJournal::open(dir.path()).expect("reopen");
        j.mark_committed(old_pending).expect("commit");
        let next = j.append(&capture("next")).expect("append");
        assert!(next > fresh);
    }

    #[test]
    fn replay_since_goes_by_commit_time() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut j = CaptureJournal::open(dir.path()).expect("open");
        let now = Timestamp::now();
        let hours = |h: i64| {
            now.saturating_sub(jiff::SignedDuration::from_hours(h))
                .expect("in range")
        };
        let snapshot = hours(10);
        // Appended and committed well before the snapshot: in it, not offered.
        let before = j.append_at(&capture("before"), hours(12)).expect("a");
        j.mark_committed_at(before, hours(12)).expect("commit");
        // Appended before the snapshot, committed after it (queued behind the backup): offered.
        let straddling = j.append_at(&capture("straddling"), hours(11)).expect("b");
        j.mark_committed_at(straddling, hours(9)).expect("commit");
        // Committed a few minutes before the snapshot time: inside the margin, offered (replay is idempotent).
        let margin = j
            .append_at(
                &capture("margin"),
                snapshot
                    .saturating_sub(jiff::SignedDuration::from_mins(3))
                    .expect("ts"),
            )
            .expect("c");
        j.mark_committed_at(
            margin,
            snapshot
                .saturating_sub(jiff::SignedDuration::from_mins(2))
                .expect("ts"),
        )
        .expect("commit");
        let pending = j.append_at(&capture("pending"), hours(20)).expect("d");
        let seqs: Vec<u64> = j
            .replayable(Some(snapshot))
            .expect("replay")
            .into_iter()
            .map(|(s, _)| s)
            .collect();
        assert_eq!(seqs, vec![straddling, margin, pending]);
    }

    #[test]
    fn an_absurd_sequence_number_is_quarantined_and_never_pins_the_sequence() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("journal.jsonl");
        let c = capture("damaged but parseable");
        let line = serde_json::to_string(&Record {
            v: JOURNAL_VERSION,
            seq: u64::MAX,
            at: Timestamp::now(),
            capture: Some(c),
            committed: false,
        })
        .expect("json");
        std::fs::write(&path, format!("{line}\n")).expect("write");
        let mut j = CaptureJournal::open(dir.path()).expect("open");
        let a = j.append(&capture("one")).expect("append");
        let b = j.append(&capture("two")).expect("append");
        assert!(b > a, "sequence numbers still increase");
        assert!(i64::try_from(b).is_ok(), "and fit entries.journal_seq");
        let pending: Vec<u64> = j
            .replayable(None)
            .expect("replay")
            .into_iter()
            .map(|(s, _)| s)
            .collect();
        assert_eq!(pending, vec![a, b]);
        let q = std::fs::read_to_string(dir.path().join("quarantine.jsonl")).expect("quarantine");
        assert!(q.contains("damaged but parseable"));
    }
}
