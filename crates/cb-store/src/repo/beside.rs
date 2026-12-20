//! Remarks, objections and steps kept with an essay. They belong to the document, so they go where it goes, and all of
//! them go when it is deleted for good.

use cb_types::{Beside, BesideId, DocId, Quoted};
use rusqlite::{OptionalExtension as _, Row, params};

use super::docs::{Docs, require_doc};
use crate::StoreError;
use crate::db::{Db, IdBlob, enum_str, get_enum, get_id, get_ts, now, ts};

fn quoted(row: &Row<'_>, i: usize) -> rusqlite::Result<Option<Quoted>> {
    let words: Option<String> = row.get(i)?;
    let at: i64 = row.get(i + 1)?;
    Ok(words.map(|words| Quoted { words, at: usize::try_from(at).unwrap_or(0) }))
}

impl Docs<'_> {
    /// What stands beside the document, in the order the person gave it.
    pub async fn beside(&self, doc: DocId) -> Result<Vec<Beside>, StoreError> {
        self.store
            .read(move |conn| {
                let mut stmt = conn
                    .prepare_cached(
                        "SELECT id, kind, text, about, about_at, standing, answer, answer_at, follows, place, created_at
                         FROM beside WHERE doc_id = ?1 AND deleted_at IS NULL ORDER BY place, seq",
                    )
                    .db()?;
                let rows = stmt
                    .query_map([doc.blob()], |r| {
                        Ok(Beside {
                            id: get_id(r, 0)?,
                            doc,
                            kind: get_enum(r, 1)?,
                            text: r.get(2)?,
                            about: quoted(r, 3)?,
                            standing: get_enum(r, 5)?,
                            answer: quoted(r, 6)?,
                            follows: r.get(8)?,
                            place: r.get(9)?,
                            created_at: get_ts(r, 10)?,
                        })
                    })
                    .db()?;
                rows.collect::<rusqlite::Result<_>>().db()
            })
            .await
    }

    /// Keeps it as it is now, whether it was there before or not.
    pub async fn keep_beside(&self, it: Beside) -> Result<(), StoreError> {
        self.store
            .write("docs.keep_beside", move |tx| {
                require_doc(tx, it.doc)?;
                let at = |q: &Option<Quoted>| q.as_ref().map_or(0, |q| i64::try_from(q.at).unwrap_or(0));
                let words = |q: &Option<Quoted>| q.as_ref().map(|q| q.words.clone());
                tx.execute(
                    "INSERT INTO beside(id, doc_id, kind, text, about, about_at, standing, answer, answer_at, follows, place,
                                        created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
                     ON CONFLICT(id) DO UPDATE SET text = excluded.text, about = excluded.about, about_at = excluded.about_at,
                       standing = excluded.standing, answer = excluded.answer, answer_at = excluded.answer_at,
                       follows = excluded.follows, place = excluded.place",
                    params![
                        it.id.blob(),
                        it.doc.blob(),
                        enum_str(&it.kind)?,
                        it.text,
                        words(&it.about),
                        at(&it.about),
                        enum_str(&it.standing)?,
                        words(&it.answer),
                        at(&it.answer),
                        it.follows,
                        it.place,
                        ts(it.created_at)
                    ],
                )
                .db()?;
                Ok(())
            })
            .await
    }

    /// Marks it as deleted, or takes that back. The document it stands beside.
    pub async fn mark_beside(&self, id: BesideId, deleted: bool) -> Result<DocId, StoreError> {
        self.store
            .write("docs.mark_beside", move |tx| {
                let at = deleted.then(|| ts(now()));
                let sql = "UPDATE beside SET deleted_at = ?2 WHERE id = ?1 RETURNING doc_id";
                let doc = tx.query_row(sql, params![id.blob(), at], |r| get_id(r, 0)).optional().db()?;
                doc.ok_or(StoreError::NotFound)
            })
            .await
    }
}
