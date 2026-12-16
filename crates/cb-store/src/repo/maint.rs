//! `Maintenance`: online backups and `PRAGMA optimize` (DESIGN §4.4, §5.2, §11).

use std::path::PathBuf;

use cb_settings::fsx::{self, Retry};
use rusqlite::MAIN_DB;
use rusqlite::backup::Progress;

use crate::db::Db;
use crate::{Store, StoreError};

/// Maintenance operations; obtained from [`Store::maint`].
#[derive(Clone, Copy, Debug)]
pub struct Maintenance<'a> {
    pub(crate) store: &'a Store,
}

impl Maintenance<'_> {
    /// Writes a consistent copy of the database to `path` (rusqlite's online backup).
    ///
    /// The copy is written to `<path>.tmp` on the writer thread (so it includes every committed write and no write
    /// runs during it), then moved over `path` with `cb_settings::fsx::replace_with_retry` (a virus scanner briefly
    /// holding the old copy is retried); a failed backup never leaves a partial file at `path`.
    pub async fn backup_to(&self, path: PathBuf) -> Result<(), StoreError> {
        self.store
            .write_raw("maint.backup_to", move |conn| {
                if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
                    std::fs::create_dir_all(dir).map_err(|e| {
                        StoreError::Sqlite(format!("could not create the backup folder: {e}"))
                    })?;
                }
                let mut tmp = path.clone().into_os_string();
                tmp.push(".tmp");
                let tmp = PathBuf::from(tmp);
                let _ = std::fs::remove_file(&tmp);
                if let Err(e) = conn.backup(MAIN_DB, &tmp, None::<fn(Progress)>).db() {
                    let _ = std::fs::remove_file(&tmp);
                    return Err(e);
                }
                fsx::replace_with_retry(&tmp, &path, Retry::Standard).map_err(|e| {
                    let _ = std::fs::remove_file(&tmp);
                    StoreError::Sqlite(format!("could not move the backup into place: {e}"))
                })
            })
            .await
    }

    /// Runs `PRAGMA optimize`.
    pub async fn optimize(&self) -> Result<(), StoreError> {
        self.store
            .write_raw("maint.optimize", |conn| {
                conn.execute_batch("PRAGMA optimize").db()
            })
            .await
    }
}
