//! Atomic file replacement that survives OneDrive sync and antivirus scanners (both hold files open briefly).
//!
//! write_all to `"<name>.cb-tmp"` in the same directory, File::sync_all, then replace: ReplaceFileW (existing target: keeps
//! its ACL, attributes and OneDrive identity) or MoveFileExW(MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) (new
//! target). On ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION, ERROR_ACCESS_DENIED, ERROR_UNABLE_TO_REMOVE_REPLACED or
//! ERROR_UNABLE_TO_MOVE_REPLACEMENT it retries 6 times with backoff (25, 50, 100, 200, 400, 800 ms; about 1.6 s) and then
//! returns the error, leaving the temp file for the next attempt. Used by cb-settings, cb-docs (saves, recovery journal)
//! and cb-store (draft.json). Never called on the UI thread.
//!
//! `Retry::None` makes exactly one attempt and never sleeps: it is the only mode allowed in the panic hook and in
//! on_app_quit / emergency_stop, whose whole budget is gpui's SHUTDOWN_TIMEOUT of 200 ms.
//!
//! Details beyond the summary above:
//! - Writing the temp file is retried on the same errors (a scanner may still hold a temp file left by an earlier
//!   failed attempt). The temp-file write and the replace share ONE backoff sequence, so a whole `atomic_write` sleeps
//!   at most 1575 ms in total.
//! - Concurrent writers of one path in this process are serialized, so they never share the temp file (one writer's
//!   replace would otherwise move in bytes another writer had just written). `Retry::Standard` waits until no other
//!   thread of the process is writing the path. `Retry::None` never waits: when the path is being written (or the
//!   bookkeeping lock is held at that instant), it writes a temp file of its own, `<name>.<pid>-<n>.cb-tmp`, and on
//!   failure removes it again unless it is the only copy left (the target is missing). Every call that returns `Ok`
//!   has installed its own bytes; with concurrent writers the last replace wins. Writers in different processes are
//!   not coordinated (the app is single-instance).
//! - When ReplaceFileW reports that the target vanished (`ERROR_FILE_NOT_FOUND`), or that it already removed or moved
//!   the target aside but could not move the replacement in (`ERROR_UNABLE_TO_MOVE_REPLACEMENT`,
//!   `ERROR_UNABLE_TO_MOVE_REPLACEMENT_2`), the same attempt finishes with MoveFileExW, so even `Retry::None` never
//!   leaves the target missing when the move can succeed.
//! - A failed replace is logged (`tracing::warn!`) only under `Retry::Standard`. `Retry::None` never logs, because it
//!   runs inside the panic hook, where the tracing subscriber may be the thing that panicked while holding its lock;
//!   its caller reports the error once the flush is over.
//! - Paths of 248 UTF-16 units or more are passed to Windows in their verbatim (`\\?\`) form, so deep library folders
//!   work without the process-wide long-path opt-in.

// The Win32 calls (ReplaceFileW, MoveFileExW) need `unsafe`; this module and `dpapi` are the only ones allowed it.
#![allow(unsafe_code)]

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::os::windows::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, PoisonError, TryLockError};
use std::time::Duration;
use std::{process, ptr, slice, thread};

use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION,
    ERROR_UNABLE_TO_MOVE_REPLACEMENT, ERROR_UNABLE_TO_MOVE_REPLACEMENT_2,
    ERROR_UNABLE_TO_REMOVE_REPLACED,
};
use windows_sys::Win32::Storage::FileSystem::{
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW, REPLACEFILE_IGNORE_ACL_ERRORS,
    REPLACEFILE_IGNORE_MERGE_ERRORS, ReplaceFileW,
};

/// How hard a replace tries when another process holds the target.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Retry {
    /// Up to 6 retries with backoff (25, 50, 100, 200, 400, 800 ms; about 1.6 s).
    Standard,
    /// Exactly one attempt, never sleeps (panic hook, on_app_quit, emergency_stop).
    None,
}

/// The waits of `Retry::Standard`, one before each retry.
const BACKOFF: [Duration; 6] = [
    Duration::from_millis(25),
    Duration::from_millis(50),
    Duration::from_millis(100),
    Duration::from_millis(200),
    Duration::from_millis(400),
    Duration::from_millis(800),
];

/// Suffix of the temp file written beside the target.
const TMP_SUFFIX: &str = ".cb-tmp";

