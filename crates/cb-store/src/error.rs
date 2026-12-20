//! The store's error type (DESIGN §4.4). cb-core maps it to `CoreError`; cb-semantic, cb-enrich and cb-dialogue wrap
//! it in their own error enums, which is why it is `Clone` (every frozen error enum is, §4.1).

/// Every failure a store call can report.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StoreError {
    /// SQLite reported an error (the message is rusqlite's, without note text).
    #[error("database error: {0}")]
    Sqlite(String),
    /// The operation would change append-only or immutable data (originals, refinements, a cite key).
    #[error("this data cannot be changed")]
    Immutable,
    /// The row the operation names does not exist (or is purged).
    #[error("not found")]
    NotFound,
    /// A schema migration failed; the pre-migration copy in `backups\` is untouched.
    #[error("database migration from version {from} to {to} failed: {msg}")]
    Migration {
        /// Schema version before the failed step.
        from: u32,
        /// Schema version the failed step targeted.
        to: u32,
        /// What went wrong.
        msg: String,
    },
    /// The database was written by a newer app version (`PRAGMA user_version` above the newest known migration).
    #[error(
        "the database was created by a newer version of {app} (schema {found}, this version supports {supported})",
        app = cb_types::APP_NAME
    )]
    NewerSchema {
        /// `PRAGMA user_version` found in the file.
        found: u32,
        /// Newest schema version this build knows.
        supported: u32,
    },
    /// The writer panicked while handling this op; it was rolled back and the writer restarted.
    #[error("internal database error: {0}")]
    Internal(String),
    /// The store is closed (drain-and-ack close finished, its budget elapsed, or the writer panicked more than 5 times
    /// within a minute).
    #[error("the database is closed")]
    Closed,
}
