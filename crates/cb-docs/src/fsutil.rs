//! Small file-system helpers shared by the library, the journal and external-change detection: retries on the
//! transient errors that OneDrive, antivirus scanners and the search indexer cause, path comparison the way Windows
//! compares paths, and error messages that name the file.

use std::fs;
use std::io;
use std::os::windows::fs::FileTypeExt as _;
use std::path::{Component, Path, PathBuf, Prefix};
use std::thread;
use std::time::Duration;

use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION,
};

/// Waits before each retry (775 ms in all). Shorter than `fsx`'s: these are reads, renames and deletes, which the
/// caller can simply try again.
const BACKOFF: [Duration; 5] = [
    Duration::from_millis(25),
    Duration::from_millis(50),
    Duration::from_millis(100),
    Duration::from_millis(200),
    Duration::from_millis(400),
];

/// Which errors count as "another process holds the file for a moment".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Transient {
    /// Sharing and lock violations (reads: an access-denied read is not transient).
    Sharing,
    /// Sharing and lock violations, and access denied (renames and deletes: a scanner or the sync client holding a
    /// handle, or a delete still pending, reports access denied).
    SharingOrDenied,
}

impl Transient {
    fn matches(self, e: &io::Error) -> bool {
        let Some(code) = e.raw_os_error().and_then(|c| u32::try_from(c).ok()) else {
            return false;
        };
        match self {
            Transient::Sharing => matches!(code, ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION),
            Transient::SharingOrDenied => matches!(
                code,
                ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION | ERROR_ACCESS_DENIED
            ),
        }
    }
}

/// Runs `op`, retrying with backoff while it fails with a `kind` transient error.
fn with_retry<T>(kind: Transient, path: &Path, op: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    retry_with_sleep(kind, path, op, &mut thread::sleep)
}

/// [`with_retry`] with the sleep injected (tests prove the waits without sleeping).
fn retry_with_sleep<T>(
    kind: Transient,
    path: &Path,
    mut op: impl FnMut() -> io::Result<T>,
    sleep: &mut dyn FnMut(Duration),
) -> io::Result<T> {
    let mut waits = BACKOFF.iter();
    loop {
        match op() {
            Ok(v) => return Ok(v),
            Err(e) if kind.matches(&e) => match waits.next() {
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

/// Reads a whole file, retrying sharing violations.
pub(crate) fn read(path: &Path) -> io::Result<Vec<u8>> {
    with_retry(Transient::Sharing, path, || fs::read(path))
}

/// Renames `from` to `to`, retrying transient errors. Replaces whatever is at `to`: use [`rename_no_replace`].
fn rename(from: &Path, to: &Path) -> io::Result<()> {
    with_retry(Transient::SharingOrDenied, from, || fs::rename(from, to))
}

/// Renames (moves) the file or folder `from` to `to`, never replacing anything already at `to`: that is an
/// `AlreadyExists` error. Transient errors are retried.
///
/// `fs::rename` replaces an existing file, and on NTFS (POSIX rename semantics) a file or an empty folder even with
/// a folder, so checking first and renaming after leaves a window in which a file that appears at `to` (the OneDrive
/// client creates files in the library) is destroyed. The name is therefore reserved atomically first: an empty
/// placeholder file (for a file) or folder (for a folder) is created with create-new semantics, and the rename then
/// replaces only that placeholder. When the name is taken by `from` itself (a change of case only, as the file system
/// decides, so names NTFS keeps apart such as `ß` and `ẞ` are never confused), the rename goes ahead. A failed rename
/// removes the placeholder again.
///
/// Some file systems (FAT, exFAT, many network shares) cannot rename a folder over even an empty folder; there a
/// folder rename never replaces anything, so after the placeholder is removed the folder is renamed directly.
pub(crate) fn rename_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    let file_type = fs::symlink_metadata(from)?.file_type();
    let is_dir = file_type.is_dir() || file_type.is_symlink_dir();
    let reserved = if is_dir {
        fs::create_dir(to)
    } else {
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(to)
            .map(drop)
    };
    match reserved {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            return if same_file(from, to) {
                rename(from, to)
            } else {
                Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    format!("{} already exists", to.display()),
                ))
            };
        }
        Err(e) => return Err(e),
    }
    match rename(from, to) {
        Ok(()) => Ok(()),
        Err(e) => {
            remove_placeholder(to, is_dir);
            if is_dir && matches!(exists(to), Ok(false)) && matches!(exists(from), Ok(true)) {
                tracing::debug!(
                    folder = %from.display(),
                    error = %e,
                    "a folder could not replace its placeholder; renaming it directly"
                );
                return rename(from, to);
            }
            Err(e)
        }
    }
}

