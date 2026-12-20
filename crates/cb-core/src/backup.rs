//! Backups and restoring them (§5.2, §9.6).
//!
//! A backup is a folder in `<data>\backups` named after the time it was made: the notes database, the settings, the
//! learned words and the essays' files (`essays\`, left out when they are large), with `backup.json` to say what it is.
//! It is put together in `unfinished` and renamed when every part is written and the copy of the database has passed
//! SQLite's check, so a folder with a name is always whole. `pre-migration-vN.sqlite3` files, which the store writes
//! before it changes the database's layout, are listed with them.
//!
//! Restoring needs the database closed, so it is asked for with a small file and done by [`restore_if_asked`] at the
//! next start, before anything opens the database:
//! 1. The backup's database is copied next to the present one and checked. Until then nothing has changed.
//! 2. The present state is backed up.
//! 3. The two databases change places by renaming.
//! 4. Essays that are gone come back; one that has changed since gets the older version beside it. Nothing that is
//!    there is written over.
//! 5. [`crate::start`] adds the notes written since the backup, from the capture journal (§4.4).

use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cb_docs::{Library, LibraryNode};
use cb_settings::AppDirs;
use cb_settings::fsx::atomic_write;
use cb_types::{APP_NAME, BackupKind, BackupView, Backups, CoreEvent, NoticeLevel, Restored, UserNotice};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};

use crate::adopt::{clear, flush, patiently, step};
use crate::api::Core;
use crate::start::DB_FILE;

/// In `<data>`: the backup to restore at the next start.
const ASKED: &str = "restore-next.json";
/// In `<data>`: what the last restore did, and what `start` still has to do for it.
const DONE: &str = "restored.json";
/// In a backup: what it is.
const MANIFEST: &str = "backup.json";
/// In a backup: the essays' files, as they lie in the library.
const ESSAYS: &str = "essays";
/// In `<data>\backups`: one that is being made.
const UNFINISHED: &str = "unfinished";
/// Files of the config folder that are kept with a backup.
const CONFIG_FILES: [&str; 2] = ["settings.json", "user.dic"];

/// Essays larger than this together are left out: they are the person's own files, and eleven copies add up.
const MOST_ESSAY_BYTES: u64 = 200 * 1024 * 1024;
/// What a backup leaves free on the disk.
const LEAVE_FREE: u64 = 1024 * 1024 * 1024;

/// One of each day, for the last days that have one.
const DAYS: usize = 7;
/// One of each week before that.
const WEEKS: usize = 4;
/// Backups made by hand or before a restore that are kept, newest first, of each.
const OTHERS: usize = 5;

/// Start-up is over by then.
pub(crate) const FIRST_CHECK: Duration = Duration::from_secs(30);
/// How often the app looks whether it is a new day.
pub(crate) const CHECK: Duration = Duration::from_secs(10 * 60);
/// After a backup that failed.
const TRY_AGAIN: Duration = Duration::from_secs(60 * 60);

#[derive(Serialize, Deserialize)]
struct Manifest {
    v: u32,
    kind: BackupKind,
    taken_at: Timestamp,
    notes: u64,
    /// `None`: they are not in it.
    essays: Option<u32>,
}

#[derive(Serialize, Deserialize)]
struct Asked {
    backup: String,
    at: Timestamp,
}

#[derive(Serialize, Deserialize)]
struct Done {
    /// The [`Asked::at`] this answers, so it is never done twice.
    asked: Option<Timestamp>,
    /// False while the restore is under way. After a power cut in the middle it is done again from the start.
    finished: bool,
    /// Notes captured since then are still to be added.
    add_since: Option<Timestamp>,
    result: Restored,
}

/// Why a backup was not made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum BackupError {
    DiskFull,
    Failed(String),
}

impl BackupError {
    /// A sentence for the Backups page and the status bar.
    fn say(&self) -> String {
        match self {
            BackupError::DiskFull => "The last backup was skipped because the disk is almost full.".into(),
            BackupError::Failed(_) => format!("The last backup failed. {APP_NAME} will try again in an hour."),
        }
    }

    /// The same for someone who asked for one.
    pub(crate) fn why(&self) -> String {
        match self {
            BackupError::DiskFull => "The disk is almost full. Make some room and try again.".into(),
            BackupError::Failed(e) => e.clone(),
        }
    }
}

