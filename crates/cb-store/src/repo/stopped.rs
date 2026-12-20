//! The line a writer leaves with an essay for next time. It belongs to the document and is not part of its text.

use cb_types::DocId;
use rusqlite::{OptionalExtension as _, params};

use super::docs::{Docs, require_doc};
use crate::StoreError;
use crate::db::{Db, IdBlob, now, ts};

impl Docs<'_> {
    /// The note left with the essay, if there is one.
    pub async fn where_stopped(&self, doc: DocId) -> Result<Option<String>, StoreError> {
        self.store
            .read(move |conn| {
                conn.prepare_cached("SELECT note FROM where_stopped WHERE doc_id = ?1")
                    .and_then(|mut s| s.query_row([doc.blob()], |r| r.get(0)).optional())
                    .db()
            })
            .await
    }

    /// Leaves this note with the essay in place of any other. An empty one, or none, takes the note away.
    pub async fn set_where_stopped(&self, doc: DocId, note: Option<String>) -> Result<(), StoreError> {
        let note = note.map(|n| n.trim().to_owned()).filter(|n| !n.is_empty());
        self.store
            .write("docs.set_where_stopped", move |tx| {
                require_doc(tx, doc)?;
                match note {
                    Some(note) => tx.execute(
                        "INSERT INTO where_stopped(doc_id, note, left_at) VALUES (?1, ?2, ?3)
                         ON CONFLICT(doc_id) DO UPDATE SET note = excluded.note, left_at = excluded.left_at",
                        params![doc.blob(), note, ts(now())],
                    ),
                    None => tx.execute("DELETE FROM where_stopped WHERE doc_id = ?1", [doc.blob()]),
                }
                .db()?;
                Ok(())
            })
            .await
    }
}