/// Paths at least this long (in UTF-16 units, without the NUL) are passed in verbatim form. MAX_PATH is 260 including
/// the NUL; 248 leaves the same margin Windows keeps for directories.
const LONG_PATH_UNITS: usize = 248;

impl Retry {
    /// The waits before each retry; empty for `Retry::None`.
    fn backoff(self) -> &'static [Duration] {
        match self {
            Retry::Standard => &BACKOFF,
            Retry::None => &[],
        }
    }
}

/// [`atomic_write_with`] with `Retry::Standard`.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    atomic_write_with(path, bytes, Retry::Standard)
}

/// Writes `bytes` to `<name>.cb-tmp` beside `path`, syncs it, then replaces `path` (as [`replace_with_retry`] does).
///
/// The temp-file write and the replace share one backoff sequence (at most 1575 ms of sleeps in all). Writers of the
/// same path in this process are serialized; see the module docs for how `Retry::None` avoids waiting.
pub fn atomic_write_with(path: &Path, bytes: &[u8], retry: Retry) -> io::Result<()> {
    let shared_tmp = tmp_path(path)?;
    let key = claim_key(path);
    let claim = match retry {
        Retry::Standard => Some(Claim::wait(key)),
        Retry::None => Claim::try_now(key),
    };
    // Without the claim another thread is writing this path right now: use a temp file nobody else uses.
    let tmp = if claim.is_some() {
        shared_tmp
    } else {
        unique_tmp_path(path)?
    };
    let mut waits = retry.backoff().iter();
    let write = run_with_retry(
        &mut waits,
        &tmp,
        || write_tmp(&tmp, bytes),
        &mut thread::sleep,
    );
    let written = write.is_ok();
    let result = write.and_then(|()| replace_with_waits(&tmp, path, retry, &mut waits));
    if result.is_err() && claim.is_none() && (!written || matches!(path.try_exists(), Ok(true))) {
        // A private temp file is never picked up by a later attempt; remove it (one try, no wait) unless it holds the
        // only copy of the text because the replace lost the target.
        let _ = fs::remove_file(&tmp);
    }
    drop(claim);
    result
}

/// Replaces `dst` with `tmp` (ReplaceFileW for an existing target, else MoveFileExW with MOVEFILE_REPLACE_EXISTING |
/// MOVEFILE_WRITE_THROUGH), retrying sharing and lock violations as `retry` allows. On failure `tmp` is left in place.
///
/// The caller owns `tmp`: this function does not serialize writers of `dst` (`atomic_write_with` does). A failure is
/// logged only under `Retry::Standard` (see the module docs).
pub fn replace_with_retry(tmp: &Path, dst: &Path, retry: Retry) -> io::Result<()> {
    replace_with_waits(tmp, dst, retry, &mut retry.backoff().iter())
}

/// Reads the whole file, retrying the transient errors of [`replace_with_retry`] as `retry` allows (a scanner or sync
/// client may hold the file without `FILE_SHARE_READ` for a moment). Any other error, `NotFound` included, is returned
/// at once.
pub(crate) fn read_with_retry(path: &Path, retry: Retry) -> io::Result<Vec<u8>> {
    run_with_retry(
        &mut retry.backoff().iter(),
        path,
        || fs::read(path),
        &mut thread::sleep,
    )
}

/// [`replace_with_retry`] drawing its waits from `waits` (shared with the temp-file write by `atomic_write_with`).
fn replace_with_waits(
    tmp: &Path,
    dst: &Path,
    retry: Retry,
    waits: &mut slice::Iter<'_, Duration>,
) -> io::Result<()> {
    let result = run_with_retry(waits, dst, || replace_once(tmp, dst), &mut thread::sleep);
    if let Err(e) = &result
        && retry == Retry::Standard
    {
        tracing::warn!(
            target_file = %dst.display(),
            error = %e,
            "could not replace the file; the temp file is left for the next attempt"
        );
    }
    result
}

/// The file name of `path`, or an `InvalidInput` error.
fn file_name(path: &Path) -> io::Result<&std::ffi::OsStr> {
    path.file_name().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} has no file name", path.display()),
        )
    })
}

/// `<name>.cb-tmp` in the directory of `path`.
fn tmp_path(path: &Path) -> io::Result<PathBuf> {
    let mut tmp_name = OsString::from(file_name(path)?);
    tmp_name.push(TMP_SUFFIX);
    Ok(path.with_file_name(tmp_name))
}

