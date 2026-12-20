//! [`adopt_previous`]: on the first start under a new product name, brings the notes, settings and API keys over from
//! the folders the earlier name used.
//!
//! The rules, in order of importance:
//! 1. The old folders are only read. They stay as a complete, working copy.
//! 2. The new folders get either everything or nothing. Files are copied into `data.incoming` and `config.incoming`,
//!    checked, flushed to the disk, and renamed into place, `data` last: a `data` folder with a database in it is the
//!    proof that the move finished. A crash or power cut before that rename leaves nothing that counts, and the next
//!    start begins again.
//! 3. A database that already exists under the new name is never touched, so this runs once.
//! 4. If it fails, the app runs on the old folders instead ([`Adopted::Failed`]) and tries again next time. It never
//!    opens an empty book while the notes are somewhere else, for example on a drive that is not connected.
//!
//! 5. It does not finish if the old app was used meanwhile ([`Adopted::OldAppRunning`]): the old folders must be exactly
//!    as they were before the copy, and their database closed, until the last rename. Otherwise a note saved there during
//!    the copy would stay behind unseen.
//!
//! Essays are not copied: they stay in the library folder they are in (`cb_settings::AppDirs` keeps using it).

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use cb_settings::AppDirs;
use jiff::Timestamp;

use crate::start::DB_FILE;

/// Written into the new `data` folder: where its contents came from. While it exists nothing is brought over again,
/// even if the database is gone.
const MARKER: &str = "brought-over.json";

/// Entries of the old `data` folder that are not copied: the database is copied by SQLite, the others are disposable.
const NOT_COPIED: [&str; 5] = [
    DB_FILE,
    "commonbook.sqlite3-wal",
    "commonbook.sqlite3-shm",
    "logs",
    "cache",
];

/// `ERROR_SHARING_VIOLATION`: another program has the file open.
const SHARING_VIOLATION: i32 = 32;

/// `FILE_SHARE_READ | FILE_SHARE_DELETE`: opening a file this way fails while another program has it open for writing.
const NO_WRITERS: u32 = 0x1 | 0x4;

/// How long a file that another program holds (a virus scanner, the old app closing) is waited for.
const PATIENCE: Duration = Duration::from_secs(3);

/// How long a second copy of the app waits for the first one to finish the move.
const OTHER_MOVE: Duration = Duration::from_secs(60);

/// Files with their size and the time they were last changed.
type Files = BTreeMap<PathBuf, (u64, Option<SystemTime>)>;

/// What [`adopt_previous`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Adopted {
    /// Nothing to bring over: a new install, or it was done before.
    Nothing,
    /// The notes are now in the new folders.
    BroughtOver {
        /// The old `data` folder (still there, unchanged).
        from: PathBuf,
        /// How many notes, trashed ones included.
        notes: u64,
    },
    /// The app is running under its earlier name, or was used while its notes were copied. It must be closed first, or
    /// what it saves would be missed. Nothing was put in place.
    OldAppRunning,
    /// The notes could not be copied. Run on these (old) folders this time.
    Failed {
        /// The folders that hold the notes.
        previous: Box<AppDirs>,
        /// Why, for the log.
        reason: String,
    },
}

/// Brings the notes over from the first of `previous` that has a database, if `new` has none yet. Blocking; call it
/// before `AppDirs::ensure`, tracing and [`crate::start`]. The caller logs the result.
#[must_use]
pub fn adopt_previous(new: &AppDirs, previous: &[AppDirs]) -> Adopted {
    if is_settled(new) {
        return Adopted::Nothing;
    }
    let Some(old) = previous
        .iter()
        .find(|dirs| may_exist(&dirs.data.join(DB_FILE)))
    else {
        return Adopted::Nothing;
    };
    let failed = |reason: String| Adopted::Failed {
        previous: Box::new(old.clone()),
        reason,
    };

    let _lock = match MoveLock::take(new) {
        Ok(lock) => lock,
        Err(e) => return failed(format!("could not prepare the new folder: {e}")),
    };
    // Another copy of the app may have done it while this one waited for the lock.
    if is_settled(new) {
        return Adopted::Nothing;
    }
    match in_use(&old.data.join(DB_FILE)) {
        Ok(false) => {}
        Ok(true) => return Adopted::OldAppRunning,
        Err(e) => return failed(format!("could not read the old database: {e}")),
    }
    match bring_over(new, old) {
        Ok(Some(notes)) => Adopted::BroughtOver {
            from: old.data.clone(),
            notes,
        },
        Ok(None) => Adopted::OldAppRunning,
        Err(reason) => failed(reason),
    }
}

