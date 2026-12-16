//! `Catalog`: the offline Project Gutenberg catalog (`gutenberg_books` + `gutenberg_fts`). cb-core wraps it as
//! `cb_scholar::GutenbergIndex`, so cb-scholar never depends on cb-store (DESIGN §4.4, §4.10).

use std::collections::HashMap;

use cb_types::GutenbergRow;
use rusqlite::{Connection, params};

use crate::db::{Db, count_u32, get_u32};
use crate::{Store, StoreError};

/// Default result count when `limit` is 0.
const DEFAULT_LIMIT: u32 = 20;
/// When more than this share of the catalog changes (the first import, a format change), the table is reloaded and
/// the FTS index rebuilt; below it only the changed books are written and re-indexed.
const REBUILD_SHARE: f64 = 0.25;

/// One stored book: title, authors, subjects, language, issued (NULL possible in rows written by other tools).
type Stored = [Option<String>; 5];

/// Offline Project Gutenberg catalog (gutenberg_books + gutenberg_fts); obtained from [`Store::catalog`].
#[derive(Clone, Copy, Debug)]
pub struct Catalog<'a> {
    pub(crate) store: &'a Store,
}

impl Catalog<'_> {
    /// Replaces the whole catalog in one transaction, then rebuilds the FTS index; returns the row count.
    ///
    /// A book listed twice keeps its last row. The transaction holds the single writer, so it is kept short: a
    /// refresh writes and re-indexes only the books that were added, changed or removed (a monthly catalog differs by
    /// a few hundred books out of ~75,000); only when more than a quarter of the catalog changes (the first import)
    /// is the table reloaded and the FTS index rebuilt from it. Either way the result is the same.
    pub async fn replace_all(&self, rows: Vec<GutenbergRow>) -> Result<u32, StoreError> {
        self.store
            .write("catalog.replace_all", move |tx| replace_all_tx(tx, rows))
            .await
    }

    /// Books matching an FTS5 MATCH expression.
    ///
    /// Best match first (bm25). `limit` 0 means 20.
    pub async fn search(
        &self,
        fts_query: String,
        limit: u32,
    ) -> Result<Vec<GutenbergRow>, StoreError> {
        let limit = if limit == 0 { DEFAULT_LIMIT } else { limit };
        self.store
            .read(move |conn| {
                let mut stmt = conn
                    .prepare_cached(
                        "SELECT b.id, ifnull(b.title, ''), ifnull(b.authors, ''), ifnull(b.subjects, ''),
                           ifnull(b.language, ''), ifnull(b.issued, '')
                         FROM gutenberg_fts JOIN gutenberg_books b ON b.id = gutenberg_fts.rowid
                         WHERE gutenberg_fts MATCH ?1 ORDER BY bm25(gutenberg_fts), b.id LIMIT ?2",
                    )
                    .db()?;
                let rows = stmt
                    .query_map(params![fts_query, limit], |r| {
                        Ok(GutenbergRow {
                            id: get_u32(r, 0)?,
                            title: r.get(1)?,
                            authors: r.get(2)?,
                            subjects: r.get(3)?,
                            language: r.get(4)?,
                            issued: r.get(5)?,
                        })
                    })
                    .db()?;
                rows.collect::<rusqlite::Result<_>>().db()
            })
            .await
    }

    /// Number of books in the catalog (0 = not imported yet).
    pub async fn count(&self) -> Result<u32, StoreError> {
        self.store
            .read(|conn| {
                let n: i64 = conn
                    .query_row("SELECT count(*) FROM gutenberg_books", [], |r| r.get(0))
                    .db()?;
                Ok(count_u32(n))
            })
            .await
    }
}

