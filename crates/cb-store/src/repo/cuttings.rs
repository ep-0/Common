//! Passages put aside with an essay. They belong to the document, so they go where it goes, and all of them go when it is
//! deleted for good.

use cb_types::{Cutting, CuttingId, DocId};
use rusqlite::params;

use super::docs::{Docs, require_doc};
use crate::StoreError;
use crate::db::{Db, IdBlob, get_id, get_ts, now, ts};

impl Docs<'_> {
    /// Keeps `text` with the document.
    pub async fn put_aside(&self, doc: DocId, text: String) -> Result<Cutting, StoreError> {
        self.store
            .write("docs.put_aside", move |tx| {
                require_doc(tx, doc)?;
                let cutting = Cutting { id: CuttingId::new(), doc, text, created_at: now() };
                tx.execute(
                    "INSERT INTO cuttings(id, doc_id, text, created_at) VALUES (?1, ?2, ?3, ?4)",
                    params![cutting.id.blob(), doc.blob(), cutting.text, ts(cutting.created_at)],
                )
                .db()?;
                Ok(cutting)
            })
            .await
    }

    /// What is put aside with the document, the last one first.
    pub async fn cuttings(&self, doc: DocId) -> Result<Vec<Cutting>, StoreError> {
        self.store
            .read(move |conn| {
                let mut stmt = conn
                    .prepare_cached(
                        "SELECT id, text, created_at FROM cuttings WHERE doc_id = ?1 AND deleted_at IS NULL ORDER BY seq DESC",
                    )
                    .db()?;
                let rows = stmt
                    .query_map([doc.blob()], |r| {
                        Ok(Cutting { id: get_id(r, 0)?, doc, text: r.get(1)?, created_at: get_ts(r, 2)? })
                    })
                    .db()?;
                rows.collect::<rusqlite::Result<_>>().db()
            })
            .await
    }

    /// Marks a cutting as deleted, or takes that back.
    pub async fn mark_cutting(&self, id: CuttingId, deleted: bool) -> Result<(), StoreError> {
        self.store
            .write("docs.mark_cutting", move |tx| {
                let at = deleted.then(|| ts(now()));
                let n = tx.execute("UPDATE cuttings SET deleted_at = ?2 WHERE id = ?1", params![id.blob(), at]).db()?;
                if n == 0 { Err(StoreError::NotFound) } else { Ok(()) }
            })
            .await
    }
}
