//! `Search`: FTS5 search over entries (`entry_fts`), documents (`doc_fts`) and dialogue turns (`dialogue_fts`), plus
//! BM25 and IDF helpers for retrieval (DESIGN §4.4, §5.1, §8.8).

use cb_types::{DialogueId, DocId, EntryId, SearchHit, SearchHitKind, TurnId};
use rusqlite::{Connection, params};

use super::dialogues::LISTED;
use crate::db::{Db, get_id};
use crate::fts;
use crate::{Store, StoreError};

/// Default number of hits when `limit` is 0.
const DEFAULT_LIMIT: u32 = 20;
/// Default number of scored entries for `entries_bm25` when `limit` is 0.
const DEFAULT_BM25_LIMIT: u32 = 50;
/// Tokens of context around a match in a snippet.
const SNIPPET_TOKENS: u32 = 12;

/// Something two notes can have in common.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shared {
    /// A word anywhere in the note (compared by its stem, as in the search).
    Word(String),
    /// A whole tag.
    Tag(String),
}

/// Search repository; obtained from [`Store::search`].
#[derive(Clone, Copy, Debug)]
pub struct Search<'a> {
    pub(crate) store: &'a Store,
}

impl Search<'_> {
    /// Searches entries, documents and dialogues for the user text `q` (sanitized with [`crate::fts::sanitize`]);
    /// snippets mark matches with [`crate::fts::SNIPPET_START`] / [`crate::fts::SNIPPET_END`].
    ///
    /// Trashed entries and superseded turns are left out. Score = -bm25 (higher is better); `limit` 0 means 20.
    pub async fn everything(&self, q: String, limit: u32) -> Result<Vec<SearchHit>, StoreError> {
        let Some(m) = fts::sanitize(&q) else {
            return Ok(Vec::new());
        };
        let limit = if limit == 0 { DEFAULT_LIMIT } else { limit };
        self.store
            .read(move |conn| everything_conn(conn, &m, limit))
            .await
    }

    /// BM25 scores of the entries matching an already-built FTS5 MATCH expression.
    ///
    /// Scores are -bm25 (higher is better), best first; trashed entries are left out; `limit` 0 means 50.
    pub async fn entries_bm25(
        &self,
        fts_query: String,
        limit: u32,
    ) -> Result<Vec<(EntryId, f32)>, StoreError> {
        let limit = if limit == 0 {
            DEFAULT_BM25_LIMIT
        } else {
            limit
        };
        self.store
            .read(move |conn| {
                let mut stmt = conn
                    .prepare_cached(
                        "SELECT e.id, bm25(entry_fts) AS s FROM entry_fts JOIN entries e ON e.seq = entry_fts.rowid
                         WHERE entry_fts MATCH ?1 AND e.deleted_at IS NULL ORDER BY s, e.seq DESC LIMIT ?2",
                    )
                    .db()?;
                let rows = stmt
                    .query_map(params![fts_query, limit], |r| {
                        Ok((get_id::<EntryId>(r, 0)?, -(r.get::<_, f64>(1)? as f32)))
                    })
                    .db()?;
                rows.collect::<rusqlite::Result<_>>().db()
            })
            .await
    }

    /// The notes that have each of `what`, in the same order, and how many notes there are. Trashed ones are left out.
    pub async fn having(&self, what: Vec<Shared>) -> Result<(u32, Vec<Vec<EntryId>>), StoreError> {
        self.store
            .read(move |conn| {
                let n: i64 = conn.query_row("SELECT count(*) FROM entry_fts", [], |r| r.get(0)).db()?;
                let mut stmt = conn
                    .prepare_cached(
                        "SELECT e.id FROM entry_fts JOIN entries e ON e.seq = entry_fts.rowid
                         WHERE entry_fts MATCH ?1 AND e.deleted_at IS NULL",
                    )
                    .db()?;
                let mut out = Vec::with_capacity(what.len());
                for w in what {
                    let query = match w {
                        Shared::Word(w) => fts::quote_phrase(&w),
                        Shared::Tag(t) => fts::quote_phrase(&t).map(|p| format!("tags : {p}")),
                    };
                    let Some(query) = query else {
                        out.push(Vec::new());
                        continue;
                    };
                    let ids = stmt.query_map([query], |r| get_id::<EntryId>(r, 0)).db()?;
                    out.push(ids.collect::<rusqlite::Result<Vec<_>>>().db()?);
                }
                Ok((crate::db::count_u32(n), out))
            })
            .await
    }

    /// Inverse document frequency of each term over `entry_fts` (from fts5vocab).
    ///
    /// BM25's idf, `ln((N - df + 0.5) / (df + 0.5) + 1)`, where `df` counts entries containing the term after the
    /// index's own tokenization (stemming, diacritics), so it agrees with `entry_vocab`. A term with no searchable
    /// characters gets 0.
    pub async fn idf(&self, terms: Vec<String>) -> Result<Vec<(String, f32)>, StoreError> {
        self.store
            .read(move |conn| {
                let n: i64 = conn
                    .query_row("SELECT count(*) FROM entry_fts", [], |r| r.get(0))
                    .db()?;
                let n = n as f64;
                let mut out = Vec::with_capacity(terms.len());
                for t in terms {
                    let Some(phrase) = fts::quote_phrase(&t) else {
                        out.push((t, 0.0));
                        continue;
                    };
                    let df: i64 = conn
                        .prepare_cached("SELECT count(*) FROM entry_fts WHERE entry_fts MATCH ?1")
                        .and_then(|mut s| s.query_row([phrase], |r| r.get(0)))
                        .db()?;
                    let df = df as f64;
                    let idf = ((n - df + 0.5) / (df + 0.5) + 1.0).ln();
                    out.push((t, idf as f32));
                }
                Ok(out)
            })
            .await
    }
}