/// `<name>.<pid>-<n>.cb-tmp` in the directory of `path`: a temp file no other writer uses.
fn unique_tmp_path(path: &Path) -> io::Result<PathBuf> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let mut tmp_name = OsString::from(file_name(path)?);
    tmp_name.push(format!(".{}-{n}{TMP_SUFFIX}", process::id()));
    Ok(path.with_file_name(tmp_name))
}

/// Destinations that a thread of this process is writing right now (keys from [`claim_key`]).
static BUSY: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());
/// Signalled whenever a destination leaves [`BUSY`].
static FREED: Condvar = Condvar::new();

/// The key under which writers of `path` are serialized: the absolute path, lowercased (Windows paths are
/// case-insensitive). No I/O.
fn claim_key(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    PathBuf::from(absolute.to_string_lossy().to_lowercase())
}

/// The right to write one destination's shared temp file; released on drop. The [`BUSY`] lock is only ever held for
/// a set operation, never across I/O.
struct Claim {
    key: PathBuf,
}

impl Claim {
    /// Waits until no other thread of this process is writing `key`, then claims it.
    fn wait(key: PathBuf) -> Self {
        let mut busy = BUSY.lock().unwrap_or_else(PoisonError::into_inner);
        while busy.contains(&key) {
            busy = FREED.wait(busy).unwrap_or_else(PoisonError::into_inner);
        }
        busy.insert(key.clone());
        Self { key }
    }

    /// Claims `key` only if that needs no waiting at all: `None` when another thread is writing `key` or holds the
    /// bookkeeping lock at this instant.
    fn try_now(key: PathBuf) -> Option<Self> {
        let mut busy = match BUSY.try_lock() {
            Ok(busy) => busy,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => return None,
        };
        // Built only after the insert succeeded: a `Claim` dropped on the busy path would release the other writer's
        // key (and re-lock BUSY while it is held here).
        if busy.insert(key.clone()) {
            Some(Self { key })
        } else {
            None
        }
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        let mut busy = BUSY.lock().unwrap_or_else(PoisonError::into_inner);
        busy.remove(&self.key);
        drop(busy);
        FREED.notify_all();
    }
}