/// What the running core remembers about backups.
#[derive(Default)]
pub(crate) struct BackupState {
    /// Held while one is made.
    pub(crate) making: tokio::sync::Mutex<()>,
    problem: Mutex<Option<String>>,
}

// ---- making them -----------------------------------------------------------------------------------------------------

/// Makes a backup of everything, now. Blocking; the database may be open and in use.
pub(crate) fn make(dirs: &AppDirs, library: &Path, kind: BackupKind, now: Timestamp) -> Result<BackupView, BackupError> {
    let failed = BackupError::Failed;
    let essays = essays_in(library);
    let essay_bytes: u64 = essays.iter().flatten().map(|(_, bytes)| bytes).sum();
    let db = dirs.data.join(DB_FILE);
    let db_bytes: u64 = ["", "-wal"].iter().map(|s| size(&with_suffix(&db, s))).sum();
    let free = cb_ollama_host::free_disk_bytes(&dirs.data);
    if free.is_some_and(|free| free < db_bytes + essay_bytes + LEAVE_FREE) {
        return Err(BackupError::DiskFull);
    }

    let work = dirs.backups.join(UNFINISHED);
    let fill = || -> Result<Manifest, String> {
        patiently(|| clear(&work)).map_err(|e| step("clear an unfinished backup", &work, &e))?;
        fs::create_dir_all(&work).map_err(|e| step("create", &work, &e))?;
        let copied = cb_store::copy_database(&db, &work.join(DB_FILE)).map_err(|e| e.to_string())?;
        for name in CONFIG_FILES {
            let from = dirs.config.join(name);
            if from.exists() {
                copy_file(&from, &work.join(name)).map_err(|e| step("copy", &from, &e))?;
            }
        }
        let essays = essays.map(|essays| copy_essays(library, &essays, &work.join(ESSAYS)));
        let manifest = Manifest { v: 1, kind, taken_at: now, notes: copied.notes, essays };
        let text = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?;
        atomic_write(&work.join(MANIFEST), text.as_bytes()).map_err(|e| step("write", &work, &e))?;
        Ok(manifest)
    };
    let finished = fill().and_then(|manifest| {
        let name = now.to_zoned_datetime(TimeZone::system()).strftime("%Y-%m-%d %H-%M-%S").to_string();
        let (id, to) = free_name(&name, |n| dirs.backups.join(n)).ok_or("no free name for the backup")?;
        patiently(|| fs::rename(&work, &to)).map_err(|e| step("finish", &to, &e))?;
        Ok(BackupView { id, kind, taken_at: now, essays: manifest.essays.is_some() })
    });
    match finished {
        Ok(view) => {
            tracing::info!(id = %view.id, ?kind, "backup made");
            for id in surplus(&list(&dirs.backups), &TimeZone::system()) {
                if let Err(e) = clear(&dirs.backups.join(&id)) {
                    tracing::warn!(%e, id, "could not remove an old backup");
                }
            }
            Ok(view)
        }
        Err(e) => {
            let _ = clear(&work);
            Err(failed(e))
        }
    }
}

/// The documents in the library with their sizes; `None` when they are too large together, or the folder cannot be
/// read. Files that are only in the cloud are left out: reading them would fetch them.
fn essays_in(library: &Path) -> Option<Vec<(PathBuf, u64)>> {
    fn walk(nodes: Vec<LibraryNode>, out: &mut Vec<(PathBuf, u64)>) {
        for n in nodes {
            if n.is_dir {
                walk(n.children, out);
            } else if !n.cloud_only {
                let bytes = size(&n.path);
                out.push((n.path, bytes));
            }
        }
    }
    let tree = Library::open(library.to_path_buf()).and_then(|l| l.list_all());
    let tree = tree.inspect_err(|e| tracing::warn!(%e, "the essays are not in this backup")).ok()?;
    let mut out = Vec::new();
    walk(tree, &mut out);
    let bytes: u64 = out.iter().map(|(_, b)| b).sum();
    if bytes > MOST_ESSAY_BYTES {
        tracing::info!(bytes, "the essays are too large for the backup");
        return None;
    }
    Some(out)
}

