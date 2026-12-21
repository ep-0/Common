//! `Stages`: per-entry enrichment stage states in `stage_status`, which doubles as the durable job table
//! (DESIGN §4.4, §5.1, §8.10).

use cb_types::{EntryId, Stage, StageState, StageView};
use rusqlite::{Connection, OptionalExtension, params};

use super::shared::require_entry;
use crate::db::{Db, IdBlob, enum_str, get_enum, get_id, get_json, get_ts, now, to_json, ts};
use crate::{Store, StoreError};

/// Stage-status repository; obtained from [`Store::stages`].
#[derive(Clone, Copy, Debug)]
pub struct Stages<'a> {
    pub(crate) store: &'a Store,
}

/// The `state_tag` column value of a state (`stage_resumable` indexes queued / running / waiting).
pub(crate) fn state_tag(s: &StageState) -> &'static str {
    match s {
        StageState::Pending => "queued",
        StageState::Waiting(_) => "waiting",
        StageState::Running { .. } => "running",
        StageState::Done => "done",
        StageState::Skipped(_) => "skipped",
        StageState::Degraded(_) => "degraded",
        StageState::Failed { .. } => "failed",
    }
}

impl Stages<'_> {
    /// Records the state of one stage for one original version, with its idempotency key.
    ///
    /// Entering `Running` counts an attempt; a new original version or idempotency key starts the attempt and
    /// model-call counters again.
    pub async fn set(
        &self,
        entry: EntryId,
        original_version: u32,
        stage: Stage,
        state: StageState,
        idem_key: String,
    ) -> Result<(), StoreError> {
        self.store
            .write("stages.set", move |tx| {
                require_entry(tx, entry)?;
                let stage_s = enum_str(&stage)?;
                let prev: Option<(i64, String, i64, i64, String)> = tx
                    .prepare_cached(
                        "SELECT original_version, idem_key, attempts, llm_calls, state_tag FROM stage_status
                         WHERE entry_id = ?1 AND stage = ?2",
                    )
                    .and_then(|mut s| {
                        s.query_row(params![entry.blob(), stage_s], |r| {
                            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
                        })
                        .optional()
                    })
                    .db()?;
                let tag = state_tag(&state);
                let (mut attempts, llm_calls, was_running) = match prev {
                    Some((v, idem, attempts, calls, prev_tag))
                        if v == i64::from(original_version) && idem == idem_key =>
                    {
                        (attempts, calls, prev_tag == "running")
                    }
                    _ => (0, 0, false),
                };
                if tag == "running" && !was_running {
                    attempts += 1;
                }
                let state_json = to_json(&state)?;
                tx.prepare_cached(
                    "INSERT INTO stage_status(entry_id, stage, original_version, state, state_tag, idem_key, attempts,
                       llm_calls, not_before, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, NULL, ?9)
                     ON CONFLICT(entry_id, stage) DO UPDATE SET original_version = excluded.original_version,
                       state = excluded.state, state_tag = excluded.state_tag, idem_key = excluded.idem_key,
                       attempts = excluded.attempts, llm_calls = excluded.llm_calls, not_before = NULL,
                       updated_at = excluded.updated_at",
                )
                .and_then(|mut s| {
                    s.execute(params![
                        entry.blob(),
                        stage_s,
                        original_version,
                        state_json,
                        tag,
                        idem_key,
                        attempts,
                        llm_calls,
                        ts(now()),
                    ])
                })
                .db()?;
                Ok(())
            })
            .await
    }

    /// Every stage state of the entry.
    pub async fn get(&self, entry: EntryId) -> Result<Vec<StageView>, StoreError> {
        self.store.read(move |conn| get_conn(conn, entry)).await
    }

    /// Whether `stage` already finished for this idempotency key (re-runs skip it).
    ///
    /// Finished means `Done` or `Degraded`; skipped and failed stages run again.
    pub async fn is_done(
        &self,
        entry: EntryId,
        stage: Stage,
        idem_key: &str,
    ) -> Result<bool, StoreError> {
        let idem = idem_key.to_owned();
        let stage_s = enum_str(&stage)?;
        self.store
            .read(move |conn| {
                conn.prepare_cached(
                    "SELECT EXISTS(SELECT 1 FROM stage_status WHERE entry_id = ?1 AND stage = ?2 AND idem_key = ?3
                       AND state_tag IN ('done', 'degraded'))",
                )
                .and_then(|mut s| s.query_row(params![entry.blob(), stage_s, idem], |r| r.get(0)))
                .db()
            })
            .await
    }

    /// The live entries to link to related ones, newest first: `all`, or only those whose Link stage was never done.
    pub async fn to_link(&self, all: bool) -> Result<Vec<EntryId>, StoreError> {
        self.store
            .read(move |conn| {
                let mut stmt = conn
                    .prepare_cached(
                        "SELECT e.id FROM entries e WHERE e.deleted_at IS NULL AND (?1 OR NOT EXISTS
                           (SELECT 1 FROM stage_status s WHERE s.entry_id = e.id AND s.stage = 'link'
                            AND s.original_version = e.current_version AND s.state_tag = 'done'))
                         ORDER BY e.seq DESC",
                    )
                    .db()?;
                let rows = stmt.query_map([all], |r| get_id::<EntryId>(r, 0)).db()?;
                rows.collect::<rusqlite::Result<_>>().db()
            })
            .await
    }

    /// Whether a note was caught or changed after another was last matched with the rest: that one may lack a link to it.
    pub async fn links_are_behind(&self) -> Result<bool, StoreError> {
        self.store
            .read(|conn| {
                conn.prepare_cached(
                    "SELECT EXISTS(SELECT 1 FROM entries e JOIN stage_status s ON s.entry_id = e.id
                       WHERE e.deleted_at IS NULL AND s.stage = 'link' AND s.state_tag = 'done' AND s.updated_at <
                         (SELECT MAX(o.created_at) FROM entries n JOIN entry_originals o
                            ON o.entry_id = n.id AND o.version = n.current_version WHERE n.deleted_at IS NULL))",
                )
                .and_then(|mut s| s.query_row([], |r| r.get(0)))
                .db()
            })
            .await
    }

    /// Stages to resume after a restart: state queued | running | waiting.
    ///
    /// Stages of trashed entries are left out; oldest first.
    pub async fn resumable(&self) -> Result<Vec<(EntryId, Stage)>, StoreError> {
        self.store
            .read(move |conn| {
                let mut stmt = conn
                    .prepare_cached(
                        "SELECT s.entry_id, s.stage FROM stage_status s JOIN entries e ON e.id = s.entry_id
                         WHERE s.state_tag IN ('queued', 'running', 'waiting') AND e.deleted_at IS NULL
                         ORDER BY s.updated_at, e.seq",
                    )
                    .db()?;
                let rows = stmt
                    .query_map([], |r| Ok((get_id::<EntryId>(r, 0)?, get_enum::<Stage>(r, 1)?)))
                    .db()?;
                rows.collect::<rusqlite::Result<_>>().db()
            })
            .await
    }
}

/// Every stage state of the entry, in DAG order.
pub(crate) fn get_conn(conn: &Connection, entry: EntryId) -> Result<Vec<StageView>, StoreError> {
    let mut stmt = conn
        .prepare_cached("SELECT stage, state, updated_at FROM stage_status WHERE entry_id = ?1")
        .db()?;
    let rows = stmt
        .query_map([entry.blob()], |r| {
            Ok(StageView {
                stage: get_enum(r, 0)?,
                state: get_json(r, 1)?,
                updated_at: get_ts(r, 2)?,
            })
        })
        .db()?;
    let mut out: Vec<StageView> = rows.collect::<rusqlite::Result<_>>().db()?;
    out.sort_by_key(|v| v.stage);
    Ok(out)
}