fn everything_conn(conn: &Connection, m: &str, limit: u32) -> Result<Vec<SearchHit>, StoreError> {
    let mut hits: Vec<SearchHit> = Vec::new();
    {
        let mut stmt = conn
            .prepare_cached(&format!(
                "SELECT e.id, e.title, snippet(entry_fts, -1, char(57344), char(57345), '…', {SNIPPET_TOKENS}),
                   bm25(entry_fts) AS s
                 FROM entry_fts JOIN entries e ON e.seq = entry_fts.rowid
                 WHERE entry_fts MATCH ?1 AND e.deleted_at IS NULL ORDER BY s LIMIT ?2"
            ))
            .db()?;
        let rows = stmt
            .query_map(params![m, limit], |r| {
                Ok(SearchHit {
                    kind: SearchHitKind::Entry(get_id::<EntryId>(r, 0)?),
                    title: r.get(1)?,
                    snippet: r.get(2)?,
                    score: -(r.get::<_, f64>(3)? as f32),
                })
            })
            .db()?;
        for h in rows {
            hits.push(h.db()?);
        }
    }
    {
        let mut stmt = conn
            .prepare_cached(&format!(
                "SELECT d.id, ifnull(d.title, ''), d.path,
                   snippet(doc_fts, -1, char(57344), char(57345), '…', {SNIPPET_TOKENS}), bm25(doc_fts) AS s
                 FROM doc_fts JOIN documents d ON d.seq = doc_fts.rowid
                 WHERE doc_fts MATCH ?1 ORDER BY s LIMIT ?2"
            ))
            .db()?;
        let rows = stmt
            .query_map(params![m, limit], |r| {
                let title: String = r.get(1)?;
                let path: String = r.get(2)?;
                Ok(SearchHit {
                    kind: SearchHitKind::Doc(get_id::<DocId>(r, 0)?),
                    title: if title.trim().is_empty() {
                        super::docs::stem(&path)
                    } else {
                        title
                    },
                    snippet: r.get(3)?,
                    score: -(r.get::<_, f64>(4)? as f32),
                })
            })
            .db()?;
        for h in rows {
            hits.push(h.db()?);
        }
    }
    {
        let mut stmt = conn
            .prepare_cached(&format!(
                "SELECT t.dialogue_id, t.id, d.title,
                   snippet(dialogue_fts, 0, char(57344), char(57345), '…', {SNIPPET_TOKENS}), bm25(dialogue_fts) AS s
                 FROM dialogue_fts JOIN dialogue_turns t ON t.seq = dialogue_fts.rowid
                 JOIN dialogues d ON d.id = t.dialogue_id
                 WHERE dialogue_fts MATCH ?1 AND t.status <> 'superseded' AND {LISTED}
                 ORDER BY s LIMIT ?2"
            ))
            .db()?;
        let rows = stmt
            .query_map(params![m, limit], |r| {
                Ok(SearchHit {
                    kind: SearchHitKind::Turn {
                        dialogue: get_id::<DialogueId>(r, 0)?,
                        turn: get_id::<TurnId>(r, 1)?,
                    },
                    title: r.get(2)?,
                    snippet: r.get(3)?,
                    score: -(r.get::<_, f64>(4)? as f32),
                })
            })
            .db()?;
        for h in rows {
            hits.push(h.db()?);
        }
    }
    hits.sort_by(|a, b| b.score.total_cmp(&a.score));
    hits.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
    Ok(hits)
}