/// Copies the essays, keeping their folders. One that cannot be read now is left out. Returns how many were copied.
fn copy_essays(library: &Path, essays: &[(PathBuf, u64)], to: &Path) -> u32 {
    let mut copied = 0;
    for (path, _) in essays {
        let Ok(rel) = path.strip_prefix(library) else { continue };
        let dst = to.join(rel);
        let done = dst.parent().map_or(Ok(()), fs::create_dir_all).and_then(|()| copy_file(path, &dst));
        match done {
            Ok(()) => copied += 1,
            Err(e) => tracing::warn!(%e, path = %path.display(), "an essay is not in this backup"),
        }
    }
    copied
}

fn copy_file(from: &Path, to: &Path) -> io::Result<()> {
    patiently(|| fs::copy(from, to))?;
    patiently(|| flush(to))
}

/// Whether today has no backup yet, by this PC's clock.
pub(crate) fn due(list: &[BackupView], now: Timestamp, zone: &TimeZone) -> bool {
    let day = |t: Timestamp| t.to_zoned_datetime(zone.clone()).date();
    !list.iter().any(|b| matches!(b.kind, BackupKind::Daily | BackupKind::ByHand) && day(b.taken_at) == day(now))
}

/// Backups that are no longer needed (`list` is newest first).
fn surplus(list: &[BackupView], zone: &TimeZone) -> Vec<String> {
    let mut gone = Vec::new();
    let (mut days, mut weeks) = (BTreeSet::new(), BTreeSet::new());
    let (mut by_hand, mut before_restore) = (0, 0);
    for b in list {
        let date = b.taken_at.to_zoned_datetime(zone.clone()).date();
        let keep = match b.kind {
            BackupKind::Daily if days.len() < DAYS || days.contains(&date) => days.insert(date),
            BackupKind::Daily => {
                let week = date.iso_week_date();
                weeks.len() < WEEKS && weeks.insert((week.year(), week.week()))
            }
            BackupKind::ByHand => {
                by_hand += 1;
                by_hand <= OTHERS
            }
            BackupKind::BeforeRestore => {
                before_restore += 1;
                before_restore <= OTHERS
            }
            BackupKind::BeforeUpdate => true,
        };
        if !keep {
            gone.push(b.id.clone());
        }
    }
    gone
}

// ---- finding them ----------------------------------------------------------------------------------------------------

/// Every whole backup in `folder`, newest first.
pub(crate) fn list(folder: &Path) -> Vec<BackupView> {
    let Ok(entries) = fs::read_dir(folder) else { return Vec::new() };
    let mut out: Vec<BackupView> = entries.flatten().filter_map(|e| describe(&e.path())).collect();
    out.sort_by(|a, b| (b.taken_at, &b.id).cmp(&(a.taken_at, &a.id)));
    out
}

fn describe(path: &Path) -> Option<BackupView> {
    let id = path.file_name()?.to_str()?.to_owned();
    if path.is_dir() {
        let text = fs::read(path.join(MANIFEST)).ok().filter(|_| id != UNFINISHED)?;
        let m: Manifest = serde_json::from_slice(&text).ok()?;
        return path.join(DB_FILE).is_file().then_some(BackupView {
            id,
            kind: m.kind,
            taken_at: m.taken_at,
            essays: m.essays.is_some(),
        });
    }
    if !(id.starts_with("pre-migration") && id.ends_with(".sqlite3")) {
        return None;
    }
    let changed = fs::metadata(path).and_then(|m| m.modified()).ok()?;
    Some(BackupView {
        id,
        kind: BackupKind::BeforeUpdate,
        taken_at: Timestamp::try_from(changed).ok()?,
        essays: false,
    })
}

/// The newest backup whose database is sound and can be used by this version. Reads each one until it finds it.
#[must_use]
pub fn newest_good_backup(dirs: &AppDirs) -> Option<BackupView> {
    let check = dirs.data.join("checking.sqlite3");
    list(&dirs.backups).into_iter().find(|b| {
        let _ = fs::remove_file(&check);
        let sound = take_out(dirs, &b.id, &check);
        let _ = fs::remove_file(&check);
        sound.inspect_err(|e| tracing::warn!(%e, id = %b.id, "a backup can't be used")).is_ok()
    })
}

/// Copies the database of backup `id` to `to`, checked.
fn take_out(dirs: &AppDirs, id: &str, to: &Path) -> Result<(), String> {
    let mut parts = Path::new(id).components();
    if !matches!((parts.next(), parts.next()), (Some(Component::Normal(_)), None)) {
        return Err(format!("{id} is not the name of a backup"));
    }
    let path = dirs.backups.join(id);
    let db = if path.is_dir() { path.join(DB_FILE) } else { path };
    cb_store::refuse_newer(&db).map_err(|e| e.to_string())?;
    cb_store::copy_database(&db, to).map_err(|e| e.to_string())?;
    Ok(())
}

