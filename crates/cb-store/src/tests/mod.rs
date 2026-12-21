//! In-crate tests of the store (DESIGN §12 cb-store list, §13 store acceptance). They live inside the crate so they can
//! inspect tables and triggers directly through the writer and reader threads.

mod bench;
mod books;
mod citations;
mod collections;
mod dialogues;
mod docs;
mod entries;
mod fts_sync;
mod gathered;
mod import;
mod inbox;
mod lessons;
mod misc;
mod reading_list;
mod recovery;
mod review_fixes;
mod schema;
mod sorting;
mod stopped;
mod supervision;

use cb_types::{Capture, EntryId, EntryKind, EntryOrigin, EntrySummary};
use rusqlite::Connection;

use crate::{Store, StoreError};

/// A fresh store in a temporary directory.
pub(crate) fn store() -> (Store, tempfile::TempDir) {
    Store::open_temp().expect("open a temporary store")
}

/// A plain quick capture of `text`.
pub(crate) fn capture(text: &str) -> Capture {
    Capture {
        id: EntryId::new(),
        text: text.to_owned(),
        origin: EntryOrigin::QuickCapture,
        kind_hint: None,
        author: None,
        work: None,
        locator: None,
        user_source: None,
        tags: Vec::new(),
        private: false,
        enrich: true,
        context: None,
    }
}

/// Creates an entry from `text` with a title derived from it.
pub(crate) async fn add(s: &Store, text: &str) -> EntrySummary {
    let title: String = text
        .split_whitespace()
        .take(4)
        .collect::<Vec<_>>()
        .join(" ");
    s.entries()
        .create(capture(text), EntryKind::Thought, title)
        .await
        .expect("create")
}

/// Runs `f` on a reader connection.
pub(crate) async fn read<T, F>(s: &Store, f: F) -> T
where
    T: Send + 'static,
    F: FnOnce(&Connection) -> rusqlite::Result<T> + Send + 'static,
{
    s.read(move |c| f(c).map_err(crate::db::sql_err))
        .await
        .expect("read")
}

/// Runs `f` in a write transaction (for raw SQL in tests).
pub(crate) async fn write<T, F>(s: &Store, f: F) -> Result<T, StoreError>
where
    T: Send + 'static,
    F: FnOnce(&Connection) -> rusqlite::Result<T> + Send + 'static,
{
    s.write("test", move |tx| f(tx).map_err(crate::db::sql_err))
        .await
}

/// Number of rows of a table (or any `SELECT count(*)` tail).
pub(crate) async fn count(s: &Store, from: &'static str) -> i64 {
    read(s, move |c| {
        c.query_row(&format!("SELECT count(*) FROM {from}"), [], |r| r.get(0))
    })
    .await
}
