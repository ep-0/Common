//! `ReadingList`: further reading the person wants to get to, or has read.

use cb_types::{EntryId, ReadingFrom, ReadingItem, ResourceId};
use rusqlite::params;

use super::resources::{RESOURCE_COLS, resource_row, upsert_resource};
use crate::db::{Db, IdBlob, get_opt_id, get_opt_ts, get_ts, now, ts};
use crate::{Store, StoreError};

/// The reading list; obtained from [`Store::reading_list`].
#[derive(Clone, Copy, Debug)]
pub struct ReadingList<'a> {
    pub(crate) store: &'a Store,
}

impl ReadingList<'_> {
    /// Everything on it, the last added first. The note a reading was found for is left out while it is in the trash.
    pub async fn all(&self) -> Result<Vec<ReadingItem>, StoreError> {
        self.store
            .read(|conn| {
                let mut stmt = conn
                    .prepare_cached(&format!(
                        "SELECT {RESOURCE_COLS}, l.added_at, l.read_at, e.id, e.title
                         FROM reading_list l JOIN resources r ON r.id = l.resource_id
                           LEFT JOIN entries e ON e.id = l.from_entry AND e.deleted_at IS NULL
                         ORDER BY l.added_at DESC, r.id"
                    ))
                    .db()?;
                let rows = stmt
                    .query_map([], |row| {
                        let resource = resource_row(row)?;
                        let note: Option<EntryId> = get_opt_id(row, 14)?;
                        let title: Option<String> = row.get(15)?;
                        Ok(ReadingItem {
                            links: cb_types::links::resolve_links(&resource),
                            resource,
                            from: note.map(|note| ReadingFrom { note, title: title.unwrap_or_default() }),
                            added_at: get_ts(row, 12)?,
                            read_at: get_opt_ts(row, 13)?,
                        })
                    })
                    .db()?;
                rows.collect::<rusqlite::Result<_>>().db()
            })
            .await
    }

    /// Puts a reading on the list, or changes what the list says about it. Readings found for a passage in an essay are
    /// stored nowhere else, so the reading itself is stored too. Returns the id it is stored under.
    pub async fn put(&self, item: ReadingItem) -> Result<ResourceId, StoreError> {
        self.store
            .write("reading_list.put", move |tx| {
                let id = upsert_resource(tx, &item.resource, &ts(now()))?;
                tx.execute(
                    "INSERT INTO reading_list(resource_id, from_entry, added_at, read_at)
                     VALUES (?1, (SELECT id FROM entries WHERE id = ?2), ?3, ?4)
                     ON CONFLICT(resource_id) DO UPDATE SET added_at = excluded.added_at, read_at = excluded.read_at,
                       from_entry = COALESCE(excluded.from_entry, from_entry)",
                    params![
                        id.blob(),
                        item.from.map(|f| f.note.blob()),
                        ts(item.added_at),
                        item.read_at.map(ts),
                    ],
                )
                .db()?;
                Ok(id)
            })
            .await
    }

    /// Takes a reading off the list. The notes it was found for keep it.
    pub async fn remove(&self, id: ResourceId) -> Result<(), StoreError> {
        self.store
            .write("reading_list.remove", move |tx| {
                tx.execute("DELETE FROM reading_list WHERE resource_id = ?1", [id.blob()]).db()?;
                Ok(())
            })
            .await
    }
}