/// Creates (or truncates) the temp file, writes every byte and flushes it to the disk.
fn write_tmp(tmp: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(tmp)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Runs `op` once, then again after each wait taken from `waits` while it fails with a transient error. `sleep` is a
/// parameter so tests can prove which waits happen without sleeping.
fn run_with_retry<T>(
    waits: &mut slice::Iter<'_, Duration>,
    path: &Path,
    mut op: impl FnMut() -> io::Result<T>,
    sleep: &mut dyn FnMut(Duration),
) -> io::Result<T> {
    loop {
        match op() {
            Ok(value) => return Ok(value),
            Err(e) if is_transient(&e) => match waits.next() {
                Some(&wait) => {
                    tracing::debug!(
                        file = %path.display(),
                        error = %e,
                        wait_ms = wait.as_millis(),
                        "file is held by another process; retrying"
                    );
                    sleep(wait);
                }
                None => return Err(e),
            },
            Err(e) => return Err(e),
        }
    }
}

/// The Win32 error code of an I/O error, if it carries one.
fn win32_code(e: &io::Error) -> Option<u32> {
    e.raw_os_error().and_then(|code| u32::try_from(code).ok())
}

/// Errors caused by another process holding a file for a moment (scanner, indexer, sync client).
fn is_transient(e: &io::Error) -> bool {
    matches!(
        win32_code(e),
        Some(
            ERROR_SHARING_VIOLATION
                | ERROR_LOCK_VIOLATION
                | ERROR_ACCESS_DENIED
                | ERROR_UNABLE_TO_REMOVE_REPLACED
                | ERROR_UNABLE_TO_MOVE_REPLACEMENT
                | ERROR_UNABLE_TO_MOVE_REPLACEMENT_2
        )
    )
}

/// One replace attempt: ReplaceFileW when `dst` exists (keeps its ACL, attributes, creation time and OneDrive
/// identity), else MoveFileExW.
fn replace_once(tmp: &Path, dst: &Path) -> io::Result<()> {
    let tmp_w = wide(tmp)?;
    let dst_w = wide(dst)?;
    if !matches!(dst.try_exists(), Ok(true)) {
        return move_file(&tmp_w, &dst_w);
    }
    // SAFETY: `dst_w` and `tmp_w` are NUL-terminated UTF-16 strings that live until the call returns; the backup
    // name, exclude and reserved arguments may be null (no backup file is made).
    let ok = unsafe {
        ReplaceFileW(
            dst_w.as_ptr(),
            tmp_w.as_ptr(),
            ptr::null(),
            REPLACEFILE_IGNORE_MERGE_ERRORS | REPLACEFILE_IGNORE_ACL_ERRORS,
            ptr::null(),
            ptr::null(),
        )
    };
    if ok != 0 {
        return Ok(());
    }
    let err = io::Error::last_os_error();
    match win32_code(&err) {
        // The target disappeared before the call, or ReplaceFileW removed it (no backup name was given) or moved it
        // aside and then could not move the replacement in: the target name is free, so finish with a plain move
        // instead of leaving it missing. If the move fails too, its error is what the retry loop sees, and the next
        // attempt (the target is now absent) is a plain move again.
        Some(
            ERROR_FILE_NOT_FOUND
            | ERROR_UNABLE_TO_MOVE_REPLACEMENT
            | ERROR_UNABLE_TO_MOVE_REPLACEMENT_2,
        ) => move_file(&tmp_w, &dst_w),
        _ => Err(err),
    }
}

/// MoveFileExW(tmp, dst, MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH).
fn move_file(tmp_w: &[u16], dst_w: &[u16]) -> io::Result<()> {
    // SAFETY: both slices are NUL-terminated UTF-16 strings (built by `wide`) that live until the call returns.
    let ok = unsafe {
        MoveFileExW(
            tmp_w.as_ptr(),
            dst_w.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if ok != 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// `path` as a NUL-terminated UTF-16 string for the W APIs, in verbatim form when it is long.
fn wide(path: &Path) -> io::Result<Vec<u16>> {
    let mut units: Vec<u16> = path.as_os_str().encode_wide().collect();
    if units.contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "path contains a NUL character",
        ));
    }
    if units.len() >= LONG_PATH_UNITS && !starts_with_ascii(&units, r"\\?\") {
        units = verbatim(path)?;
    }
    units.push(0);
    Ok(units)
}

/// The `\\?\` form of `path` (absolute, normalized by `std::path::absolute`, i.e. GetFullPathNameW).
fn verbatim(path: &Path) -> io::Result<Vec<u16>> {
    let absolute: Vec<u16> = std::path::absolute(path)?
        .as_os_str()
        .encode_wide()
        .collect();
    if starts_with_ascii(&absolute, r"\\?\") || starts_with_ascii(&absolute, r"\\.\") {
        return Ok(absolute);
    }
    let mut out: Vec<u16>;
    let rest: &[u16];
    if starts_with_ascii(&absolute, r"\\") {
        // \\server\share\x -> \\?\UNC\server\share\x
        out = r"\\?\UNC\".encode_utf16().collect();
        rest = absolute.get(2..).unwrap_or_default();
    } else {
        out = r"\\?\".encode_utf16().collect();
        rest = &absolute;
    }
    out.extend_from_slice(rest);
    Ok(out)
}

fn starts_with_ascii(units: &[u16], prefix: &str) -> bool {
    let prefix: Vec<u16> = prefix.encode_utf16().collect();
    units.starts_with(&prefix)
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::*;

    fn os_error(code: u32) -> io::Error {
        io::Error::from_raw_os_error(i32::try_from(code).expect("small code"))
    }

    /// Runs `run_with_retry` against an op that fails with `code` `failures` times, recording the waits.
    fn scripted(
        retry: Retry,
        code: u32,
        failures: usize,
    ) -> (io::Result<()>, usize, Vec<Duration>) {
        let attempts = Cell::new(0_usize);
        let waits = RefCell::new(Vec::new());
        let result = run_with_retry(
            &mut retry.backoff().iter(),
            Path::new("x"),
            || {
                attempts.set(attempts.get() + 1);
                if attempts.get() <= failures {
                    Err(os_error(code))
                } else {
                    Ok(())
                }
            },
            &mut |d| waits.borrow_mut().push(d),
        );
        (result, attempts.get(), waits.into_inner())
    }

    #[test]
    fn retry_none_makes_one_attempt_and_never_sleeps() {
        for code in [
            ERROR_SHARING_VIOLATION,
            ERROR_LOCK_VIOLATION,
            ERROR_ACCESS_DENIED,
            ERROR_UNABLE_TO_REMOVE_REPLACED,
            ERROR_UNABLE_TO_MOVE_REPLACEMENT,
        ] {
            let (result, attempts, waits) = scripted(Retry::None, code, usize::MAX);
            assert_eq!(win32_code(&result.expect_err("fails")), Some(code));
            assert_eq!(attempts, 1);
            assert!(waits.is_empty());
        }
    }

    #[test]
    fn standard_retries_six_times_with_the_documented_backoff() {
        let (result, attempts, waits) =
            scripted(Retry::Standard, ERROR_SHARING_VIOLATION, usize::MAX);
        assert_eq!(
            win32_code(&result.expect_err("fails")),
            Some(ERROR_SHARING_VIOLATION)
        );
        assert_eq!(attempts, 7);
        let ms: Vec<u128> = waits.iter().map(Duration::as_millis).collect();
        assert_eq!(ms, [25, 50, 100, 200, 400, 800]);
        assert_eq!(waits.iter().sum::<Duration>(), Duration::from_millis(1575));
    }

    #[test]
    fn standard_stops_retrying_on_success() {
        let (result, attempts, waits) = scripted(Retry::Standard, ERROR_LOCK_VIOLATION, 2);
        result.expect("succeeds on the third attempt");
        assert_eq!(attempts, 3);
        assert_eq!(waits.len(), 2);
    }

    #[test]
    fn other_errors_are_not_retried() {
        for code in [
            ERROR_FILE_NOT_FOUND,
            3,   /* ERROR_PATH_NOT_FOUND */
            112, /* ERROR_DISK_FULL */
        ] {
            let (result, attempts, waits) = scripted(Retry::Standard, code, usize::MAX);
            assert!(result.is_err());
            assert_eq!((attempts, waits.len()), (1, 0), "code {code}");
        }
        let attempts = Cell::new(0);
        let result = run_with_retry(
            &mut Retry::Standard.backoff().iter(),
            Path::new("x"),
            || -> io::Result<()> {
                attempts.set(attempts.get() + 1);
                Err(io::Error::other("no os code"))
            },
            &mut |_| {},
        );
        assert!(result.is_err());
        assert_eq!(attempts.get(), 1);
    }

    /// The temp-file write and the replace of one `atomic_write` draw from one backoff sequence: however the failures
    /// fall between the two phases, the waits never add up to more than the 1575 ms of `Retry::Standard`.
    #[test]
    fn both_phases_share_one_backoff_sequence() {
        let waits = RefCell::new(Vec::new());
        let mut shared = Retry::Standard.backoff().iter();
        let failures = Cell::new(2_usize);
        let write = run_with_retry(
            &mut shared,
            Path::new("tmp"),
            || {
                if failures.get() > 0 {
                    failures.set(failures.get() - 1);
                    Err(os_error(ERROR_SHARING_VIOLATION))
                } else {
                    Ok(())
                }
            },
            &mut |d| waits.borrow_mut().push(d),
        );
        write.expect("the write succeeds on its third attempt");
        let replace = run_with_retry(
            &mut shared,
            Path::new("dst"),
            || -> io::Result<()> { Err(os_error(ERROR_SHARING_VIOLATION)) },
            &mut |d| waits.borrow_mut().push(d),
        );
        assert!(replace.is_err());
        let ms: Vec<u128> = waits.borrow().iter().map(Duration::as_millis).collect();
        assert_eq!(
            ms,
            [25, 50, 100, 200, 400, 800],
            "the replace only gets the waits the write left"
        );
    }

    #[test]
    fn unique_temp_files_differ_and_sit_beside_the_target() {
        let a = unique_tmp_path(Path::new(r"C:\data\recovery\doc.md")).expect("tmp");
        let b = unique_tmp_path(Path::new(r"C:\data\recovery\doc.md")).expect("tmp");
        assert_ne!(a, b);
        for tmp in [&a, &b] {
            assert_eq!(tmp.parent(), Some(Path::new(r"C:\data\recovery")));
            let name = tmp.file_name().and_then(|n| n.to_str()).expect("name");
            assert!(
                name.starts_with(&format!("doc.md.{}-", process::id())),
                "{name}"
            );
            assert!(name.ends_with(".cb-tmp"), "{name}");
        }
    }

    #[test]
    fn claim_keys_ignore_case_and_relative_spelling() {
        let cwd = std::env::current_dir().expect("cwd");
        assert_eq!(
            claim_key(Path::new("Notes.MD")),
            claim_key(&cwd.join("notes.md"))
        );
        assert_eq!(
            claim_key(Path::new(r"C:\Lib\a\..\Essay.md")),
            claim_key(Path::new(r"c:\lib\essay.md"))
        );
        assert_ne!(
            claim_key(Path::new(r"C:\lib\a.md")),
            claim_key(Path::new(r"C:\lib\b.md"))
        );
    }

    /// The panic-hook flush (`Retry::None`) never waits for another writer of the same path: it writes through a
    /// temp file of its own, and leaves no temp file behind.
    #[test]
    fn retry_none_does_not_wait_for_a_busy_path() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("journal.md");
        fs::write(&path, b"old").expect("write");
        let shared_tmp = tmp_path(&path).expect("tmp");
        fs::write(&shared_tmp, b"another writer's temp file").expect("write");

        let claim = Claim::wait(claim_key(&path));
        atomic_write_with(&path, b"flushed", Retry::None).expect("written without the claim");
        assert_eq!(fs::read(&path).expect("read"), b"flushed");
        assert_eq!(
            fs::read(&shared_tmp).expect("untouched"),
            b"another writer's temp file",
            "the other writer's temp file is not used"
        );
        drop(claim);

        let names: Vec<String> = fs::read_dir(dir.path())
            .expect("ls")
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names.len(), 2, "no private temp file is left: {names:?}");
    }

    /// A failed `Retry::None` write through a private temp file removes it again (the target still exists).
    #[test]
    fn retry_none_removes_its_private_temp_file_on_failure() {
        use std::os::windows::fs::OpenOptionsExt as _;

        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("journal.md");
        fs::write(&path, b"old").expect("write");
        // Held without FILE_SHARE_DELETE (FILE_SHARE_READ | FILE_SHARE_WRITE), so it cannot be replaced.
        let held = OpenOptions::new()
            .read(true)
            .share_mode(0x1 | 0x2)
            .open(&path)
            .expect("hold");
        let claim = Claim::wait(claim_key(&path));
        assert!(atomic_write_with(&path, b"flushed", Retry::None).is_err());
        drop(claim);
        drop(held);
        let names: Vec<String> = fs::read_dir(dir.path())
            .expect("ls")
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["journal.md"]);
        assert_eq!(fs::read(&path).expect("read"), b"old");
    }

    /// `Retry::Standard` writers of one path take turns: a second writer waits for the first to finish.
    #[test]
    fn standard_writers_of_one_path_take_turns() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("draft.json");
        let claim = Claim::wait(claim_key(&path));
        let writer = {
            let path = path.clone();
            thread::spawn(move || atomic_write(&path, b"second"))
        };
        thread::sleep(Duration::from_millis(100));
        assert!(!path.exists(), "the second writer waits for the claim");
        drop(claim);
        writer.join().expect("writer").expect("written");
        assert_eq!(fs::read(&path).expect("read"), b"second");

        // Other paths are never held up by a busy one.
        let _busy = Claim::wait(claim_key(&path));
        atomic_write(&dir.path().join("other.json"), b"free").expect("not blocked");
    }

    #[test]
    fn temp_file_sits_beside_the_target() {
        assert_eq!(
            tmp_path(Path::new(r"C:\lib\notes.md")).expect("tmp"),
            PathBuf::from(r"C:\lib\notes.md.cb-tmp")
        );
        assert_eq!(
            tmp_path(Path::new("settings.json")).expect("tmp"),
            PathBuf::from("settings.json.cb-tmp")
        );
        let err = tmp_path(Path::new(r"C:\")).expect_err("no file name");
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn long_paths_become_verbatim() {
        let short = wide(Path::new(r"C:\a\b.md")).expect("wide");
        assert_eq!(String::from_utf16_lossy(&short), "C:\\a\\b.md\0");

        let long = format!(r"C:\{}\file.md", "d".repeat(300));
        let w = wide(Path::new(&long)).expect("wide");
        assert_eq!(String::from_utf16_lossy(&w), format!("\\\\?\\{long}\0"));

        let unc = format!(r"\\server\share\{}\file.md", "d".repeat(300));
        let w = wide(Path::new(&unc)).expect("wide");
        assert_eq!(
            String::from_utf16_lossy(&w),
            format!("\\\\?\\UNC\\server\\share\\{}\\file.md\0", "d".repeat(300))
        );

        let already = format!(r"\\?\C:\{}\file.md", "d".repeat(300));
        let w = wide(Path::new(&already)).expect("wide");
        assert_eq!(String::from_utf16_lossy(&w), format!("{already}\0"));

        assert!(wide(Path::new("a\0b")).is_err());
    }
}
