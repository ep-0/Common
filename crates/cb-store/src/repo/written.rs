//! Which essays may have something about a passage (`Search`), by the words it has.

use cb_types::{DocId, DocMeta};
use rusqlite::params;

use super::search::Search;
use crate::StoreError;
use crate::db::{Db, get_id};
use crate::fts;

/// With fewer texts than this nothing can be said about which words are common.
const ENOUGH_TEXTS: i64 = 8;

impl Search<'_> {
    /// How telling each word is, counted over the essays and the notes: BM25's idf, as in [`Search::idf`]. It is 0 for one
    /// that no essay has, and for one that is in more than half of everything.
    pub async fn telling(&self, words: Vec<String>) -> Result<Vec<(String, f32)>, StoreError> {
        self.store
            .read(move |conn| {
                let count = |sql: &str, p: &[&dyn rusqlite::ToSql]| -> Result<i64, StoreError> {
                    conn.prepare_cached(sql).and_then(|mut s| s.query_row(p, |r| r.get(0))).db()
                };
                let all = count("SELECT count(*) FROM doc_fts", &[])? + count("SELECT count(*) FROM entry_fts", &[])?;
                let mut out = Vec::with_capacity(words.len());
                for word in words {
                    let Some(phrase) = fts::quote_phrase(&word) else {
                        out.push((word, 0.));
                        continue;
                    };
                    let essays = count("SELECT count(*) FROM doc_fts WHERE doc_fts MATCH ?1", &[&phrase])?;
                    let notes = match essays {
                        0 => 0,
                        _ => count("SELECT count(*) FROM entry_fts WHERE entry_fts MATCH ?1", &[&phrase])?,
                    };
                    let with = essays + notes;
                    let common = all >= ENOUGH_TEXTS && 2 * with > all;
                    let (n, df) = (all as f64, with as f64);
                    let weight = if essays == 0 || common { 0. } else { ((n - df + 0.5) / (df + 0.5) + 1.).ln() as f32 };
                    out.push((word, weight));
                }
                Ok(out)
            })
            .await
    }

    /// The essays that have any of `words`, the ones with most of them first, without the essay `not`. Those in the trash
    /// are among them.
    pub async fn essays_with(&self, words: Vec<String>, not: Option<DocId>, limit: u32) -> Result<Vec<DocMeta>, StoreError> {
        let query = words.iter().filter_map(|w| fts::quote_phrase(w)).collect::<Vec<_>>().join(" OR ");
        if query.is_empty() {
            return Ok(Vec::new());
        }
        self.store
            .read(move |conn| {
                let mut stmt = conn
                    .prepare_cached(
                        "SELECT d.id, d.path, d.title, d.word_count, d.updated_at FROM doc_fts JOIN documents d ON d.seq = doc_fts.rowid
                         WHERE doc_fts MATCH ?1 ORDER BY bm25(doc_fts), d.seq DESC LIMIT ?2",
                    )
                    .db()?;
                // One more, for the essay that is left out.
                let rows = stmt.query_map(params![query, limit.saturating_add(1)], |r| Ok((get_id::<DocId>(r, 0)?, super::docs::doc_row(r)?))).db()?;
                let mut out = Vec::new();
                for row in rows {
                    let (id, meta) = row.db()?;
                    if Some(id) != not {
                        out.push(meta);
                    }
                }
                Ok(out)
            })
            .await
    }
}