// ---- restoring them --------------------------------------------------------------------------------------------------

/// What [`restore_if_asked`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AtStart {
    Nothing,
    Done(Restored),
    /// The notes are as they were. Why, for the log and a message.
    Failed(String),
}

/// Remembers to restore backup `id` at the next start, or not to.
pub(crate) fn ask(dirs: &AppDirs, id: Option<String>) -> io::Result<()> {
    let path = dirs.data.join(ASKED);
    match id {
        Some(backup) => {
            let text = serde_json::to_vec(&Asked { backup, at: Timestamp::now() }).map_err(io::Error::other)?;
            atomic_write(&path, &text)
        }
        None => match fs::remove_file(&path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        },
    }
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

fn asked(dirs: &AppDirs) -> Option<Asked> {
    read_json(&dirs.data.join(ASKED))
}

/// Restores the backup the person asked for when the app last ran, if any. Call it before [`crate::start`], with the
/// folder the essays are in now. The request is gone afterwards, whatever happened.
#[must_use]
pub fn restore_if_asked(dirs: &AppDirs, library: &Path) -> AtStart {
    let Some(request) = asked(dirs) else { return AtStart::Nothing };
    // The request outlived the restore it asked for (its file could not be removed): never do it twice.
    let done = read_json::<Done>(&dirs.data.join(DONE)).is_some_and(|d| d.finished && d.asked == Some(request.at));
    let result = if done { AtStart::Nothing } else {
        match restore(dirs, library, &request.backup, Some(request.at)) {
            Ok(done) => AtStart::Done(done),
            Err(e) => AtStart::Failed(e),
        }
    };
    if let Err(e) = patiently(|| ask(dirs, None)) {
        tracing::warn!(%e, "could not remove the request to restore a backup");
    }
    result
}

/// Puts backup `id` in the place of the present notes. The database must not be open in any program. On an error the
/// present notes are as they were.
///
/// # Errors
///
/// What went wrong, in words.
pub fn restore_backup(dirs: &AppDirs, library: &Path, id: &str) -> Result<Restored, String> {
    restore(dirs, library, id, None)
}

fn restore(dirs: &AppDirs, library: &Path, id: &str, asked: Option<Timestamp>) -> Result<Restored, String> {
    let now = Timestamp::now();
    let view = describe(&dirs.backups.join(id)).ok_or_else(|| format!("the backup {id} is not there any more"))?;
    let incoming = dirs.data.join("restoring.sqlite3");
    for suffix in ["", "-wal", "-shm"] {
        let _ = fs::remove_file(with_suffix(&incoming, suffix));
    }
    let failed = |e: String| {
        let _ = fs::remove_file(&incoming);
        e
    };
    take_out(dirs, id, &incoming).map_err(failed)?;

    let db = dirs.data.join(DB_FILE);
    // A damaged database cannot be backed up; its file is kept then.
    let kept = !db.exists()
        || make(dirs, library, BackupKind::BeforeRestore, now)
            .inspect_err(|e| tracing::warn!(?e, "the present notes could not be backed up; keeping their file"))
            .is_ok();

    let mut result = Restored { from: view.taken_at, at: now, essays_back: 0, essays_beside: 0, essays_failed: 0 };
    let note_down = |finished: bool, result: &Restored| {
        let done = Done { asked, finished, add_since: Some(view.taken_at), result: result.clone() };
        let text = serde_json::to_vec(&done).map_err(|e| e.to_string())?;
        atomic_write(&dirs.data.join(DONE), &text).map_err(|e| step("write", &dirs.data, &e))
    };
    note_down(false, &result).map_err(failed)?;
    let replaced = dirs.data.join(format!("commonbook.replaced-{}.sqlite3", now.as_millisecond()));
    if let Err(e) = swap(&db, &incoming, &replaced) {
        let _ = fs::remove_file(dirs.data.join(DONE));
        return Err(failed(e));
    }
    if kept {
        for suffix in ["", "-wal", "-shm"] {
            let _ = fs::remove_file(with_suffix(&replaced, suffix));
        }
    }

    // From here the notes are back, and what else goes wrong is only reported.
    let backup = dirs.backups.join(id);
    bring_back_config(dirs, library, &backup);
    bring_back_essays(&backup.join(ESSAYS), library, view.taken_at, &mut result);
    if let Err(e) = note_down(true, &result) {
        tracing::warn!(%e, "could not write down what the restore did");
    }
    Ok(result)
}

/// The database at `db` goes to `aside`, and the one at `incoming` takes its place. All of it or nothing.
fn swap(db: &Path, incoming: &Path, aside: &Path) -> Result<(), String> {
    let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
    let undo = |moved: &[(PathBuf, PathBuf)]| {
        for (from, to) in moved.iter().rev() {
            if let Err(e) = patiently(|| fs::rename(to, from)) {
                tracing::error!(%e, file = %to.display(), "could not put a database file back");
            }
        }
    };
    // The `-wal` must never be left beside another database: SQLite would write it into that.
    for suffix in ["-wal", "-shm", ""] {
        let (from, to) = (with_suffix(db, suffix), with_suffix(aside, suffix));
        if !from.exists() {
            continue;
        }
        if let Err(e) = patiently(|| fs::rename(&from, &to)) {
            undo(&moved);
            return Err(step("set aside", &from, &e));
        }
        moved.push((from, to));
    }
    patiently(|| fs::rename(incoming, db)).map_err(|e| {
        undo(&moved);
        step("put in place", db, &e)
    })
}

/// Settings and learned words come back only where there are none, as on a new PC: the present ones know where the
/// essays are, and nothing in them is of a date. Failing that is no reason to stop.
fn bring_back_config(dirs: &AppDirs, library: &Path, backup: &Path) {
    for name in CONFIG_FILES {
        let (from, to) = (backup.join(name), dirs.config.join(name));
        let Ok(mut bytes) = fs::read(&from) else { continue };
        if to.try_exists().unwrap_or(true) {
            continue;
        }
        // The other PC may have had the essays in a folder this one has not.
        if name == CONFIG_FILES[0]
            && let Ok(mut settings) = serde_json::from_slice::<serde_json::Value>(&bytes)
        {
            settings["library_dir"] = serde_json::json!(library);
            bytes = settings.to_string().into_bytes();
        }
        if let Err(e) = write_new(&to, &bytes, None) {
            tracing::warn!(%e, name, "could not bring back a settings file");
        }
    }
}

/// Puts the backup's essays back without touching one that is there.
fn bring_back_essays(from: &Path, library: &Path, made: Timestamp, result: &mut Restored) {
    fn files(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() { files(&path, out) } else { out.push(path) }
        }
    }
    let mut all = Vec::new();
    files(from, &mut all);
    all.sort();
    let day = made.to_zoned_datetime(TimeZone::system()).strftime("%Y-%m-%d").to_string();
    for file in all {
        let Ok(rel) = file.strip_prefix(from) else { continue };
        match bring_back_essay(&file, &library.join(rel), &day) {
            Ok(Put::There) => {}
            Ok(Put::Back) => result.essays_back += 1,
            Ok(Put::Beside) => result.essays_beside += 1,
            Err(e) => {
                tracing::error!(%e, essay = %rel.display(), "an essay could not be put back");
                result.essays_failed += 1;
            }
        }
    }
}

