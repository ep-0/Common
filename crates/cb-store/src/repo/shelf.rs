//! The list of essays held against the essays folder: every row, the rows for files found there, and their texts.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use cb_types::{DocId, DocMeta, Timestamp};
use rusqlite::{OptionalExtension, params};

use super::docs::{DOC_COLS, Docs, by_id_conn, by_path_conn, doc_row, moved_path, path_key};
use crate::StoreError;
use crate::db::{Db, IdBlob, get_id, path_str, ts};

/// A document as the list has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListedDoc {
    pub meta: DocMeta,
    /// It was opened, or found in the essays folder, and nobody took it off the list.
    pub listed: bool,
    /// The search knows it, if only by its title.
    pub in_search: bool,
}

/// A file in the essays folder that the list does not have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoundDoc {
    pub id: DocId,
    pub path: PathBuf,
    pub title: String,
    /// When the file was last written.
    pub changed_at: Timestamp,
}

impl Docs<'_> {
    /// What two spellings of one path have in common; the list has one row for it.
    #[must_use]
    pub fn key(path: &Path) -> String {
        path_key(&path_str(path))
    }

    /// Where `path` is once the file or folder `from` is called `to`; `None` when it is neither that nor inside it.
    #[must_use]
    pub fn path_after(path: &Path, from: &Path, to: &Path) -> Option<PathBuf> {
        moved_path(&path_str(path), &path_str(from), &path_str(to)).map(PathBuf::from)
    }

    /// Every document there is a row for, also what is in the trash or was taken off the list.
    pub async fn all(&self) -> Result<Vec<ListedDoc>, StoreError> {
        self.store
            .read(|conn| {
                let mut stmt = conn
                    .prepare_cached(&format!(
                        "SELECT {DOC_COLS}, last_opened_at IS NOT NULL,
                           EXISTS(SELECT 1 FROM doc_fts WHERE doc_fts.rowid = documents.seq) FROM documents ORDER BY seq"
                    ))
                    .db()?;
                let rows = stmt
                    .query_map([], |r| Ok(ListedDoc { meta: doc_row(r)?, listed: r.get(5)?, in_search: r.get(6)? }))
                    .db()?;
                rows.collect::<rusqlite::Result<_>>().db()
            })
            .await
    }

    /// Puts files found in the essays folder on the list, in one transaction. They are as old as their files, and found
    /// by their titles until [`Docs::index_found`]. One whose path has a row by now is left out. Returns how many are new.
    pub async fn list_found(&self, found: Vec<FoundDoc>) -> Result<usize, StoreError> {
        self.store
            .write("docs.list_found", move |tx| {
                let mut new = 0;
                for d in &found {
                    let path = path_str(&d.path);
                    if by_path_conn(tx, &path)?.is_some() {
                        continue;
                    }
                    tx.execute(
                        "INSERT INTO documents(id, path, path_key, title, word_count, created_at, updated_at, last_opened_at)
                         VALUES (?1, ?2, ?3, ?4, 0, ?5, ?5, ?5)",
                        params![d.id.blob(), path, path_key(&path), d.title, ts(d.changed_at)],
                    )
                    .db()?;
                    tx.execute(
                        "INSERT INTO doc_fts(rowid, title, body) VALUES (?1, ?2, '')",
                        params![tx.last_insert_rowid(), d.title],
                    )
                    .db()?;
                    new += 1;
                }
                Ok(new)
            })
            .await
    }

    /// The text the file of `doc` has since `changed_at`, for the search and for knowing it again when it moves.
    pub async fn index_found(
        &self,
        doc: DocId,
        title: String,
        body: String,
        words: u32,
        changed_at: Timestamp,
    ) -> Result<(), StoreError> {
        self.store
            .write("docs.index_found", move |tx| {
                let row: Option<(i64, String)> = tx
                    .query_row("SELECT seq, updated_at FROM documents WHERE id = ?1", [doc.blob()], |r| {
                        Ok((r.get(0)?, r.get(1)?))
                    })
                    .optional()
                    .db()?;
                let (seq, was) = row.ok_or(StoreError::NotFound)?;
                // Both have the same width, so the order of the texts is the order in time.
                let at = ts(changed_at).max(was);
                tx.execute(
                    "UPDATE documents SET title = ?2, word_count = ?3, updated_at = ?4 WHERE id = ?1",
                    params![doc.blob(), title, words, at],
                )
                .db()?;
                tx.execute("DELETE FROM doc_fts WHERE rowid = ?1", [seq]).db()?;
                tx.execute("INSERT INTO doc_fts(rowid, title, body) VALUES (?1, ?2, ?3)", params![seq, title, body]).db()?;
                Ok(())
            })
            .await
    }

    /// `doc` is called `title` from now on. The file is not needed for it, which may be only in the cloud.
    pub async fn retitle(&self, doc: DocId, title: String) -> Result<(), StoreError> {
        self.store
            .write("docs.retitle", move |tx| {
                let seq: Option<i64> =
                    tx.query_row("SELECT seq FROM documents WHERE id = ?1", [doc.blob()], |r| r.get(0)).optional().db()?;
                let seq = seq.ok_or(StoreError::NotFound)?;
                tx.execute("UPDATE documents SET title = ?2 WHERE seq = ?1", params![seq, title]).db()?;
                if tx.execute("UPDATE doc_fts SET title = ?2 WHERE rowid = ?1", params![seq, title]).db()? == 0 {
                    tx.execute("INSERT INTO doc_fts(rowid, title, body) VALUES (?1, ?2, '')", params![seq, title]).db()?;
                }
                Ok(())
            })
            .await
    }

    /// The last text known of each of `docs`: the one the search has, else that of the last version. One of which none is
    /// known is left out.
    pub async fn last_texts(&self, docs: Vec<DocId>) -> Result<HashMap<DocId, String>, StoreError> {
        self.store
            .read(move |conn| {
                let mut searched = conn
                    .prepare_cached("SELECT body FROM doc_fts WHERE rowid = (SELECT seq FROM documents WHERE id = ?1)")
                    .db()?;
                let mut kept = conn
                    .prepare_cached("SELECT content FROM doc_snapshots WHERE doc_id = ?1 ORDER BY id DESC LIMIT 1")
                    .db()?;
                let mut out = HashMap::new();
                for doc in docs {
                    let text: Option<String> = searched.query_row([doc.blob()], |r| r.get(0)).optional().db()?;
                    let text = match text.filter(|t| !t.trim().is_empty()) {
                        Some(text) => Some(text),
                        None => kept.query_row([doc.blob()], |r| r.get(0)).optional().db()?,
                    };
                    if let Some(text) = text {
                        out.insert(doc, text);
                    }
                }
                Ok(out)
            })
            .await
    }

    /// The documents that [`Docs::move_path`] would replace: the list still has them where one that moves would go.
    pub async fn in_the_way(&self, from: PathBuf, to: PathBuf) -> Result<Vec<DocMeta>, StoreError> {
        let (from, to) = (path_str(&from), path_str(&to));
        self.store
            .read(move |conn| {
                let all: Vec<(DocId, String)> = {
                    let mut stmt = conn.prepare_cached("SELECT id, path FROM documents").db()?;
                    let rows = stmt.query_map([], |r| Ok((get_id(r, 0)?, r.get(1)?))).db()?;
                    rows.collect::<rusqlite::Result<_>>().db()?
                };
                let (mut moving, mut targets) = (HashSet::new(), HashSet::new());
                for (id, path) in &all {
                    if let Some(new) = moved_path(path, &from, &to) {
                        moving.insert(*id);
                        targets.insert(path_key(&new));
                    }
                }
                let mut out = Vec::new();
                for (id, path) in &all {
                    if !moving.contains(id)
                        && targets.contains(&path_key(path))
                        && let Some(meta) = by_id_conn(conn, *id)?
                    {
                        out.push(meta);
                    }
                }
                Ok(out)
            })
            .await
    }
}