/// Removes the placeholder [`rename_no_replace`] made, if it is still an empty file or folder (best effort, logged).
fn remove_placeholder(path: &Path, is_dir: bool) {
    let removed = if is_dir {
        // Fails on a folder that is not empty, so nothing but the placeholder can be removed.
        fs::remove_dir(path)
    } else {
        match fs::symlink_metadata(path) {
            Ok(meta) if meta.is_file() && meta.len() == 0 => fs::remove_file(path),
            Ok(_) => Ok(()),
            Err(e) => Err(e),
        }
    };
    if let Err(e) = removed
        && e.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!(file = %path.display(), error = %e, "could not remove a rename placeholder");
    }
}

/// `a` and `b` name the same file or folder, as the file system resolves names (its case rules, not Rust's). False
/// when either cannot be resolved.
fn same_file(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// Removes a file, retrying transient errors; a file that is already gone is not an error.
pub(crate) fn remove_file_if_exists(path: &Path) -> io::Result<()> {
    match with_retry(Transient::SharingOrDenied, path, || fs::remove_file(path)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// True when something (file, folder or link) exists at `path`; errors other than "not found" are returned.
pub(crate) fn exists(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

/// `e` with `what` (which names the file) in front of its message; the kind is kept, and [`in_use`] still works.
pub(crate) fn context(e: io::Error, what: impl std::fmt::Display) -> io::Error {
    io::Error::new(e.kind(), Named { what: what.to_string(), error: e })
}

/// An error with the name of the file in front, and what Windows reported.
#[derive(Debug)]
struct Named {
    what: String,
    error: io::Error,
}

impl std::fmt::Display for Named {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.what, self.error)
    }
}

impl std::error::Error for Named {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.error)
    }
}

/// Whether a file or folder could not be renamed, moved or deleted because another program has it open. Windows says no
/// more than "access denied" of a folder in which something is open.
#[must_use]
pub fn in_use(e: &io::Error) -> bool {
    Transient::SharingOrDenied.matches(e)
        || e.get_ref().and_then(|e| e.downcast_ref::<Named>()).is_some_and(|named| in_use(&named.error))
}

/// An `InvalidInput` error with `msg`.
pub(crate) fn invalid(msg: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, msg.into())
}

/// The components of `path` as Windows compares them: absolute (`std::path::absolute`, so `..`, trailing dots and
/// spaces are resolved as GetFullPathNameW does, without I/O), lowercase, `\\?\C:` and `C:` alike.
pub(crate) fn path_key(path: &Path) -> Vec<String> {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    absolute
        .components()
        .filter_map(|c| match c {
            Component::Prefix(p) => Some(match p.kind() {
                Prefix::Disk(d) | Prefix::VerbatimDisk(d) => {
                    format!("{}:", char::from(d).to_ascii_lowercase())
                }
                Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => format!(
                    r"\\{}\{}",
                    server.to_string_lossy(),
                    share.to_string_lossy()
                )
                .to_lowercase(),
                Prefix::Verbatim(x) => format!(r"\\?\{}", x.to_string_lossy()).to_lowercase(),
                Prefix::DeviceNS(x) => format!(r"\\.\{}", x.to_string_lossy()).to_lowercase(),
            }),
            Component::RootDir | Component::CurDir => None,
            Component::ParentDir => Some("..".to_owned()),
            Component::Normal(n) => Some(n.to_string_lossy().to_lowercase()),
        })
        .collect()
}