/// True when the new folders already hold a database, or held one that was brought over. A folder that cannot be read
/// counts as settled: `AppDirs::ensure` or `start` then reports the real problem.
fn is_settled(new: &AppDirs) -> bool {
    [DB_FILE, MARKER]
        .iter()
        .any(|name| may_exist(&new.data.join(name)))
}

/// False only when there is certainly nothing at `path`. "Cannot tell" counts as "there", and so does a path through a
/// link (a folder someone moved to another drive) whose target is missing now: an empty book instead would look like
/// lost notes.
fn may_exist(path: &Path) -> bool {
    path.try_exists().unwrap_or(true)
        || path.ancestors().any(|p| {
            fs::symlink_metadata(p).is_ok_and(|m| m.is_symlink())
                && !p.try_exists().unwrap_or(false)
        })
}

/// Copies everything and puts it in place; the number of notes, or `None` if the old app was used meanwhile.
fn bring_over(new: &AppDirs, old: &AppDirs) -> Result<Option<u64>, String> {
    let data_in = incoming(&new.data);
    let config_in = incoming(&new.config);
    let result = (|| {
        for dir in [&data_in, &config_in] {
            clear(dir).map_err(|e| step("clear an unfinished copy", dir, &e))?;
            fs::create_dir_all(dir).map_err(|e| step("create", dir, &e))?;
        }
        let old_db = old.data.join(DB_FILE);
        let before = files_of(old)?;
        let unused = || -> Result<bool, String> {
            let open = in_use(&old_db).map_err(|e| step("read", &old_db, &e))?;
            Ok(!open && files_of(old)? == before)
        };
        let copied = cb_store::copy_database(&old_db, &data_in.join(DB_FILE))
            .map_err(|e| format!("could not copy the notes: {e}"))?;
        copy_tree(&old.data, &data_in, &NOT_COPIED)?;
        if may_exist(&old.config) {
            copy_tree(&old.config, &config_in, &[])?;
        }
        let marker = serde_json::json!({
            "from": old.data,
            "at": Timestamp::now().to_string(),
            "notes": copied.notes,
        });
        cb_settings::fsx::atomic_write(&data_in.join(MARKER), marker.to_string().as_bytes())
            .map_err(|e| step("write", &data_in, &e))?;

        if !unused()? {
            return Ok(None);
        }
        put_in_place(&config_in, &new.config)?;
        // Again, because the step above may have waited for other programs. Until the next one nothing counts.
        if !unused()? {
            return Ok(None);
        }
        put_in_place(&data_in, &new.data)?;
        Ok(Some(copied.notes))
    })();
    if !matches!(result, Ok(Some(_))) {
        // Only this function's own copies; whatever is left is cleared by the next attempt.
        let _ = clear(&data_in);
        let _ = clear(&config_in);
    }
    result
}

/// Size and time of every file in the old folders, to tell whether the old app was used (it writes to its log whenever
/// it starts). Leaves out what reading the database can change: its `-shm` file, and an empty `-wal`.
fn files_of(old: &AppDirs) -> Result<Files, String> {
    fn walk(dir: &Path, files: &mut Files) -> Result<(), String> {
        for entry in fs::read_dir(dir).map_err(|e| step("read", dir, &e))? {
            let path = entry.map_err(|e| step("read", dir, &e))?.path();
            let meta = fs::metadata(&path).map_err(|e| step("read", &path, &e))?;
            let name = path.as_os_str().to_string_lossy();
            if meta.is_dir() {
                walk(&path, files)?;
            } else if !(name.ends_with("-shm") || (name.ends_with("-wal") && meta.len() == 0)) {
                files.insert(path, (meta.len(), meta.modified().ok()));
            }
        }
        Ok(())
    }
    let mut files = Files::new();
    walk(&old.data, &mut files)?;
    if may_exist(&old.config) {
        walk(&old.config, &mut files)?;
    }
    Ok(files)
}

/// Renames a finished copy to its final name. A folder already there (the app started once without finishing a move) is
/// kept under another name if it has any file in it.
fn put_in_place(from: &Path, to: &Path) -> Result<(), String> {
    if to.try_exists().unwrap_or(true) {
        if has_files(to) {
            let aside = beside(
                to,
                &format!("before-move-{}", Timestamp::now().as_millisecond()),
            );
            patiently(|| fs::rename(to, &aside)).map_err(|e| step("set aside", to, &e))?;
        } else {
            patiently(|| clear(to)).map_err(|e| step("replace the empty folder", to, &e))?;
        }
    }
    patiently(|| fs::rename(from, to)).map_err(|e| step("move into place", to, &e))
}

