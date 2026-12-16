//! [`start`], [`StartError`], [`BackupInfo`] and [`restore_backup`] (§4.16, §9.6, §11).

use std::path::{Path, PathBuf};

use cb_api::CoreError;
use cb_settings::AppDirs;
use cb_store::StoreError;
use cb_types::Timestamp;

use crate::{CoreConfig, CoreHandle};

/// Opens the DB (about 20 ms), builds the dedicated tokio runtime "cb-core", starts the host supervisor, scheduler,
/// enricher and dialogue engine. Never waits for Ollama. Every task it spawns is wrapped in `cb_api::guard::guarded`, so
/// a task panic resolves its `Pending` with `CoreError` "internal error" and emits a Notice instead of killing anything.
///
/// If `data\crash\marker.json` exists (a fatal panic last time), it emits one Notice ("Common Book closed unexpectedly
/// at {time}. Unsaved text was journaled; see Recovery." with `NoticeAction::RevealPath(logs)`) and renames the marker
/// to `last.json`. Capture-journal records that are not yet in the DB are replayed (idempotent by `Capture::id`).
///
/// # Errors
///
/// [`StartError::Database`] when the database cannot be opened or migrated (the recovery window offers the listed
/// backups); [`StartError::Other`] for anything else (for example the runtime could not be built).
pub fn start(cfg: CoreConfig) -> Result<CoreHandle, StartError> {
    todo!("core")
}

/// Why [`start`] failed.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum StartError {
    /// The database could not be opened or migrated. `main()` shows a small recovery window instead of the workspace
    /// (§9.6): Restore from backup / Show data folder / Quit. For `StoreError::NewerSchema` (a DB written by a newer app
    /// version) it offers only Quit and Show data folder.
    #[error("the database could not be opened: {error}")]
    Database {
        /// What the store reported.
        error: StoreError,
        /// Backups found in `<data>\backups`, newest first.
        backups: Vec<BackupInfo>,
    },
    /// Any other start-up failure, already phrased for the user.
    #[error("{0}")]
    Other(CoreError),
}

/// One database backup offered by the recovery window (§5.2, §9.6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackupInfo {
    /// Absolute path of the backup file in `<data>\backups`.
    pub path: PathBuf,
    /// `daily`, `weekly` or `pre-migration-vN`.
    pub kind: String,
    /// When the backup was taken.
    pub taken_at: Timestamp,
    /// File size in bytes.
    pub bytes: u64,
}

/// Synchronous; run off the UI thread before a retry of [`start`]. Renames the current DB (and its `-wal`/`-shm`) to
/// `commonbook.broken-<timestamp>.sqlite3` (never deleted), then copies `backup` into place. The next [`start`] replays
/// the capture-journal records newer than the backup (kept 35 days, §4.4), so restoring never loses a capture.
///
/// # Errors
///
/// A user-facing `CoreError` if the broken DB cannot be moved aside or the backup cannot be copied; the current DB is
/// left as it was in that case.
pub fn restore_backup(dirs: &AppDirs, backup: &Path) -> Result<(), CoreError> {
    todo!("core")
}
