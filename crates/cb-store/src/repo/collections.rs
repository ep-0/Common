//! `Collections`: manual and smart collections and folios (one per document), with ordered members
//! (DESIGN §4.4, §5.1).

use std::collections::HashSet;

use cb_types::{AsideNote, CollectionId, CollectionKind, CollectionView, DocId, EntryId, EntryQuery, Folio};
use rusqlite::{Connection, OptionalExtension, params};

use super::entry_query;
use super::shared::{mark_reviewed, require_entry, summaries};
use crate::db::{Db, IdBlob, get_id, get_opt_id, now, ts};
use crate::{Store, StoreError};

/// Positions closer than this are renumbered (1.0, 2.0, ...) before a move.
const MIN_GAP: f64 = 1e-6;

/// Collection repository; obtained from [`Store::collections`].
#[derive(Clone, Copy, Debug)]
pub struct Collections<'a> {
    pub(crate) store: &'a Store,
}

/// One `collections` row as `list` reads it: id, name, kind, smart query, folio document.
type ListRow = (CollectionId, String, String, Option<String>, Option<DocId>);

impl Collections<'_> {
    /// Every collection.
    ///
    /// Oldest first. `count` is the number of live (not trashed) members; for a smart collection, the number of
    /// entries its query matches. A folio whose document no longer exists is listed as `Manual` (the store turns the
    /// folio of a replaced document into a manual collection; this also covers rows from older builds).
    pub async fn list(&self) -> Result<Vec<CollectionView>, StoreError> {
        self.store
            .read(move |conn| {
                let rows: Vec<ListRow> = {
                    let mut stmt = conn
                        .prepare_cached("SELECT id, name, kind, query, doc_id FROM collections ORDER BY created_at, id")
                        .db()?;
                    let rows = stmt
                        .query_map([], |r| {
                            Ok((get_id(r, 0)?, r.get(1)?, r.get(2)?, r.get(3)?, get_opt_id(r, 4)?))
                        })
                        .db()?;
                    rows.collect::<rusqlite::Result<_>>().db()?
                };
                let at = now();
                let mut out = Vec::with_capacity(rows.len());
                for (id, name, kind, query, doc) in rows {
                    let (kind, count) = match kind.as_str() {
                        "smart" => {
                            let query = query.unwrap_or_default();
                            let (q, _) = cb_text::query::parse_query(&query, at);
                            let n = entry_query::count(
                                conn,
                                &EntryQuery {
                                    limit: 0,
                                    ..q
                                },
                                at,
                            )?;
                            (CollectionKind::Smart { query }, n)
                        }
                        other => {
                            let n = super::shared::count(
                                conn,
                                "SELECT count(*) FROM collection_entries ce JOIN entries e ON e.id = ce.entry_id
                                 WHERE ce.collection_id = ?1 AND e.deleted_at IS NULL",
                                [id.blob()],
                            )?;
                            // A folio whose document row is gone is shown as the manual collection it has become
                            // (never with a sentinel DocId that no lookup finds); `remove` accepts it.
                            let kind = match (other, doc) {
                                ("folio", Some(doc)) => CollectionKind::Folio { doc },
                                _ => CollectionKind::Manual,
                            };
                            (kind, n)
                        }
                    };
                    out.push(CollectionView { id, name, kind, count });
                }
                Ok(out)
            })
            .await
    }

    /// Creates a collection.
    ///
    /// A document has one folio: creating a folio for a document that already has one returns the existing folio.
    pub async fn create(
        &self,
        name: String,
        kind: CollectionKind,
    ) -> Result<CollectionId, StoreError> {
        self.store
            .write("collections.create", move |tx| {
                create_conn(tx, name.trim(), &kind)
            })
            .await
    }

    /// Renames a collection.
    pub async fn rename(&self, c: CollectionId, name: String) -> Result<(), StoreError> {
        self.store
            .write("collections.rename", move |tx| {
                let n = tx
                    .execute(
                        "UPDATE collections SET name = ?2 WHERE id = ?1",
                        params![c.blob(), name.trim()],
                    )
                    .db()?;
                if n == 0 {
                    return Err(StoreError::NotFound);
                }
                Ok(())
            })
            .await
    }

    /// Removes a collection; folios cannot be removed while their doc exists.
    ///
    /// Removing the folio of an existing document answers `StoreError::Immutable`.
    pub async fn remove(&self, c: CollectionId) -> Result<(), StoreError> {
        self.store
            .write("collections.remove", move |tx| {
                let row: Option<(String, Option<DocId>)> = tx
                    .query_row(
                        "SELECT kind, doc_id FROM collections WHERE id = ?1",
                        [c.blob()],
                        |r| Ok((r.get(0)?, get_opt_id(r, 1)?)),
                    )
                    .optional()
                    .db()?;
                let Some((kind, doc)) = row else {
                    return Err(StoreError::NotFound);
                };
                if kind == "folio"
                    && let Some(doc) = doc
                {
                    let exists: bool = tx
                        .query_row(
                            "SELECT EXISTS(SELECT 1 FROM documents WHERE id = ?1)",
                            [doc.blob()],
                            |r| r.get(0),
                        )
                        .db()?;
                    if exists {
                        return Err(StoreError::Immutable);
                    }
                }
                tx.execute("DELETE FROM collections WHERE id = ?1", [c.blob()])
                    .db()?;
                Ok(())
            })
            .await
    }

    /// Adds an entry, appended: position = max + 1. Adding to a folio is a user action on the entry, so it also sets
    /// its `reviewed_at` (§5.1 Inbox).
    ///
    /// Adding an entry that is already a member keeps its place. A smart collection has no members to add
    /// (`StoreError::Immutable`).
    pub async fn add(&self, c: CollectionId, e: EntryId) -> Result<(), StoreError> {
        self.store
            .write("collections.add", move |tx| {
                let kind = collection_kind(tx, c)?;
                require_entry(tx, e)?;
                if kind == "smart" {
                    return Err(StoreError::Immutable);
                }
                tx.execute(
                    "INSERT INTO collection_entries(collection_id, entry_id, position, added_at)
                       SELECT ?1, ?2, COALESCE(MAX(position), 0) + 1, ?3 FROM collection_entries WHERE collection_id = ?1
                     ON CONFLICT(collection_id, entry_id) DO NOTHING",
                    params![c.blob(), e.blob(), ts(now())],
                )
                .db()?;
                mark_reviewed(tx, e, now())
            })
            .await
    }

    /// Removes an entry from the collection (the entry itself is untouched).
    pub async fn remove_entry(&self, c: CollectionId, e: EntryId) -> Result<(), StoreError> {
        self.store
            .write("collections.remove_entry", move |tx| {
                tx.execute(
                    "DELETE FROM collection_entries WHERE collection_id = ?1 AND entry_id = ?2",
                    params![c.blob(), e.blob()],
                )
                .db()?;
                Ok(())
            })
            .await
    }

    /// Moves `e` directly after `after` (None = first). Positions are REAL midpoints; renumbered when gaps fall below 1e-6.
    ///
    /// `NotFound` when `e` or `after` is not a member.
    pub async fn reorder(
        &self,
        c: CollectionId,
        e: EntryId,
        after: Option<EntryId>,
    ) -> Result<(), StoreError> {
        self.store
            .write("collections.reorder", move |tx| reorder_tx(tx, c, e, after))
            .await
    }

    /// The folio of document `d` with its live members in order, and whether each is cited or used in the text. Empty
    /// when the document has none; none is created.
    pub async fn folio(&self, d: DocId) -> Result<Folio, StoreError> {
        self.store
            .read(move |conn| {
                let id: Option<CollectionId> = conn
                    .query_row("SELECT id FROM collections WHERE kind = 'folio' AND doc_id = ?1", [d.blob()], |r| {
                        get_id(r, 0)
                    })
                    .optional()
                    .db()?;
                let Some(c) = id else { return Ok(Folio::default()) };
                let mut stmt = conn
                    .prepare_cached(
                        "SELECT e.seq, e.id, EXISTS (SELECT 1 FROM doc_citations dc
                           WHERE dc.doc_id = ?2 AND dc.entry_id = e.id AND dc.resource_id IS NULL)
                         FROM collection_entries ce JOIN entries e ON e.id = ce.entry_id
                         WHERE ce.collection_id = ?1 AND e.deleted_at IS NULL ORDER BY ce.position, ce.added_at",
                    )
                    .db()?;
                let rows = stmt
                    .query_map(params![c.blob(), d.blob()], |r| Ok((r.get::<_, i64>(0)?, get_id::<EntryId>(r, 1)?, r.get::<_, bool>(2)?)))
                    .db()?;
                let rows: Vec<(i64, EntryId, bool)> = rows.collect::<rusqlite::Result<_>>().db()?;
                let seqs: Vec<i64> = rows.iter().map(|(seq, _, _)| *seq).collect();
                let used: HashSet<EntryId> = rows.iter().filter(|(_, _, used)| *used).map(|(_, id, _)| *id).collect();
                let notes = summaries(conn, &seqs)?.into_iter().map(|entry| AsideNote { in_text: used.contains(&entry.id), entry });
                Ok(Folio { id, notes: notes.collect() })
            })
            .await
    }

    /// The implicit folio of document `d` (one per essay), created on first use.
    ///
    /// Named after the document's title (else its file name). `NotFound` if the document does not exist.
    pub async fn folio_for_doc(&self, d: DocId) -> Result<CollectionId, StoreError> {
        self.store
            .write("collections.folio_for_doc", move |tx| {
                let row: Option<(Option<String>, String)> = tx
                    .query_row(
                        "SELECT title, path FROM documents WHERE id = ?1",
                        [d.blob()],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()
                    .db()?;
                let Some((title, path)) = row else {
                    return Err(StoreError::NotFound);
                };
                let name = title
                    .filter(|t| !t.trim().is_empty())
                    .unwrap_or_else(|| super::docs::stem(&path));
                create_conn(tx, name.trim(), &CollectionKind::Folio { doc: d })
            })
            .await
    }
}

