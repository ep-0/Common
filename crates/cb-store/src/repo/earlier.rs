//! Notes from some time ago, to come back to.

use cb_types::{EarlierNote, EntryId, Timestamp};
use rusqlite::params;

use super::entries::Entries;
use crate::StoreError;
use crate::db::{Db, IdBlob, get_id, get_ts, ts};

/// A book with fewer notes than this has none that was forgotten.
const FEWEST: i64 = 10;

/// In the words the person wrote last; the AI's rewording is no note of theirs.
const COLS: &str = "e.id, e.created_at, (SELECT o.text FROM entry_originals o WHERE o.entry_id = e.id AND o.author = 'user'
   ORDER BY o.version DESC LIMIT 1) AS words";

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<EarlierNote> {
    Ok(EarlierNote { id: get_id(r, 0)?, created_at: get_ts(r, 1)?, text: r.get(2)? })
}

impl Entries<'_> {
    /// The notes written before `before` that were not looked at for the longest time, that one first. Without the
    /// archive and the trash, and without `not`. Empty while there are only a few notes.
    pub async fn unseen_longest(
        &self,
        before: Timestamp,
        not: Option<EntryId>,
        limit: u32,
    ) -> Result<Vec<EarlierNote>, StoreError> {
        self.store
            .read(move |conn| {
                let notes: i64 = conn
                    .query_row("SELECT count(*) FROM entries WHERE deleted_at IS NULL AND archived = 0", [], |r| r.get(0))
                    .db()?;
                if notes < FEWEST {
                    return Ok(Vec::new());
                }
                let mut stmt = conn
                    .prepare_cached(&format!(
                        "SELECT {COLS} FROM entries e
                         WHERE e.deleted_at IS NULL AND e.archived = 0 AND e.created_at < ?1 AND e.id IS NOT ?2 AND words <> ''
                         ORDER BY COALESCE(e.last_seen_at, ''), e.created_at LIMIT ?3"
                    ))
                    .db()?;
                let rows = stmt.query_map(params![ts(before), not.map(|id| id.blob()), limit], row).db()?;
                rows.collect::<rusqlite::Result<_>>().db()
            })
            .await
    }

    /// The note `id` as [`Self::unseen_longest`] gives it. `None` once it is in the archive or the trash.
    pub async fn as_earlier(&self, id: EntryId) -> Result<Option<EarlierNote>, StoreError> {
        use rusqlite::OptionalExtension as _;
        self.store
            .read(move |conn| {
                conn.prepare_cached(&format!(
                    "SELECT {COLS} FROM entries e WHERE e.id = ?1 AND e.deleted_at IS NULL AND e.archived = 0 AND words <> ''"
                ))
                .and_then(|mut s| s.query_row([id.blob()], row).optional())
                .db()
            })
            .await
    }
}