/// `a` and `b` name the same location (case-insensitively, after making both absolute).
pub(crate) fn same_path(a: &Path, b: &Path) -> bool {
    path_key(a) == path_key(b)
}

/// `path` lies strictly below `dir`.
pub(crate) fn is_within(path: &Path, dir: &Path) -> bool {
    let (p, d) = (path_key(path), path_key(dir));
    p.len() > d.len() && p.starts_with(&d)
}

/// `path`'s parent folder, or an `InvalidInput` error for a root.
pub(crate) fn parent(path: &Path) -> io::Result<PathBuf> {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .ok_or_else(|| invalid(format!("{} has no parent folder", path.display())))
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::*;

    fn os_error(code: u32) -> io::Error {
        io::Error::from_raw_os_error(i32::try_from(code).expect("small"))
    }

    #[test]
    fn transient_errors_are_retried_with_backoff() {
        let attempts = Cell::new(0);
        let waits = RefCell::new(Vec::new());
        let result: io::Result<()> = retry_with_sleep(
            Transient::Sharing,
            Path::new("x"),
            || {
                attempts.set(attempts.get() + 1);
                Err(os_error(ERROR_SHARING_VIOLATION))
            },
            &mut |d| waits.borrow_mut().push(d.as_millis()),
        );
        assert!(result.is_err());
        assert_eq!(attempts.get(), 6);
        assert_eq!(*waits.borrow(), [25, 50, 100, 200, 400]);
    }

    #[test]
    fn access_denied_is_transient_only_for_renames_and_deletes() {
        for (kind, want_attempts) in [(Transient::Sharing, 1), (Transient::SharingOrDenied, 3)] {
            let attempts = Cell::new(0);
            let result = retry_with_sleep(
                kind,
                Path::new("x"),
                || {
                    attempts.set(attempts.get() + 1);
                    if attempts.get() < 3 {
                        Err(os_error(ERROR_ACCESS_DENIED))
                    } else {
                        Ok(7)
                    }
                },
                &mut |_| {},
            );
            assert_eq!(attempts.get(), want_attempts, "{kind:?}");
            assert_eq!(result.is_ok(), kind == Transient::SharingOrDenied);
        }
        let attempts = Cell::new(0);
        let _ = retry_with_sleep(
            Transient::SharingOrDenied,
            Path::new("x"),
            || -> io::Result<()> {
                attempts.set(attempts.get() + 1);
                Err(io::Error::from(io::ErrorKind::NotFound))
            },
            &mut |_| {},
        );
        assert_eq!(attempts.get(), 1, "other errors are returned at once");
    }

    #[test]
    fn paths_compare_like_windows() {
        assert!(same_path(
            Path::new(r"C:\Lib\Essay.md"),
            Path::new(r"c:\lib\essay.md")
        ));
        assert!(same_path(
            Path::new(r"C:\Lib\a\..\Essay.md"),
            Path::new(r"C:\lib\essay.md")
        ));
        assert!(same_path(
            Path::new(r"\\?\C:\Lib\x"),
            Path::new(r"C:\lib\X")
        ));
        assert!(!same_path(
            Path::new(r"C:\Lib\a.md"),
            Path::new(r"C:\Lib\b.md")
        ));
        assert!(is_within(
            Path::new(r"C:\Lib\sub\a.md"),
            Path::new(r"c:\lib")
        ));
        assert!(!is_within(Path::new(r"C:\Lib"), Path::new(r"C:\Lib")));
        assert!(!is_within(
            Path::new(r"C:\Library\a.md"),
            Path::new(r"C:\Lib")
        ));
        assert!(is_within(
            Path::new(r"\\server\share\Lib\a.md"),
            Path::new(r"\\SERVER\share\lib")
        ));
    }

    #[test]
    fn parent_of_a_root_is_an_error() {
        assert_eq!(
            parent(Path::new(r"C:\a\b.md")).expect("parent"),
            Path::new(r"C:\a")
        );
        assert_eq!(
            parent(Path::new("b.md")).expect_err("none").kind(),
            io::ErrorKind::InvalidInput
        );
        assert!(parent(Path::new(r"C:\")).is_err());
    }
}