fn collection_kind(conn: &Connection, c: CollectionId) -> Result<String, StoreError> {
    conn.query_row(
        "SELECT kind FROM collections WHERE id = ?1",
        [c.blob()],
        |r| r.get(0),
    )
    .optional()
    .db()?
    .ok_or(StoreError::NotFound)
}

fn create_conn(
    conn: &Connection,
    name: &str,
    kind: &CollectionKind,
) -> Result<CollectionId, StoreError> {
    if let CollectionKind::Folio { doc } = kind {
        let existing: Option<CollectionId> = conn
            .query_row(
                "SELECT id FROM collections WHERE kind = 'folio' AND doc_id = ?1",
                [doc.blob()],
                |r| get_id(r, 0),
            )
            .optional()
            .db()?;
        if let Some(id) = existing {
            return Ok(id);
        }
    }
    let id = CollectionId::new();
    let (query, doc) = match kind {
        CollectionKind::Manual => (None, None),
        CollectionKind::Smart { query } => (Some(query.as_str()), None),
        CollectionKind::Folio { doc } => (None, Some(doc.blob())),
    };
    conn.execute(
        "INSERT INTO collections(id, name, kind, query, doc_id, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![id.blob(), name, kind.tag(), query, doc, ts(now())],
    )
    .db()?;
    Ok(id)
}