enum Put {
    There,
    Back,
    Beside,
}

fn bring_back_essay(from: &Path, to: &Path, day: &str) -> io::Result<Put> {
    let bytes = fs::read(from)?;
    let changed = fs::metadata(from).and_then(|m| m.modified()).ok();
    let same = |path: &Path| fs::read(path).is_ok_and(|there| there == bytes);
    if let Some(dir) = to.parent() {
        fs::create_dir_all(dir)?;
    }
    if !to.try_exists()? {
        write_new(to, &bytes, changed)?;
        return Ok(Put::Back);
    }
    if same(to) {
        return Ok(Put::There);
    }
    let name = |p: Option<&std::ffi::OsStr>| p.map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let (stem, ext) = (name(to.file_stem()), name(to.extension()));
    for n in 1..100 {
        let number = if n == 1 { String::new() } else { format!(" {n}") };
        let beside = to.with_file_name(format!("{stem} (backup from {day}){number}.{ext}"));
        if !beside.try_exists()? {
            write_new(&beside, &bytes, changed)?;
            return Ok(Put::Beside);
        }
        if same(&beside) {
            return Ok(Put::There);
        }
    }
    Err(io::Error::other("there are a hundred older versions of it already"))
}

/// Writes a file that must not be there yet, through to the disk.
fn write_new(path: &Path, bytes: &[u8], changed: Option<std::time::SystemTime>) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    let written = file.write_all(bytes).and_then(|()| {
        changed.map_or(Ok(()), |t| file.set_modified(t))?;
        file.sync_all()
    });
    if written.is_err() {
        drop(file);
        let _ = fs::remove_file(path);
    }
    written
}

