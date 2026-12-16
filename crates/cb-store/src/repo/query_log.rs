//! `QueryLogRepo`: every outgoing scholarly query, per entry, behind the "Sent to the internet" disclosure
//! (DESIGN §4.4, §5.1, §11).

use cb_types::{EntryId, QueryLogEntry};
use rusqlite::{Connection, params};

use super::shared::require_entry;
use crate::db::{Db, IdBlob, enum_str, get_enum, get_opt_u32, get_ts, ts};
use crate::{Store, StoreError};

/// Query log repository; obtained from [`Store::query_log`].
#[derive(Clone, Copy, Debug)]
pub struct QueryLogRepo<'a> {
    pub(crate) store: &'a Store,
}

impl QueryLogRepo<'_> {
    /// Records one query (`entry` is `None` for user-initiated searches). `NotFound` if `entry` does not exist.
    pub async fn append(
        &self,
        entry: Option<EntryId>,
        rec: QueryLogEntry,
    ) -> Result<(), StoreError> {
        let source = enum_str(&rec.source)?;
        let trigger = enum_str(&rec.trigger)?;
        self.store
            .write("query_log.append", move |tx| {
                if let Some(e) = entry {
                    require_entry(tx, e)?;
                }
                tx.prepare_cached(
                    "INSERT INTO query_log(entry_id, source, query, trigger, sent_at, results, from_cache)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                )
                .and_then(|mut s| {
                    s.execute(params![
                        entry.map(IdBlob::blob),
                        source,
                        rec.query,
                        trigger,
                        ts(rec.sent_at),
                        rec.results,
                        rec.from_cache,
                    ])
                })
                .db()?;
                Ok(())
            })
            .await
    }

    /// Every query sent for this entry, newest first.
    pub async fn for_entry(&self, id: EntryId) -> Result<Vec<QueryLogEntry>, StoreError> {
        self.store.read(move |conn| for_entry_conn(conn, id)).await
    }
}

/// Every query sent for the entry, newest first.
pub(crate) fn for_entry_conn(
    conn: &Connection,
    id: EntryId,
) -> Result<Vec<QueryLogEntry>, StoreError> {
    let mut stmt = conn
        .prepare_cached(
            "SELECT source, query, trigger, sent_at, results, from_cache FROM query_log
             WHERE entry_id = ?1 ORDER BY sent_at DESC, id DESC",
        )
        .db()?;
    let rows = stmt
        .query_map([id.blob()], |r| {
            Ok(QueryLogEntry {
                source: get_enum(r, 0)?,
                query: r.get(1)?,
                trigger: get_enum(r, 2)?,
                sent_at: get_ts(r, 3)?,
                results: get_opt_u32(r, 4)?,
                from_cache: r.get(5)?,
            })
        })
        .db()?;
    rows.collect::<rusqlite::Result<_>>().db()
}
