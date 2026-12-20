//! `Books`: the PDF files that were opened, where they were left, and the passages marked in them.

use std::path::PathBuf;

use cb_types::{BookFile, BookId, BookMark, BookMarkId};
use rusqlite::{Connection, OptionalExtension as _, Row, params};

use super::docs::path_key;
use crate::db::{Db, IdBlob, get_id, get_ts, now, path_str, ts};
use crate::{Store, StoreError};

/// The books; obtained from [`Store::books`].
#[derive(Clone, Copy, Debug)]
pub struct Books<'a> {
    pub(crate) store: &'a Store,
}

const COLS: &str = "id, path, title, author, page, place, zoom, opened_at";

fn book_row(r: &Row<'_>) -> rusqlite::Result<BookFile> {
    Ok(BookFile {
        id: get_id(r, 0)?,
        path: PathBuf::from(r.get::<_, String>(1)?),
        title: r.get(2)?,
        author: r.get(3)?,
        page: r.get(4)?,
        place: r.get(5)?,
        zoom: r.get(6)?,
        opened_at: get_ts(r, 7)?,
    })
}

fn by_path(conn: &Connection, path: &str) -> Result<Option<BookFile>, StoreError> {
    let sql = format!("SELECT {COLS} FROM books WHERE path_key = ?1");
    conn.query_row(&sql, [path_key(path)], book_row).optional().db()
}

impl Books<'_> {
    /// The book in this file, which is new if it was never opened.
    pub async fn open(&self, path: PathBuf) -> Result<BookFile, StoreError> {
        let path = path_str(&path);
        self.store
            .write("books.open", move |tx| {
                tx.execute(
                    "INSERT INTO books(id, path, path_key, opened_at) VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT(path_key) DO UPDATE SET path = excluded.path, opened_at = excluded.opened_at",
                    params![BookId::new().blob(), path, path_key(&path), ts(now())],
                )
                .db()?;
                by_path(tx, &path)?.ok_or(StoreError::NotFound)
            })
            .await
    }

    /// All of them, the one opened last first.
    pub async fn all(&self) -> Result<Vec<BookFile>, StoreError> {
        self.store
            .read(move |conn| {
                let sql = format!("SELECT {COLS} FROM books ORDER BY opened_at DESC, seq DESC");
                let mut stmt = conn.prepare_cached(&sql).db()?;
                let rows = stmt.query_map([], book_row).db()?;
                rows.collect::<rusqlite::Result<_>>().db()
            })
            .await
    }

    pub async fn one(&self, id: BookId) -> Result<BookFile, StoreError> {
        self.store
            .read(move |conn| {
                let sql = format!("SELECT {COLS} FROM books WHERE id = ?1");
                let found = conn.query_row(&sql, [id.blob()], book_row).optional().db()?;
                found.ok_or(StoreError::NotFound)
            })
            .await
    }

    /// The file was moved and is at `path` now. If that is another book already, it is that one.
    pub async fn found(&self, id: BookId, path: PathBuf) -> Result<BookFile, StoreError> {
        let path = path_str(&path);
        self.store
            .write("books.found", move |tx| {
                if by_path(tx, &path)?.is_none() {
                    let sql = "UPDATE books SET path = ?2, path_key = ?3 WHERE id = ?1";
                    tx.execute(sql, params![id.blob(), path, path_key(&path)]).db()?;
                }
                by_path(tx, &path)?.ok_or(StoreError::NotFound)
            })
            .await
    }

    pub async fn name(&self, id: BookId, title: Option<String>, author: Option<String>) -> Result<(), StoreError> {
        let there = |s: Option<String>| s.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
        let (title, author) = (there(title), there(author));
        self.store
            .write("books.name", move |tx| {
                let sql = "UPDATE books SET title = ?2, author = ?3 WHERE id = ?1";
                match tx.execute(sql, params![id.blob(), title, author]).db()? {
                    0 => Err(StoreError::NotFound),
                    _ => Ok(()),
                }
            })
            .await
    }

    /// Keeps where it is left.
    pub async fn leave(&self, id: BookId, page: u32, place: f32, zoom: f32) -> Result<(), StoreError> {
        self.store
            .write("books.leave", move |tx| {
                let sql = "UPDATE books SET page = ?2, place = ?3, zoom = ?4 WHERE id = ?1";
                tx.execute(sql, params![id.blob(), page, place, zoom]).db()?;
                Ok(())
            })
            .await
    }

    /// The passages marked in it, as they come in the book.
    pub async fn marks(&self, book: BookId) -> Result<Vec<BookMark>, StoreError> {
        self.store
            .read(move |conn| {
                let mut stmt = conn
                    .prepare_cached(
                        "SELECT id, page, start_at, end_at, words, label, created_at FROM book_marks
                         WHERE book_id = ?1 AND deleted_at IS NULL ORDER BY page, start_at, seq",
                    )
                    .db()?;
                let rows = stmt
                    .query_map([book.blob()], |r| {
                        Ok(BookMark {
                            id: get_id(r, 0)?,
                            book,
                            page: r.get(1)?,
                            start: r.get(2)?,
                            end: r.get(3)?,
                            words: r.get(4)?,
                            label: r.get(5)?,
                            created_at: get_ts(r, 6)?,
                        })
                    })
                    .db()?;
                rows.collect::<rusqlite::Result<_>>().db()
            })
            .await
    }

    pub async fn keep_mark(&self, m: BookMark) -> Result<(), StoreError> {
        self.store
            .write("books.keep_mark", move |tx| {
                tx.execute(
                    "INSERT INTO book_marks(id, book_id, page, start_at, end_at, words, label, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) ON CONFLICT(id) DO NOTHING",
                    params![m.id.blob(), m.book.blob(), m.page, m.start, m.end, m.words, m.label, ts(m.created_at)],
                )
                .db()?;
                Ok(())
            })
            .await
    }

    /// Marks it as deleted, or takes that back.
    pub async fn delete_mark(&self, id: BookMarkId, deleted: bool) -> Result<(), StoreError> {
        self.store
            .write("books.delete_mark", move |tx| {
                let at = deleted.then(|| ts(now()));
                match tx.execute("UPDATE book_marks SET deleted_at = ?2 WHERE id = ?1", params![id.blob(), at]).db()? {
                    0 => Err(StoreError::NotFound),
                    _ => Ok(()),
                }
            })
            .await
    }
}
