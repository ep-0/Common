//! [`copy_database`]: a verified copy of another store's database file, for bringing notes over from the folder an
//! earlier product name used. It never writes to the source.

use std::path::Path;
use std::time::Duration;

use rusqlite::backup::Progress;
use rusqlite::config::DbConfig;
use rusqlite::{Connection, MAIN_DB, OpenFlags};

use crate::StoreError;
use crate::db::Db;

/// What [`copy_database`] copied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CopiedDatabase {
    /// Rows of `entries`: every note, trashed ones included.
    pub notes: u64,
    /// Rows of all ordinary tables together.
    pub rows: u64,
}

/// Copies the database at `from` to `to` and checks the copy before returning.
///
/// The copy is a consistent snapshot made with SQLite's online backup, so it includes changes that are still only in
/// the `-wal` file beside `from` (copying the main file alone would lose them). It is then checked: SQLite's integrity
/// check passes and every table has as many rows as the snapshot. `from` is opened read-only and is not checkpointed;
/// at most SQLite creates its empty `-wal` and `-shm` side files there.
///
/// `to` must not exist. On failure a partial copy may be left at `to`; the caller removes it.
pub fn copy_database(from: &Path, to: &Path) -> Result<CopiedDatabase, StoreError> {
    if to.try_exists().unwrap_or(true) {
        return Err(StoreError::Sqlite("the copy's target already exists".into()));
    }
    let source = Connection::open_with_flags(
        from,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .db()?;
    source.busy_timeout(Duration::from_secs(5)).db()?;
    source
        .set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)
        .db()?;
    // One read transaction around the counts and the backup: both see the same snapshot.
    source.execute_batch("BEGIN").db()?;
    let expected = row_counts(&source)?;
    source.backup(MAIN_DB, to, None::<fn(Progress)>).db()?;
    source.execute_batch("ROLLBACK").db()?;
    drop(source);

    let copy = Connection::open_with_flags(
        to,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .db()?;
    let verdict: String = copy
        .query_row("PRAGMA integrity_check(1)", [], |r| r.get(0))
        .db()?;
    if verdict != "ok" {
        return Err(StoreError::Sqlite(format!(
            "the copy failed the integrity check: {verdict}"
        )));
    }
    let found = row_counts(&copy)?;
    if found != expected {
        return Err(StoreError::Sqlite(
            "the copy does not have the same rows as the original".into(),
        ));
    }
    // Leaves one file: closing the only connection folds its -wal back in.
    copy.close().map_err(|(_, e)| e).db()?;
    std::fs::OpenOptions::new()
        .write(true)
        .open(to)
        .and_then(|f| f.sync_all())
        .map_err(|e| StoreError::Sqlite(format!("could not flush the copy to disk: {e}")))?;

    Ok(CopiedDatabase {
        notes: found
            .iter()
            .find(|(table, _)| table == "entries")
            .map_or(0, |(_, n)| *n),
        rows: found.iter().map(|(_, n)| n).sum(),
    })
}

/// `(table, rows)` for every ordinary table, by name.
fn row_counts(conn: &Connection) -> Result<Vec<(String, u64)>, StoreError> {
    let mut stmt = conn
        .prepare(
            "SELECT name FROM sqlite_master
             WHERE type = 'table' AND sql NOT LIKE 'CREATE VIRTUAL TABLE%' ORDER BY name",
        )
        .db()?;
    let tables = stmt
        .query_map([], |r| r.get::<_, String>(0))
        .db()?
        .collect::<Result<Vec<_>, _>>()
        .db()?;
    tables
        .into_iter()
        .map(|table| {
            let sql = format!("SELECT count(*) FROM \"{}\"", table.replace('"', "\"\""));
            let n = conn.query_row(&sql, [], |r| r.get::<_, i64>(0)).db()?;
            Ok((table, u64::try_from(n).unwrap_or(0)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A WAL database whose last rows exist only in the `-wal` file, as after a hard exit.
    fn with_uncheckpointed_rows(dir: &Path) -> std::path::PathBuf {
        let live = dir.join("live.sqlite3");
        let conn = Connection::open(&live).expect("open");
        conn.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;
             CREATE TABLE entries(id INTEGER PRIMARY KEY, t TEXT);
             INSERT INTO entries(t) VALUES ('one');
             PRAGMA wal_checkpoint(TRUNCATE);
             INSERT INTO entries(t) VALUES ('two'), ('three');
             CREATE TABLE \"odd \"\"name\"(x); INSERT INTO \"odd \"\"name\" VALUES (1);",
        )
        .expect("fill");
        // Copy the files while the connection is open: that is what a killed process leaves behind.
        let old = dir.join("old.sqlite3");
        for suffix in ["", "-wal"] {
            let from = format!("{}{suffix}", live.display());
            std::fs::copy(from, format!("{}{suffix}", old.display())).expect("copy");
        }
        old
    }

    #[test]
    fn keeps_rows_that_are_only_in_the_wal_and_leaves_the_source_alone() {
        let dir = tempfile::tempdir().expect("tempdir");
        let old = with_uncheckpointed_rows(dir.path());
        let wal = dir.path().join("old.sqlite3-wal");
        let before = (
            std::fs::read(&old).expect("db"),
            std::fs::read(&wal).expect("wal"),
        );
        assert!(!before.1.is_empty());

        let to = dir.path().join("new.sqlite3");
        let copied = copy_database(&old, &to).expect("copy");
        assert_eq!(copied, CopiedDatabase { notes: 3, rows: 4 });
        assert!(!dir.path().join("new.sqlite3-wal").exists());
        let n: i64 = Connection::open(&to)
            .expect("open copy")
            .query_row("SELECT count(*) FROM entries", [], |r| r.get(0))
            .expect("count");
        assert_eq!(n, 3);

        let after = (
            std::fs::read(&old).expect("db"),
            std::fs::read(&wal).expect("wal"),
        );
        assert!(before == after, "the source changed");
    }

    #[test]
    fn refuses_an_existing_target_a_missing_source_and_a_damaged_one() {
        let dir = tempfile::tempdir().expect("tempdir");
        let old = with_uncheckpointed_rows(dir.path());
        let taken = dir.path().join("taken");
        std::fs::write(&taken, b"mine").expect("write");
        copy_database(&old, &taken).expect_err("target exists");
        assert_eq!(std::fs::read(&taken).expect("read"), b"mine");

        copy_database(&dir.path().join("nothing"), &dir.path().join("a")).expect_err("no source");
        assert!(!dir.path().join("nothing").exists(), "the source is never created");

        let junk = dir.path().join("junk");
        std::fs::write(&junk, vec![7_u8; 8192]).expect("write");
        copy_database(&junk, &dir.path().join("b")).expect_err("not a database");
    }

    /// After a crash the `-shm` file can hold an index of some earlier `-wal`.
    #[test]
    fn a_stale_shm_does_not_hide_rows() {
        let dir = tempfile::tempdir().expect("tempdir");
        let old = with_uncheckpointed_rows(dir.path());
        for (i, junk) in [vec![0_u8; 32768], vec![0xA5; 32768], vec![1; 100]]
            .into_iter()
            .enumerate()
        {
            std::fs::write(dir.path().join("old.sqlite3-shm"), junk).expect("write");
            let copied = copy_database(&old, &dir.path().join(format!("new{i}"))).expect("copy");
            assert_eq!(copied.notes, 3);
        }
    }

    /// The copy keeps the old schema; opening it migrates it, and the source is not migrated.
    #[test]
    fn a_database_of_an_older_version_is_copied_as_it_is_and_then_opens() {
        let dir = tempfile::Builder::new()
            .prefix("J\u{fc}rgen \u{65e5}\u{672c} ")
            .tempdir()
            .expect("tempdir");
        let old = dir.path().join("old.sqlite3");
        let v1 = Connection::open(&old).expect("open");
        v1.execute_batch(include_str!("../migrations/0001_init.sql"))
            .expect("v1");
        v1.execute_batch("PRAGMA user_version = 1; PRAGMA journal_mode = WAL;")
            .expect("version");
        drop(v1);

        let to = dir.path().join("new.sqlite3");
        copy_database(&old, &to).expect("copy");
        drop(crate::Store::open(&to, crate::StoreOptions::default()).expect("migrate the copy"));
        let version = |p: &Path| crate::migrate::user_version(&Connection::open(p).expect("open"));
        assert_eq!(version(&to), Ok(crate::migrate::HEAD));
        assert_eq!(version(&old), Ok(1));
    }
}