fn reorder_tx(
    conn: &Connection,
    c: CollectionId,
    e: EntryId,
    after: Option<EntryId>,
) -> Result<(), StoreError> {
    collection_kind(conn, c)?;
    let members: Vec<(EntryId, f64)> = {
        let mut stmt = conn
            .prepare_cached(
                "SELECT entry_id, position FROM collection_entries WHERE collection_id = ?1 ORDER BY position, added_at",
            )
            .db()?;
        let rows = stmt
            .query_map([c.blob()], |r| Ok((get_id(r, 0)?, r.get(1)?)))
            .db()?;
        rows.collect::<rusqlite::Result<_>>().db()?
    };
    if !members.iter().any(|(m, _)| *m == e) {
        return Err(StoreError::NotFound);
    }
    if let Some(a) = after {
        if a == e {
            return Ok(());
        }
        if !members.iter().any(|(m, _)| *m == a) {
            return Err(StoreError::NotFound);
        }
    }
    let others: Vec<(EntryId, f64)> = members.into_iter().filter(|(m, _)| *m != e).collect();
    // Index in `others` before which `e` goes.
    let slot = match after {
        None => 0,
        Some(a) => others
            .iter()
            .position(|(m, _)| *m == a)
            .map_or(others.len(), |i| i + 1),
    };
    let prev = slot
        .checked_sub(1)
        .and_then(|i| others.get(i))
        .map(|(_, p)| *p);
    let next = others.get(slot).map(|(_, p)| *p);
    let pos = match (prev, next) {
        (None, None) => Some(1.0),
        (None, Some(n)) => Some(n - 1.0),
        (Some(p), None) => Some(p + 1.0),
        (Some(p), Some(n)) if n - p >= MIN_GAP * 2.0 => Some(f64::midpoint(p, n)),
        (Some(_), Some(_)) => None,
    };
    match pos {
        Some(pos) if pos.is_finite() => {
            conn.execute(
                "UPDATE collection_entries SET position = ?3 WHERE collection_id = ?1 AND entry_id = ?2",
                params![c.blob(), e.blob(), pos],
            )
            .db()?;
        }
        _ => {
            // The gap is exhausted: renumber everything in the new order.
            let mut order: Vec<EntryId> = others.iter().map(|(m, _)| *m).collect();
            order.insert(slot, e);
            for (i, m) in order.iter().enumerate() {
                let pos = (i + 1) as f64;
                conn.execute(
                    "UPDATE collection_entries SET position = ?3 WHERE collection_id = ?1 AND entry_id = ?2",
                    params![c.blob(), m.blob(), pos],
                )
                .db()?;
            }
        }
    }
    Ok(())
}

/// Member entry ids of a collection in order (tests).
#[cfg(test)]
pub(crate) fn members(
    conn: &Connection,
    c: CollectionId,
) -> Result<Vec<(EntryId, f64)>, StoreError> {
    let mut stmt = conn
        .prepare_cached(
            "SELECT entry_id, position FROM collection_entries WHERE collection_id = ?1 ORDER BY position, added_at",
        )
        .db()?;
    let rows = stmt
        .query_map([c.blob()], |r| Ok((get_id(r, 0)?, r.get(1)?)))
        .db()?;
    rows.collect::<rusqlite::Result<_>>().db()
}
