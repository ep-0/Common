//! Schema migrations (DESIGN §5.1): numbered, `include_str!`-embedded SQL files tracked with `PRAGMA user_version`,
//! each applied in one transaction, preceded by `VACUUM INTO backups\pre-migration-v{N}.sqlite3` for an existing
//! database. A `user_version` above the newest migration is `StoreError::NewerSchema`.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags, Transaction, TransactionBehavior};

use crate::StoreError;
use crate::db::{Db, sql_err};
use crate::repo::shared::{backfill_tag_keys, refresh_all_sort_keys};
use crate::repo::{backfill_path_keys, recompute_dedupe_keys};

/// One schema step.
/// Work a migration step does in Rust after its SQL, inside the step's transaction.
type PostStep = fn(&Transaction<'_>) -> Result<(), StoreError>;

pub(crate) struct Migration {
    /// The `user_version` after this step.
    pub(crate) version: u32,
    /// The SQL, run as one batch inside the step's transaction.
    pub(crate) sql: &'static str,
    /// Work done in Rust after the SQL, in the same transaction.
    post: Option<PostStep>,
}

/// Every migration, in order. Applied migrations are never edited.
pub(crate) const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        sql: include_str!("../migrations/0001_init.sql"),
        post: None,
    },
    Migration {
        version: 2,
        sql: include_str!("../migrations/0002_store.sql"),
        post: Some(refresh_all_sort_keys),
    },
    Migration {
        version: 3,
        sql: include_str!("../migrations/0003_keys.sql"),
        post: Some(fill_keys),
    },
    Migration {
        version: 4,
        sql: include_str!("../migrations/0004_dialogues.sql"),
        post: None,
    },
    Migration {
        version: 5,
        sql: include_str!("../migrations/0005_ideas.sql"),
        post: None,
    },
    Migration {
        version: 6,
        sql: include_str!("../migrations/0006_lessons.sql"),
        post: None,
    },
    Migration {
        version: 7,
        sql: include_str!("../migrations/0007_beside.sql"),
        post: None,
    },
    Migration {
        version: 8,
        sql: include_str!("../migrations/0008_gathered.sql"),
        post: None,
    },
    Migration {
        version: 9,
        sql: include_str!("../migrations/0009_paragraph_lines.sql"),
        post: None,
    },
    Migration {
        version: 10,
        sql: include_str!("../migrations/0010_books.sql"),
        post: None,
    },
    Migration {
        version: 11,
        sql: include_str!("../migrations/0011_no_paragraph_lines.sql"),
        post: None,
    },
    Migration {
        version: 12,
        sql: include_str!("../migrations/0012_where_stopped.sql"),
        post: None,
    },
];

/// The newest schema version this build knows.
pub(crate) const HEAD: u32 = 12;

/// Migration 3 post-step: Unicode comparison keys for documents and tags (merging rows that are the same document
/// or the same tag), and resource dedupe keys that keep the case of URL paths.
fn fill_keys(tx: &Transaction<'_>) -> Result<(), StoreError> {
    backfill_path_keys(tx)?;
    backfill_tag_keys(tx)?;
    recompute_dedupe_keys(tx)
}

/// `PRAGMA user_version`.
pub(crate) fn user_version(conn: &Connection) -> Result<u32, StoreError> {
    let v: i64 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .db()?;
    Ok(u32::try_from(v.max(0)).unwrap_or(u32::MAX))
}

/// Refuses a database written by a newer app version before anything (WAL mode included) is changed in it.
pub fn refuse_newer(path: &Path) -> Result<(), StoreError> {
    if !path.exists() {
        return Ok(());
    }
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .db()?;
    let found = user_version(&conn)?;
    drop(conn);
    if found > HEAD {
        return Err(StoreError::NewerSchema {
            found,
            supported: HEAD,
        });
    }
    Ok(())
}

