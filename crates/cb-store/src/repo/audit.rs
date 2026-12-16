//! `Audit`: the `llm_audit` ring of the last 500 model calls, local only (DESIGN §4.4, §11).

use cb_types::{JobOwner, LlmAuditRecord};
use rusqlite::params;

use super::entries::counts_against_entry;
use crate::db::{Db, IdBlob, enum_str, to_json, ts};
use crate::{Store, StoreError};

/// LLM audit repository; obtained from [`Store::audit`].
#[derive(Clone, Copy, Debug)]
pub struct Audit<'a> {
    pub(crate) store: &'a Store,
}

impl Audit<'_> {
    /// Appends one record; the table keeps the last 500 calls.
    ///
    /// A generative call owned by an entry (not embedding, prewarm or calibration) also counts against that entry's
    /// current original version (`Entries::count_llm_calls`), in the same transaction.
    pub async fn record(&self, rec: LlmAuditRecord) -> Result<(), StoreError> {
        let task = enum_str(&rec.task)?;
        let lane = enum_str(&rec.lane)?;
        let issues = to_json(&rec.issues)?;
        let metrics = rec.metrics.as_ref().map(to_json).transpose()?;
        let owner = rec.owner.as_ref().map(to_json).transpose()?;
        self.store
            .write("audit.record", move |tx| {
                tx.prepare_cached(
                    "INSERT INTO llm_audit(at, task, prompt_id, prompt_version, model, lane, attempt, outcome, issues,
                       raw, metrics, owner)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                )
                .and_then(|mut s| {
                    s.execute(params![
                        ts(rec.at),
                        task,
                        rec.prompt_id,
                        rec.prompt_version,
                        rec.model,
                        lane,
                        rec.attempt,
                        rec.outcome,
                        issues,
                        rec.raw,
                        metrics,
                        owner,
                    ])
                })
                .db()?;
                if let Some(JobOwner::Entry(entry)) = rec.owner
                    && counts_against_entry(rec.task)
                {
                    tx.prepare_cached(
                        "INSERT INTO entry_llm_calls(entry_id, original_version, calls)
                           SELECT id, current_version, 1 FROM entries WHERE id = ?1
                         ON CONFLICT(entry_id, original_version) DO UPDATE SET calls = calls + 1",
                    )
                    .and_then(|mut s| s.execute([entry.blob()]))
                    .db()?;
                }
                Ok(())
            })
            .await
    }
}
