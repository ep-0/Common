//! The notes that bear on a question: what was judged of them, and what the person said.

use cb_types::{EntryId, EntryKind, EntrySummary};
use rusqlite::{OptionalExtension as _, params};

use super::entries::Entries;
use super::shared::{require_entry, summaries, summary_by_id};
use crate::StoreError;
use crate::db::{Db, IdBlob};

impl Entries<'_> {
    /// The words of a note as they are now, not those of its rewording, and which version that is. `None` if it is gone.
    pub async fn wording(&self, id: EntryId) -> Result<Option<(u32, String)>, StoreError> {
        self.store
            .read(move |conn| {
                conn.prepare_cached(
                    "SELECT o.version, o.text FROM entries e
                     JOIN entry_originals o ON o.entry_id = e.id AND o.version = e.current_version WHERE e.id = ?1",
                )
                .and_then(|mut s| s.query_row([id.blob()], |r| Ok((r.get(0)?, r.get(1)?))).optional())
                .db()
            })
            .await
    }

    /// The notes that bear on the question: those the person put there first, then the best. Nothing from the trash or
    /// the archive, and nothing that was left out. What was found for earlier words of the question stays until it is
    /// judged anew.
    pub async fn gathered(&self, question: EntryId) -> Result<Vec<EntrySummary>, StoreError> {
        self.store
            .read(move |conn| {
                let mut stmt = conn
                    .prepare_cached(
                        "SELECT e.seq FROM gathered g JOIN entries e ON e.id = g.entry
                         WHERE g.question = ?1 AND g.left_out = 0 AND (g.put_there_by_person = 1 OR g.bears > 0)
                           AND e.deleted_at IS NULL AND e.archived = 0
                         ORDER BY g.put_there_by_person DESC, g.bears DESC, g.seq",
                    )
                    .db()?;
                let seqs: Vec<i64> =
                    stmt.query_map([question.blob()], |r| r.get(0)).and_then(Iterator::collect).db()?;
                summaries(conn, &seqs)
            })
            .await
    }

    /// Which of `near` are still to be judged for these words of the question, at most `limit`: what was found for earlier words of the question comes
    /// first, then `near` in its order. Other questions, the trash and the archive are left out, and so is what the
    /// person has decided.
    pub async fn not_judged(
        &self,
        question: EntryId,
        version: u32,
        near: Vec<EntryId>,
        limit: usize,
    ) -> Result<Vec<EntrySummary>, StoreError> {
        self.store
            .read(move |conn| {
                let mut stmt = conn
                    .prepare_cached(
                        "SELECT entry FROM gathered WHERE question = ?1 AND bears > 0 AND judged IS NOT ?2
                         ORDER BY bears DESC, seq",
                    )
                    .db()?;
                let earlier: Vec<EntryId> = stmt
                    .query_map(params![question.blob(), version], |r| crate::db::get_id(r, 0))
                    .and_then(Iterator::collect)
                    .db()?;
                let mut decided = conn
                    .prepare_cached(
                        "SELECT EXISTS (SELECT 1 FROM gathered WHERE question = ?1 AND entry = ?2
                                          AND (judged IS ?3 OR put_there_by_person = 1 OR left_out = 1))
                             OR NOT EXISTS (SELECT 1 FROM entries WHERE id = ?2 AND deleted_at IS NULL AND archived = 0)",
                    )
                    .db()?;
                let mut notes: Vec<EntrySummary> = Vec::new();
                for id in earlier.into_iter().chain(near) {
                    if notes.len() == limit {
                        break;
                    }
                    if id == question || notes.iter().any(|n| n.id == id) {
                        continue;
                    }
                    if decided.query_row(params![question.blob(), id.blob(), version], |r| r.get(0)).db()? {
                        continue;
                    }
                    notes.extend(summary_by_id(conn, id)?.filter(|n| n.kind != EntryKind::Question));
                }
                Ok(notes)
            })
            .await
    }

    /// Keeps how strongly each note bears on the question as it was worded in `version`; 0 is not at all. A note that
    /// was deleted for good meanwhile is passed over. What the person said is not touched.
    pub async fn put_judged(
        &self,
        question: EntryId,
        version: u32,
        judged: Vec<(EntryId, u8)>,
    ) -> Result<(), StoreError> {
        self.store
            .write("entries.put_judged", move |tx| {
                require_entry(tx, question)?;
                for (entry, bears) in &judged {
                    tx.execute(
                        "INSERT INTO gathered(question, entry, bears, judged) SELECT ?1, id, ?3, ?4 FROM entries WHERE id = ?2
                         ON CONFLICT(question, entry) DO UPDATE SET bears = excluded.bears, judged = excluded.judged",
                        params![question.blob(), entry.blob(), bears, version],
                    )
                    .db()?;
                }
                Ok(())
            })
            .await
    }

    /// The person says that the note has nothing to do with the question, or takes that back.
    pub async fn leave_out(&self, question: EntryId, entry: EntryId, out: bool) -> Result<(), StoreError> {
        self.store
            .write("entries.leave_out", move |tx| {
                require_entry(tx, question)?;
                require_entry(tx, entry)?;
                tx.execute(
                    "INSERT INTO gathered(question, entry, left_out) VALUES (?1, ?2, ?3)
                     ON CONFLICT(question, entry) DO UPDATE SET left_out = excluded.left_out",
                    params![question.blob(), entry.blob(), out],
                )
                .db()?;
                Ok(())
            })
            .await
    }

    /// The person puts a note to the question, also one that was left out before.
    pub async fn put_to(&self, question: EntryId, entry: EntryId) -> Result<(), StoreError> {
        self.store
            .write("entries.put_to", move |tx| {
                require_entry(tx, question)?;
                require_entry(tx, entry)?;
                tx.execute(
                    "INSERT INTO gathered(question, entry, put_there_by_person) VALUES (?1, ?2, 1)
                     ON CONFLICT(question, entry) DO UPDATE SET put_there_by_person = 1, left_out = 0",
                    params![question.blob(), entry.blob()],
                )
                .db()?;
                Ok(())
            })
            .await
    }
}