fn replace_all_tx(conn: &Connection, rows: Vec<GutenbergRow>) -> Result<u32, StoreError> {
    let mut wanted: HashMap<u32, GutenbergRow> = HashMap::with_capacity(rows.len());
    for r in rows {
        wanted.insert(r.id, r);
    }
    let current: HashMap<u32, Stored> = {
        let mut stmt = conn
            .prepare("SELECT id, title, authors, subjects, language, issued FROM gutenberg_books")
            .db()?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    get_u32(r, 0)?,
                    [r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?],
                ))
            })
            .db()?;
        rows.collect::<rusqlite::Result<_>>().db()?
    };
    let removed: Vec<u32> = current
        .keys()
        .filter(|id| !wanted.contains_key(id))
        .copied()
        .collect();
    let changed: Vec<&GutenbergRow> = wanted
        .values()
        .filter(|r| current.get(&r.id).is_none_or(|old| !same(old, r)))
        .collect();
    let touched = removed.len() + changed.len();
    let size = current.len().max(wanted.len()).max(1);
    let share = touched as f64 / size as f64;
    if share > REBUILD_SHARE {
        reload(conn, &wanted)?;
    } else if touched > 0 {
        let mut fts_delete = conn
            .prepare(
                "INSERT INTO gutenberg_fts(gutenberg_fts, rowid, title, authors, subjects) VALUES ('delete', ?1, ?2, ?3, ?4)",
            )
            .db()?;
        let mut fts_insert = conn
            .prepare("INSERT INTO gutenberg_fts(rowid, title, authors, subjects) VALUES (?1, ?2, ?3, ?4)")
            .db()?;
        let mut upsert = conn
            .prepare(
                "INSERT OR REPLACE INTO gutenberg_books(id, title, authors, subjects, language, issued)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )
            .db()?;
        let mut delete = conn
            .prepare("DELETE FROM gutenberg_books WHERE id = ?1")
            .db()?;
        for id in &removed {
            if let Some(old) = current.get(id) {
                fts_delete
                    .execute(params![id, old[0], old[1], old[2]])
                    .db()?;
            }
            delete.execute([id]).db()?;
        }
        for r in changed {
            if let Some(old) = current.get(&r.id) {
                fts_delete
                    .execute(params![r.id, old[0], old[1], old[2]])
                    .db()?;
            }
            upsert
                .execute(params![
                    r.id, r.title, r.authors, r.subjects, r.language, r.issued
                ])
                .db()?;
            fts_insert
                .execute(params![r.id, r.title, r.authors, r.subjects])
                .db()?;
        }
    }
    let n: i64 = conn
        .query_row("SELECT count(*) FROM gutenberg_books", [], |r| r.get(0))
        .db()?;
    Ok(count_u32(n))
}

/// Reloads the whole table and rebuilds the FTS index from it.
fn reload(conn: &Connection, wanted: &HashMap<u32, GutenbergRow>) -> Result<(), StoreError> {
    conn.execute("DELETE FROM gutenberg_books", []).db()?;
    {
        let mut stmt = conn
            .prepare(
                "INSERT INTO gutenberg_books(id, title, authors, subjects, language, issued)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )
            .db()?;
        for r in wanted.values() {
            stmt.execute(params![
                r.id, r.title, r.authors, r.subjects, r.language, r.issued
            ])
            .db()?;
        }
    }
    conn.execute(
        "INSERT INTO gutenberg_fts(gutenberg_fts) VALUES ('rebuild')",
        [],
    )
    .db()?;
    Ok(())
}

/// True when the stored book equals `r` (NULL counts as empty).
fn same(old: &Stored, r: &GutenbergRow) -> bool {
    let new = [&r.title, &r.authors, &r.subjects, &r.language, &r.issued];
    old.iter()
        .zip(new)
        .all(|(o, n)| o.as_deref().unwrap_or("") == n.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book(id: u32, title: &str) -> GutenbergRow {
        GutenbergRow {
            id,
            title: title.to_owned(),
            authors: "Author".to_owned(),
            subjects: "Subject".to_owned(),
            language: "en".to_owned(),
            issued: "2001-01-01".to_owned(),
        }
    }

    fn ids(conn: &Connection, m: &str) -> Vec<u32> {
        let mut stmt = conn
            .prepare("SELECT rowid FROM gutenberg_fts WHERE gutenberg_fts MATCH ?1 ORDER BY rowid")
            .expect("prepare");
        let rows = stmt.query_map([m], |r| r.get(0)).expect("query");
        rows.collect::<rusqlite::Result<_>>().expect("rows")
    }

    #[test]
    fn a_small_refresh_rewrites_only_the_changes_and_keeps_the_index_exact() {
        let conn = Connection::open_in_memory().expect("open");
        conn.execute_batch(crate::migrate::MIGRATIONS[0].sql)
            .expect("schema");
        let first: Vec<GutenbergRow> = (1..=20)
            .map(|i| book(i, &format!("volume{i} alpha")))
            .collect();
        assert_eq!(replace_all_tx(&conn, first.clone()).expect("import"), 20);
        assert_eq!(ids(&conn, "alpha").len(), 20);
        // One changed, one removed, one added (3 of 20: an incremental refresh).
        let mut next = first;
        next[0].title = "volume1 beta".to_owned();
        next.retain(|b| b.id != 2);
        next.push(book(21, "volume21 alpha"));
        assert_eq!(replace_all_tx(&conn, next).expect("refresh"), 20);
        assert_eq!(ids(&conn, "beta"), vec![1]);
        assert!(
            ids(&conn, "volume2").is_empty(),
            "the removed book left the index"
        );
        assert_eq!(ids(&conn, "volume21"), vec![21]);
        assert_eq!(ids(&conn, "alpha").len(), 19);
        // The index matches a full rebuild exactly.
        conn.execute_batch(
            "INSERT INTO gutenberg_fts(gutenberg_fts, rank) VALUES ('integrity-check', 1);",
        )
        .expect("integrity");
    }
}