/// Notes captured after this time are to be added to a database that was just restored.
pub(crate) fn add_since(dirs: &AppDirs) -> Option<Timestamp> {
    read_json::<Done>(&dirs.data.join(DONE))?.add_since
}

/// `start` has done its part of the restore.
pub(crate) fn settled(dirs: &AppDirs) {
    let path = dirs.data.join(DONE);
    let Some(mut done) = read_json::<Done>(&path) else { return };
    done.add_since = None;
    let written = serde_json::to_vec(&done).map_err(io::Error::other).and_then(|text| atomic_write(&path, &text));
    if let Err(e) = written {
        tracing::warn!(%e, "could not write down that the restore is finished");
    }
}

// ---- while the app runs ----------------------------------------------------------------------------------------------

/// What the Backups page shows. Blocking.
pub(crate) fn view(c: &Core) -> Backups {
    Backups {
        list: list(&c.dirs.backups),
        folder: c.dirs.backups.clone(),
        problem: c.backup.problem.lock().unwrap_or_else(PoisonError::into_inner).clone(),
        pending: asked(&c.dirs).map(|a| a.backup),
        restored: read_json::<Done>(&c.dirs.data.join(DONE)).map(|d| d.result),
    }
}

/// Makes a backup off the runtime's own threads and tells the screens.
pub(crate) async fn back_up(c: &Arc<Core>, kind: BackupKind) -> Result<(), BackupError> {
    let _one = c.backup.making.lock().await;
    let core = Arc::clone(c);
    let made = tokio::task::spawn_blocking(move || {
        make(&core.dirs, core.library.root(), kind, Timestamp::now())
    })
    .await
    .unwrap_or_else(|e| Err(BackupError::Failed(e.to_string())));
    if let Err(BackupError::Failed(e)) = &made {
        tracing::error!(%e, "a backup failed");
    }
    *c.backup.problem.lock().unwrap_or_else(PoisonError::into_inner) = made.as_ref().err().map(BackupError::say);
    c.emit(CoreEvent::BackupsChanged);
    made.map(|_| ())
}

/// Makes the day's backup soon after the start, and the next one after midnight. A failure is told once.
pub(crate) async fn every_day(c: std::sync::Weak<Core>, first: Duration, check: Duration) {
    let mut told = false;
    let mut wait = first;
    loop {
        tokio::time::sleep(wait).await;
        wait = check;
        let Some(c) = c.upgrade().filter(|c| !c.stopped.load(Ordering::Acquire)) else { return };
        let folder = c.dirs.backups.clone();
        let made = tokio::task::spawn_blocking(move || list(&folder)).await.unwrap_or_default();
        if !due(&made, Timestamp::now(), &TimeZone::system()) {
            continue;
        }
        match back_up(&c, BackupKind::Daily).await {
            Ok(()) => told = false,
            Err(e) => {
                wait = TRY_AGAIN.max(check);
                if !std::mem::replace(&mut told, true) {
                    c.emit(CoreEvent::Notice(UserNotice::new(NoticeLevel::Warning, e.say(), "")));
                }
            }
        }
    }
}

// ---- small things ----------------------------------------------------------------------------------------------------

fn size(path: &Path) -> u64 {
    fs::metadata(path).map_or(0, |m| m.len())
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// `name`, or a numbered one, where nothing is yet.
fn free_name(name: &str, at: impl Fn(&str) -> PathBuf) -> Option<(String, PathBuf)> {
    (1..100)
        .map(|n| if n == 1 { name.to_owned() } else { format!("{name} {n}") })
        .map(|id| (at(&id), id))
        .find(|(path, _)| !path.try_exists().unwrap_or(true))
        .map(|(path, id)| (id, path))
}

#[cfg(test)]
mod tests;
