//! The notes that were kept of a dialogue.

use cb_types::DialogueId;

use super::entries::Entries;
use crate::StoreError;
use crate::db::Db;

impl Entries<'_> {
    /// The texts of the notes that were kept of this dialogue, in all their versions. Those in the trash are not kept.
    pub async fn texts_kept_of(&self, dialogue: DialogueId) -> Result<Vec<String>, StoreError> {
        self.store
            .read(move |conn| {
                conn.prepare_cached(
                    "WITH kept AS (SELECT id FROM entries
                                   WHERE deleted_at IS NULL AND json_extract(origin, '$.dialogue') = ?1)
                     SELECT o.text FROM entry_originals o JOIN kept ON kept.id = o.entry_id
                     UNION SELECT r.text FROM refinements r JOIN kept ON kept.id = r.entry_id WHERE r.kind = 'distilled'",
                )
                .and_then(|mut s| s.query_map([dialogue.to_string()], |r| r.get(0))?.collect())
                .db()
            })
            .await
    }
}