/// Brings the database to [`HEAD`]: backs up an existing database first, then applies each missing step in its own
/// transaction.
pub(crate) fn migrate(conn: &mut Connection, db_path: &Path) -> Result<(), StoreError> {
    let found = user_version(conn)?;
    if found > HEAD {
        return Err(StoreError::NewerSchema {
            found,
            supported: HEAD,
        });
    }
    if found == HEAD {
        return Ok(());
    }
    let objects: i64 = conn
        .query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get(0))
        .db()?;
    if objects > 0 {
        let backup =
            backup_before_migration(conn, db_path, found).map_err(|msg| StoreError::Migration {
                from: found,
                to: found + 1,
                msg,
            })?;
        tracing::info!(from = found, to = HEAD, backup = %backup.display(), "migrating the database");
    }
    for m in MIGRATIONS.iter().filter(|m| m.version > found) {
        apply(conn, m).map_err(|msg| StoreError::Migration {
            from: m.version - 1,
            to: m.version,
            msg,
        })?;
    }
    Ok(())
}

fn apply(conn: &mut Connection, m: &Migration) -> Result<(), String> {
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    tx.execute_batch(m.sql).map_err(|e| e.to_string())?;
    if let Some(post) = m.post {
        post(&tx).map_err(|e| e.to_string())?;
    }
    tx.pragma_update(None, "user_version", i64::from(m.version))
        .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}

/// `VACUUM INTO backups\pre-migration-v{found}.sqlite3` next to the database (a timestamped name if that file
/// already exists, so an earlier pre-migration copy is never overwritten). Returns the backup path.
fn backup_before_migration(
    conn: &Connection,
    db_path: &Path,
    found: u32,
) -> Result<PathBuf, String> {
    let dir = db_path
        .parent()
        .map(|p| p.join("backups"))
        .unwrap_or_else(|| PathBuf::from("backups"));
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("could not create {}: {e}", dir.display()))?;
    let mut target = dir.join(format!("pre-migration-v{found}.sqlite3"));
    if target.exists() {
        let stamp = jiff::Timestamp::now().as_second();
        target = dir.join(format!("pre-migration-v{found}-{stamp}.sqlite3"));
    }
    conn.execute("VACUUM INTO ?1", [crate::db::path_str(&target)])
        .map_err(|e| format!("the pre-migration backup failed: {}", sql_err(e)))?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrations_are_numbered_and_head_is_last() {
        for (i, m) in MIGRATIONS.iter().enumerate() {
            assert_eq!(
                m.version as usize,
                i + 1,
                "migrations are numbered 1, 2, ..."
            );
        }
        assert_eq!(MIGRATIONS.last().map(|m| m.version), Some(HEAD));
    }

    #[test]
    fn fresh_database_migrates_without_backup() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("db.sqlite3");
        let mut conn = Connection::open(&path).expect("open");
        migrate(&mut conn, &path).expect("migrate");
        assert_eq!(user_version(&conn).expect("version"), HEAD);
        assert!(
            !dir.path().join("backups").exists(),
            "no backup of an empty database"
        );
        // Idempotent.
        migrate(&mut conn, &path).expect("again");
    }

    #[test]
    fn newer_schema_is_refused() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("db.sqlite3");
        {
            let conn = Connection::open(&path).expect("open");
            conn.pragma_update(None, "user_version", 99).expect("set");
        }
        assert_eq!(
            refuse_newer(&path),
            Err(StoreError::NewerSchema {
                found: 99,
                supported: HEAD
            })
        );
        let mut conn = Connection::open(&path).expect("open");
        assert!(matches!(
            migrate(&mut conn, &path),
            Err(StoreError::NewerSchema { found: 99, .. })
        ));
    }

    #[test]
    fn failed_step_reports_its_versions_and_keeps_the_backup() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("db.sqlite3");
        let mut conn = Connection::open(&path).expect("open");
        // A version-1 database that already has a column migration 2 adds: step 2 fails.
        apply(&mut conn, &MIGRATIONS[0]).expect("v1");
        conn.execute_batch("ALTER TABLE entries ADD COLUMN title_fold TEXT")
            .expect("conflicting column");
        let err = migrate(&mut conn, &path).expect_err("step 2 fails");
        match err {
            StoreError::Migration { from, to, msg } => {
                assert_eq!((from, to), (1, 2));
                assert!(msg.contains("title_fold"), "{msg}");
            }
            other => panic!("unexpected {other:?}"),
        }
        assert_eq!(user_version(&conn).expect("version"), 1, "rolled back");
        assert!(
            dir.path()
                .join("backups")
                .join("pre-migration-v1.sqlite3")
                .exists()
        );
    }
}