/// Copies every file below `from` into the existing folder `to`, except the top-level names in `skip`, and flushes each
/// copy to the disk. Links are followed, so what they point to is copied too; one that leads nowhere is an error.
fn copy_tree(from: &Path, to: &Path, skip: &[&str]) -> Result<(), String> {
    let entries = fs::read_dir(from).map_err(|e| step("read", from, &e))?;
    for entry in entries {
        let entry = entry.map_err(|e| step("read", from, &e))?;
        let name = entry.file_name();
        if skip.iter().any(|s| name.eq_ignore_ascii_case(s)) {
            continue;
        }
        let (src, dst) = (entry.path(), to.join(&name));
        // Not `entry.metadata()`: that describes a link itself, and its size can be out of date.
        let meta = fs::metadata(&src).map_err(|e| step("read", &src, &e))?;
        if meta.is_dir() {
            fs::create_dir_all(&dst).map_err(|e| step("create", &dst, &e))?;
            copy_tree(&src, &dst, &[])?;
        } else {
            let copied = patiently(|| fs::copy(&src, &dst)).map_err(|e| step("copy", &src, &e))?;
            if copied != meta.len() {
                return Err(format!("{} changed while it was copied", src.display()));
            }
            patiently(|| flush(&dst)).map_err(|e| step("flush", &dst, &e))?;
        }
    }
    Ok(())
}

/// Writes a copied file through to the disk, so that a power cut after the final rename cannot leave it empty. This
/// needs write access: a read-only mark that came with the copy is removed (the app could not save to it either).
#[expect(
    clippy::permissions_set_readonly_false,
    reason = "on Windows this only clears the read-only attribute"
)]
pub(crate) fn flush(file: &Path) -> io::Result<()> {
    let mut rights = fs::metadata(file)?.permissions();
    if rights.readonly() {
        rights.set_readonly(false);
        fs::set_permissions(file, rights)?;
    }
    OpenOptions::new().write(true).open(file)?.sync_all()
}

/// True when another program has the file open for writing, as the running app does. Programs that only read it (a
/// backup, a scanner) do not count. Waits a moment for the file to be let go.
fn in_use(file: &Path) -> io::Result<bool> {
    let without_writers = || {
        OpenOptions::new()
            .read(true)
            .share_mode(NO_WRITERS)
            .open(file)
    };
    match patiently(without_writers) {
        Ok(_) => Ok(false),
        Err(e) if e.raw_os_error() == Some(SHARING_VIOLATION) => Ok(true),
        Err(e) => Err(e),
    }
}

/// Held by the one copy of the app that does the move.
struct MoveLock {
    file: Option<File>,
    path: PathBuf,
}

impl MoveLock {
    fn take(new: &AppDirs) -> io::Result<Self> {
        let path = beside(&new.data, "lock");
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let deadline = Instant::now() + OTHER_MOVE;
        loop {
            let open = OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .share_mode(0)
                .open(&path);
            match open {
                Ok(file) => {
                    return Ok(Self {
                        file: Some(file),
                        path,
                    });
                }
                Err(e) if Instant::now() >= deadline => return Err(e),
                // Held by the other copy, or just being deleted by it.
                Err(_) => thread::sleep(Duration::from_millis(50)),
            }
        }
    }
}

impl Drop for MoveLock {
    fn drop(&mut self) {
        drop(self.file.take());
        let _ = fs::remove_file(&self.path);
    }
}

/// Runs `f` until it succeeds, for up to [`PATIENCE`]. Only errors that other programs cause for a moment are retried.
pub(crate) fn patiently<T>(f: impl Fn() -> io::Result<T>) -> io::Result<T> {
    let deadline = Instant::now() + PATIENCE;
    loop {
        match f() {
            Err(e)
                if Instant::now() < deadline
                    && (e.raw_os_error() == Some(SHARING_VIOLATION)
                        || e.kind() == io::ErrorKind::PermissionDenied) =>
            {
                thread::sleep(Duration::from_millis(50));
            }
            done => return done,
        }
    }
}

/// Deletes a folder if it exists.
pub(crate) fn clear(dir: &Path) -> io::Result<()> {
    match fs::remove_dir_all(dir) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// True when there is a file anywhere below `dir`, or that cannot be told.
fn has_files(dir: &Path) -> bool {
    fs::read_dir(dir).map_or(true, |entries| {
        entries.into_iter().any(|entry| {
            entry.map_or(true, |e| match e.file_type() {
                Ok(kind) if kind.is_dir() => has_files(&e.path()),
                _ => true,
            })
        })
    })
}

fn incoming(dir: &Path) -> PathBuf {
    beside(dir, "incoming")
}

/// `<dir>.<suffix>`, next to `dir`.
fn beside(dir: &Path, suffix: &str) -> PathBuf {
    let mut name = dir.as_os_str().to_owned();
    name.push(".");
    name.push(suffix);
    PathBuf::from(name)
}

pub(crate) fn step(what: &str, path: &Path, e: &io::Error) -> String {
    format!("could not {what} {}: {e}", path.display())
}
