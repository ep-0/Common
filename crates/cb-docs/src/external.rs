//! Detection of edits made outside the app.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::Path;
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use crate::encoding;
use crate::fsutil::{self, context};

/// The xxh3-64 hash of a file's bytes as written to disk (after [`crate::encode`]): the value callers keep as
/// `last_saved_hash` for [`external_change`]. Additive: §4.15 does not say what is hashed; this fixes it.
#[must_use]
pub fn content_hash(bytes: &[u8]) -> u64 {
    xxhash_rust::xxh3::xxh3_64(bytes)
}

/// Detects edits made outside the app (mtime + size + xxh3 of the content saved last).
///
/// Returns `Some(disk text)` when the file's content no longer hashes to `last_saved_hash`, `None` when it is
/// unchanged.
///
/// The file is read and hashed only when its modification time or size differ from the last check of the same path
/// in this process (remembered with the hash then computed), so repeated checks of an untouched file cost one
/// metadata call. That shortcut is not taken while the file's modification time is less than a few seconds older
/// than the check that remembered it (file systems with coarse timestamps, FAT's 2 s for one, can give a second
/// write the same time), nor more than a minute after the file was last hashed (some tools restore the modification
/// time), so an edit that keeps the size and the time is still found.
///
/// The disk text is decoded like [`crate::Library::read`] (LF line endings, no BOM) but carries no `lossy` flag or
/// format: to act on "Reload", read the file with `Library::read` (a lossy decode must open read-only, §2.1, and the
/// format and `last_saved_hash` of the reloaded document come from that read), not by putting this text into the
/// editor. A missing file is a `NotFound` error: the document was moved or deleted, which the caller reports
/// differently from an edit.
pub fn external_change(path: &Path, last_saved_hash: u64) -> io::Result<Option<String>> {
    let checked_at = SystemTime::now();
    let meta = fs::metadata(path).map_err(|e| context(e, path.display()))?;
    if meta.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::IsADirectory,
            format!("{} is a folder, not a document", path.display()),
        ));
    }
    let stamp = Stamp {
        modified: meta.modified().ok(),
        len: meta.len(),
    };
    let key = fsutil::path_key(path);
    if SEEN.lookup(&key, stamp, Instant::now()) == Some(last_saved_hash) {
        return Ok(None);
    }
    let bytes =
        fsutil::read(path).map_err(|e| context(e, format!("could not read {}", path.display())))?;
    let hash = content_hash(&bytes);
    // The stamp was taken before the read, so a write racing with this check changes the stamp seen next time and
    // the file is hashed again then.
    SEEN.remember(
        key,
        Remembered {
            stamp,
            hash,
            checked_at,
            hashed: Instant::now(),
        },
    );
    if hash == last_saved_hash {
        Ok(None)
    } else {
        Ok(Some(encoding::decode(&bytes).text))
    }
}

/// What the file looked like when it was last hashed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    modified: Option<SystemTime>,
    len: u64,
}

/// A stamp is trusted only if the file had not been modified for this long when the stamp was taken: any later
/// write then gets a later modification time, even on a file system that keeps times in 2 s steps.
const SETTLED: Duration = Duration::from_secs(3);

/// A remembered hash is used for at most this long; then the file is hashed again (a tool may have restored the
/// modification time after an edit of the same size).
const RECHECK_AFTER: Duration = Duration::from_secs(60);

/// One path's last check.
#[derive(Clone, Copy, Debug)]
struct Remembered {
    stamp: Stamp,
    hash: u64,
    /// The wall-clock time just before the stamp was taken.
    checked_at: SystemTime,
    /// When the file was hashed.
    hashed: Instant,
}

impl Remembered {
    /// Whether `hash` still describes a file whose stamp is now `stamp`.
    fn trusted(&self, stamp: Stamp, now: Instant) -> bool {
        let Some(modified) = self.stamp.modified else {
            return false;
        };
        self.stamp == stamp
            && now.saturating_duration_since(self.hashed) < RECHECK_AFTER
            && self
                .checked_at
                .duration_since(modified)
                .is_ok_and(|age| age >= SETTLED)
    }
}

/// At most this many paths are remembered; the memory is cleared when it is full.
const MAX_SEEN: usize = 512;

/// Path (as Windows compares it) -> its last check.
struct Seen(Mutex<HashMap<Vec<String>, Remembered>>);

static SEEN: LazyLock<Seen> = LazyLock::new(|| Seen(Mutex::new(HashMap::new())));

impl Seen {
    fn lookup(&self, key: &[String], stamp: Stamp, now: Instant) -> Option<u64> {
        let map = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        map.get(key)
            .filter(|r| r.trusted(stamp, now))
            .map(|r| r.hash)
    }

    fn remember(&self, key: Vec<String>, remembered: Remembered) {
        let mut map = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if map.len() >= MAX_SEEN && !map.contains_key(&key) {
            map.clear();
        }
        map.insert(key, remembered);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stamp_is_trusted_only_once_the_file_has_settled_and_not_for_long() {
        let modified = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        let stamp = Stamp {
            modified: Some(modified),
            len: 10,
        };
        let hashed = Instant::now();
        let remembered = |checked_after: u64| Remembered {
            stamp,
            hash: 7,
            checked_at: modified + Duration::from_secs(checked_after),
            hashed,
        };
        // Checked 10 s after the last write: trusted for a minute.
        assert!(remembered(10).trusted(stamp, hashed));
        assert!(remembered(10).trusted(stamp, hashed + Duration::from_secs(59)));
        assert!(!remembered(10).trusted(stamp, hashed + RECHECK_AFTER));
        // Checked within the same few seconds as the write: a second write could keep the same time.
        assert!(!remembered(1).trusted(stamp, hashed));
        // A modification time in the future (another machine's clock) is never trusted.
        let future = Remembered {
            checked_at: modified - Duration::from_secs(30),
            ..remembered(10)
        };
        assert!(!future.trusted(stamp, hashed));
        // Any change of size or time.
        let longer = Stamp { len: 11, ..stamp };
        assert!(!remembered(10).trusted(longer, hashed));
        let no_time = Stamp {
            modified: None,
            ..stamp
        };
        let r = Remembered {
            stamp: no_time,
            ..remembered(10)
        };
        assert!(!r.trusted(no_time, hashed));
    }
}
