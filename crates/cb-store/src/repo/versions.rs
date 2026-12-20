//! The versions of an essay that are kept without being asked for.

use cb_types::{DocId, Timestamp, kept, versions};
use jiff::tz::TimeZone;
use rusqlite::{Connection, OptionalExtension, params};

use super::docs::{Docs, require_doc};
use crate::StoreError;
use crate::db::{Db, IdBlob, get_ts, now, ts};

impl Docs<'_> {
    /// Keeps `body` as a version of the document, for a reason out of [`kept`], and thins out the automatic ones.
    /// `None` when nothing is added: the last version has this text already, or there is nothing in it.
    pub async fn keep_version(&self, doc: DocId, body: String, reason: String) -> Result<Option<i64>, StoreError> {
        if body.trim().is_empty() {
            return Ok(None);
        }
        self.store
            .write("docs.keep_version", move |tx| {
                require_doc(tx, doc)?;
                let last: Option<(i64, String, String)> = tx
                    .prepare_cached("SELECT id, reason, content FROM doc_snapshots WHERE doc_id = ?1 ORDER BY id DESC LIMIT 1")
                    .and_then(|mut s| s.query_row([doc.blob()], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional())
                    .db()?;
                if let Some((id, why, text)) = last
                    && text == body
                {
                    // It is worth keeping for good now.
                    if kept::is_automatic(&why) && !kept::is_automatic(&reason) {
                        tx.execute("UPDATE doc_snapshots SET reason = ?2 WHERE id = ?1", params![id, reason]).db()?;
                    }
                    return Ok(None);
                }
                let words = cb_text::md::counts(&body).words;
                tx.execute(
                    "INSERT INTO doc_snapshots(doc_id, content, reason, words, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![doc.blob(), body, reason, i64::from(words), ts(now())],
                )
                .db()?;
                let id = tx.last_insert_rowid();
                thin_out(tx, doc)?;
                Ok(Some(id))
            })
            .await
    }
}

/// Deletes the automatic versions of `doc` that are older than it is worth keeping so many of.
fn thin_out(conn: &Connection, doc: DocId) -> Result<(), StoreError> {
    let automatic: Vec<(i64, Timestamp)> = {
        let mut stmt = conn.prepare_cached("SELECT id, reason, created_at FROM doc_snapshots WHERE doc_id = ?1").db()?;
        let rows = stmt
            .query_map([doc.blob()], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, get_ts(r, 2)?)))
            .db()?;
        let all = rows.collect::<rusqlite::Result<Vec<_>>>().db()?;
        all.into_iter().filter(|(_, why, _)| kept::is_automatic(why)).map(|(id, _, at)| (id, at)).collect()
    };
    for id in versions::thin_out(&automatic, now(), &TimeZone::system()) {
        conn.execute("DELETE FROM doc_snapshots WHERE id = ?1", [id]).db()?;
    }
    Ok(())
}
