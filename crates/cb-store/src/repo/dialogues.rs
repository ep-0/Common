//! `Dialogues`: dialogue rows (with the byte-stable system message) and their turns (DESIGN §4.4, §5.1, §8.9).

use cb_types::{
    Challenge, DialogueId, DialogueMode, DialogueQuery, DialogueSummary, GenMetrics, Page, Seed,
    Timestamp, TrashedDialogue, Turn, TurnId, TurnStatus,
};
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};

use crate::db::{
    Db, IdBlob, enum_str, from_json, get_enum, get_id, get_opt_id, get_opt_json, get_opt_ts, get_ts, get_u32,
    now, to_json, ts,
};
use crate::fts;
use crate::{Store, StoreError};

/// Default page size of `list` when `limit` is 0.
const DEFAULT_LIST: u32 = 50;

/// The dialogues (`d`) that lists and search show: not in the trash, and not one in which only a mode's ready-made
/// opening line or a question from a lesson stands (a way to discuss or an idea was chosen, and then nothing was said).
pub(super) const LISTED: &str = "d.deleted_at IS NULL AND NOT (d.seed_kind IN ('none', 'lesson')
  AND EXISTS (SELECT 1 FROM dialogue_turns t WHERE t.dialogue_id = d.id)
  AND NOT EXISTS (SELECT 1 FROM dialogue_turns t WHERE t.dialogue_id = d.id AND t.role = 'user' AND t.content <> ''))";

/// Everything needed to create a dialogue row, including the byte-stable system message built once by cb-dialogue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewDialogue {
    /// The dialogue's id (minted by the caller).
    pub id: DialogueId,
    /// Initial mode.
    pub mode: DialogueMode,
    /// Title shown in lists.
    pub title: String,
    /// What the dialogue started from.
    pub seed: Seed,
    /// The seed's text as used in the prompt.
    pub seed_text: String,
    /// The byte-stable system message.
    pub system_prompt: String,
    /// The "Use my book" context block, if any.
    pub context_block: Option<String>,
    /// Challenge level.
    pub challenge: Challenge,
    /// Whether "Use my book" is on.
    pub use_book: bool,
    /// The model the dialogue runs on, if pinned.
    pub model: Option<String>,
    /// The engine's serialized phase state.
    pub state_json: String,
}

/// The full row plus every turn (superseded ones included, with their superseded_by), so the engine can rebuild the
/// exact prompt after a restart.
#[derive(Clone, Debug, PartialEq)]
pub struct DialogueRecord {
    /// The list row.
    pub summary: DialogueSummary,
    /// What the dialogue started from.
    pub seed: Seed,
    /// The seed's text as used in the prompt.
    pub seed_text: String,
    /// The byte-stable system message (rebuilt only by a fold).
    pub system_prompt: String,
    /// The "Use my book" context block, if any.
    pub context_block: Option<String>,
    /// Challenge level.
    pub challenge: Challenge,
    /// Whether "Use my book" is on.
    pub use_book: bool,
    /// Whether the dialogue is archived.
    pub archived: bool,
    /// When it was put in the trash, if it is there.
    pub deleted_at: Option<Timestamp>,
    /// The model the dialogue runs on, if pinned.
    pub model: Option<String>,
    /// Every turn in order, each with the turn that superseded it (if any).
    pub turns: Vec<(Turn, Option<TurnId> /* superseded_by */)>,
    /// The engine's serialized phase state.
    pub state_json: String,
    /// The precomputed (fold-ahead) ledger.
    pub ledger_json: String,
    /// Turns covered by the precomputed ledger.
    pub ledger_through: u32,
    /// Turns folded into the system message's record.
    pub folded_through: u32,
}

/// A partial update of a dialogue's metadata; `None` fields are unchanged.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DialogueMetaPatch {
    /// New title.
    pub title: Option<String>,
    /// Archive or unarchive.
    pub archived: Option<bool>,
    /// New challenge level.
    pub challenge: Option<Challenge>,
    /// Turn "Use my book" on or off (takes effect at the next fold).
    pub use_book: Option<bool>,
    /// New mode.
    pub mode: Option<DialogueMode>,
}

/// Dialogue repository; obtained from [`Store::dialogues`].
#[derive(Clone, Copy, Debug)]
pub struct Dialogues<'a> {
    pub(crate) store: &'a Store,
}

impl Dialogues<'_> {
    /// Creates the dialogue row.
    pub async fn create(&self, d: NewDialogue) -> Result<DialogueId, StoreError> {
        self.store
            .write("dialogues.create", move |tx| {
                let (seed_kind, seed_entry, seed_doc) = match &d.seed {
                    Seed::None => ("none", None, None),
                    Seed::Entry(e) => ("entry", Some(*e), None),
                    Seed::Selection { doc, .. } => ("selection", None, Some(*doc)),
                    Seed::Text(_) => ("text", None, None),
                    Seed::Lesson(_) => ("lesson", None, None),
                };
                // The seed entry column has a foreign key: a seed that no longer exists is kept only in `seed`.
                let seed_entry = match seed_entry {
                    Some(e) if super::shared::entry_seq(tx, e)?.is_some() => Some(e),
                    _ => None,
                };
                let at = ts(now());
                tx.execute(
                    "INSERT INTO dialogues(id, mode, title, seed_kind, seed_entry, seed_doc, seed_text, system_prompt,
                       challenge, use_book, context_block, state, model, seed, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?15)",
                    params![
                        d.id.blob(),
                        enum_str(&d.mode)?,
                        d.title,
                        seed_kind,
                        seed_entry.map(IdBlob::blob),
                        seed_doc.map(IdBlob::blob),
                        d.seed_text,
                        d.system_prompt,
                        enum_str(&d.challenge)?,
                        d.use_book,
                        d.context_block,
                        d.state_json,
                        d.model,
                        to_json(&d.seed)?,
                        at,
                    ],
                )
                .db()?;
                Ok(d.id)
            })
            .await
    }

    /// The full record, or `None` if the dialogue does not exist.
    pub async fn load(&self, d: DialogueId) -> Result<Option<DialogueRecord>, StoreError> {
        self.store.read(move |conn| load_conn(conn, d)).await
    }

    /// Appends a turn (`dialogue_turns` keeps `(dialogue_id, n)` unique).
    pub async fn append_turn(&self, d: DialogueId, t: Turn) -> Result<(), StoreError> {
        self.store
            .write("dialogues.append_turn", move |tx| {
                require_dialogue(tx, d)?;
                insert_turn(tx, d, &t)?;
                touch(tx, d)
            })
            .await
    }

    /// Appends `t` in place of turn `from_n` and everything after it, all or nothing: what it replaces stays in the
    /// database as superseded by it.
    pub async fn replace_from(&self, d: DialogueId, from_n: u32, t: Turn) -> Result<(), StoreError> {
        self.store
            .write("dialogues.replace_from", move |tx| {
                require_dialogue(tx, d)?;
                insert_turn(tx, d, &t)?;
                tx.execute(
                    "UPDATE dialogue_turns SET status = 'superseded', superseded_by = ?3
                     WHERE dialogue_id = ?1 AND n >= ?2 AND id <> ?3 AND status <> 'superseded'",
                    params![d.blob(), from_n, t.id.blob()],
                )
                .db()?;
                touch(tx, d)
            })
            .await
    }

    /// Every 2 s while streaming: writes content/thinking and status 'partial', but only if the row is still
    /// 'streaming' or 'partial' (a checkpoint queued behind finish_turn never overwrites a final status).
    pub async fn checkpoint_turn(
        &self,
        t: TurnId,
        content: String,
        thinking: Option<String>,
    ) -> Result<(), StoreError> {
        self.store
            .write("dialogues.checkpoint_turn", move |tx| {
                require_turn(tx, t)?;
                tx.execute(
                    "UPDATE dialogue_turns SET content = ?2, thinking = ?3, status = 'partial'
                     WHERE id = ?1 AND status IN ('streaming', 'partial')",
                    params![t.blob(), content, thinking],
                )
                .db()?;
                Ok(())
            })
            .await
    }

    /// Writes the final content, thinking, status and metrics of a turn, and why it could not be finished, if so.
    ///
    /// A turn already superseded (Stop + Regenerate, or Regenerate while streaming: `supersede` can land before the
    /// stream's final write) gets its final content and metrics but keeps the status 'superseded'.
    ///
    /// A message that is answered again has two replies until here: a whole new one takes the place of the earlier one,
    /// and any other gives way to it. Returns whether `t` stands.
    pub async fn finish_turn(
        &self,
        t: TurnId,
        content: String,
        thinking: Option<String>,
        status: TurnStatus,
        metrics: Option<GenMetrics>,
        problem: Option<String>,
    ) -> Result<bool, StoreError> {
        let whole = status == TurnStatus::Complete;
        let status = enum_str(&status)?;
        let metrics = metrics.as_ref().map(to_json).transpose()?;
        self.store
            .write("dialogues.finish_turn", move |tx| {
                let d: DialogueId = tx
                    .query_row(
                        "SELECT dialogue_id FROM dialogue_turns WHERE id = ?1",
                        [t.blob()],
                        |r| get_id(r, 0),
                    )
                    .optional()
                    .db()?
                    .ok_or(StoreError::NotFound)?;
                // A turn superseded meanwhile (Regenerate landed before the stream's final write) keeps the final text
                // for its history but stays 'superseded': it is never counted or sent again.
                tx.execute(
                    "UPDATE dialogue_turns SET content = ?2, thinking = ?3, metrics = ?5, problem = ?6,
                       status = CASE WHEN status = 'superseded' THEN status ELSE ?4 END
                     WHERE id = ?1",
                    params![t.blob(), content, thinking, status, metrics, problem],
                )
                .db()?;
                let stands = one_reply(tx, t, whole)?;
                touch(tx, d)?;
                Ok(stands)
            })
            .await
    }

    /// Continuing a reply that was cut off: it is being written again. Its text stays until the longer one is stored.
    pub async fn reopen_turn(&self, t: TurnId) -> Result<(), StoreError> {
        self.store
            .write("dialogues.reopen_turn", move |tx| {
                require_turn(tx, t)?;
                tx.execute(
                    "UPDATE dialogue_turns SET status = 'streaming', problem = NULL
                     WHERE id = ?1 AND status <> 'superseded'",
                    params![t.blob()],
                )
                .db()?;
                Ok(())
            })
            .await
    }

    /// Regenerate: supersede the last assistant turn. Edit-and-resend: supersede turn `from_n` and every later turn.
    /// Sets status 'superseded' and superseded_by = `by` (the replacing turn, once appended). Returns the number of rows.
    ///
    /// Turns already superseded keep the turn that superseded them.
    pub async fn supersede(
        &self,
        d: DialogueId,
        from_n: u32,
        by: Option<TurnId>,
    ) -> Result<u32, StoreError> {
        self.store
            .write("dialogues.supersede", move |tx| {
                require_dialogue(tx, d)?;
                let n = tx
                    .execute(
                        "UPDATE dialogue_turns SET status = 'superseded', superseded_by = ?3
                         WHERE dialogue_id = ?1 AND n >= ?2 AND status <> 'superseded'",
                        params![d.blob(), from_n, by.map(IdBlob::blob)],
                    )
                    .db()?;
                touch(tx, d)?;
                Ok(u32::try_from(n).unwrap_or(u32::MAX))
            })
            .await
    }

    /// Removes a dialogue in which nothing was said (its first message could not be sent). One with a turn is left
    /// alone. Returns whether a row was removed.
    pub async fn remove_if_empty(&self, d: DialogueId) -> Result<bool, StoreError> {
        self.store
            .write("dialogues.remove_if_empty", move |tx| {
                let n = tx
                    .execute(
                        "DELETE FROM dialogues WHERE id = ?1
                           AND NOT EXISTS (SELECT 1 FROM dialogue_turns WHERE dialogue_id = ?1)",
                        params![d.blob()],
                    )
                    .db()?;
                Ok(n > 0)
            })
            .await
    }

    /// Puts a dialogue in the trash: it is left out of every list and of search, and nothing of it is removed. One that
    /// is already there keeps the time it was put there.
    pub async fn trash(&self, d: DialogueId) -> Result<(), StoreError> {
        self.set_deleted("dialogues.trash", d, Some(ts(now()))).await
    }

    /// Takes a dialogue out of the trash, to where it was.
    pub async fn restore(&self, d: DialogueId) -> Result<(), StoreError> {
        self.set_deleted("dialogues.restore", d, None).await
    }

    /// `updated_at` stays, so that a restored dialogue is listed where it was.
    async fn set_deleted(
        &self,
        label: &'static str,
        d: DialogueId,
        at: Option<String>,
    ) -> Result<(), StoreError> {
        self.store
            .write(label, move |tx| {
                require_dialogue(tx, d)?;
                tx.execute(
                    "UPDATE dialogues SET deleted_at = CASE WHEN ?2 IS NULL THEN NULL ELSE ifnull(deleted_at, ?2) END
                     WHERE id = ?1",
                    params![d.blob(), at],
                )
                .db()?;
                Ok(())
            })
            .await
    }

    /// The dialogues in the trash, the last deleted first.
    pub async fn trashed(&self) -> Result<Vec<TrashedDialogue>, StoreError> {
        self.store
            .read(|conn| {
                conn.prepare_cached(&format!(
                    "SELECT {SUMMARY_COLS}, d.deleted_at FROM dialogues d WHERE d.deleted_at IS NOT NULL
                     ORDER BY d.deleted_at DESC, d.seq DESC"
                ))
                .and_then(|mut s| {
                    s.query_map([], |r| {
                        Ok(TrashedDialogue {
                            dialogue: summary_row(r)?,
                            deleted_at: get_ts(r, 5)?,
                        })
                    })?
                    .collect()
                })
                .db()
            })
            .await
    }

    /// Deletes these dialogues and everything said in them for good. One that is not in the trash is left alone. Returns
    /// the ones that are gone.
    pub async fn purge(&self, ids: Vec<DialogueId>) -> Result<Vec<DialogueId>, StoreError> {
        self.store
            .write("dialogues.purge", move |tx| {
                let mut gone = Vec::new();
                for d in &ids {
                    let rows = tx
                        .execute("DELETE FROM dialogues WHERE id = ?1 AND deleted_at IS NOT NULL", [d.blob()])
                        .db()?;
                    if rows > 0 {
                        gone.push(*d);
                    }
                }
                Ok(gone)
            })
            .await
    }

    /// Applies a metadata patch and returns the updated list row. A new name alone does not count as activity: the
    /// dialogue stays where it is in the lists.
    pub async fn update_meta(
        &self,
        d: DialogueId,
        p: DialogueMetaPatch,
    ) -> Result<DialogueSummary, StoreError> {
        let only_name = p.title.is_some()
            && DialogueMetaPatch {
                title: None,
                ..p.clone()
            } == DialogueMetaPatch::default();
        self.store
            .write("dialogues.update_meta", move |tx| {
                require_dialogue(tx, d)?;
                if let Some(t) = &p.title {
                    tx.execute(
                        "UPDATE dialogues SET title = ?2 WHERE id = ?1",
                        params![d.blob(), t],
                    )
                    .db()?;
                }
                if let Some(a) = p.archived {
                    tx.execute(
                        "UPDATE dialogues SET archived = ?2 WHERE id = ?1",
                        params![d.blob(), a],
                    )
                    .db()?;
                }
                if let Some(c) = p.challenge {
                    tx.execute(
                        "UPDATE dialogues SET challenge = ?2 WHERE id = ?1",
                        params![d.blob(), enum_str(&c)?],
                    )
                    .db()?;
                }
                if let Some(u) = p.use_book {
                    tx.execute(
                        "UPDATE dialogues SET use_book = ?2 WHERE id = ?1",
                        params![d.blob(), u],
                    )
                    .db()?;
                }
                if let Some(m) = p.mode {
                    tx.execute(
                        "UPDATE dialogues SET mode = ?2 WHERE id = ?1",
                        params![d.blob(), enum_str(&m)?],
                    )
                    .db()?;
                }
                if !only_name {
                    touch(tx, d)?;
                }
                summary_conn(tx, d)?.ok_or(StoreError::NotFound)
            })
            .await
    }

    /// Stores the engine's phase state (and the mode it belongs to).
    pub async fn save_state(
        &self,
        d: DialogueId,
        mode: DialogueMode,
        state_json: String,
    ) -> Result<(), StoreError> {
        let mode = enum_str(&mode)?;
        self.update(
            "dialogues.save_state",
            d,
            "UPDATE dialogues SET mode = ?2, state = ?3 WHERE id = ?1",
            vec![Value::Text(mode), Value::Text(state_json)],
        )
        .await
    }

    /// Fold-ahead result: stored but not yet applied to the prompt.
    pub async fn save_ledger(
        &self,
        d: DialogueId,
        ledger_json: String,
        ledger_through: u32,
    ) -> Result<(), StoreError> {
        self.update(
            "dialogues.save_ledger",
            d,
            "UPDATE dialogues SET ledger = ?2, ledger_through = ?3 WHERE id = ?1",
            vec![
                Value::Text(ledger_json),
                Value::Integer(i64::from(ledger_through)),
            ],
        )
        .await
    }

    /// Applies a fold in one transaction: the new byte-stable system message (with the `<record>`), the context block
    /// (Use my book changes take effect here), and folded_through.
    pub async fn set_system_prompt(
        &self,
        d: DialogueId,
        system_prompt: String,
        context_block: Option<String>,
        folded_through: u32,
    ) -> Result<(), StoreError> {
        self.update(
            "dialogues.set_system_prompt",
            d,
            "UPDATE dialogues SET system_prompt = ?2, context_block = ?3, folded_through = ?4 WHERE id = ?1",
            vec![
                Value::Text(system_prompt),
                context_block.map_or(Value::Null, Value::Text),
                Value::Integer(i64::from(folded_through)),
            ],
        )
        .await
    }

    /// One page of dialogue list rows.
    ///
    /// Most recently updated first. `text` matches the title or any non-superseded turn; archived dialogues are left
    /// out unless `include_archived`, and those in the trash always. `limit` 0 means 50.
    pub async fn list(&self, q: DialogueQuery) -> Result<Page<DialogueSummary>, StoreError> {
        self.store.read(move |conn| list_conn(conn, &q)).await
    }

    /// Startup: turns left 'streaming' by a crash become 'partial', and one that was to take the place of an earlier
    /// reply gives way to it. Returns the number of rows that were left 'streaming'.
    pub async fn repair_interrupted(&self) -> Result<u32, StoreError> {
        self.store
            .write("dialogues.repair_interrupted", |tx| {
                let n = tx
                    .execute(
                        "UPDATE dialogue_turns SET status = 'partial' WHERE status = 'streaming'",
                        [],
                    )
                    .db()?;
                let cut_off: Vec<TurnId> = tx
                    .prepare("SELECT id FROM dialogue_turns WHERE role = 'assistant' AND status = 'partial'")
                    .and_then(|mut s| s.query_map([], |r| get_id(r, 0))?.collect())
                    .db()?;
                for t in cut_off {
                    one_reply(tx, t, false)?;
                }
                Ok(u32::try_from(n).unwrap_or(u32::MAX))
            })
            .await
    }

    /// Runs one `UPDATE ... WHERE id = ?1` (with `?2..` from `values`) and bumps `updated_at`; `NotFound` if the
    /// dialogue does not exist.
    async fn update(
        &self,
        label: &'static str,
        d: DialogueId,
        sql: &'static str,
        values: Vec<Value>,
    ) -> Result<(), StoreError> {
        self.store
            .write(label, move |tx| {
                let mut all = vec![Value::Blob(d.blob().to_vec())];
                all.extend(values);
                let n = tx.execute(sql, params_from_iter(all.iter())).db()?;
                if n == 0 {
                    return Err(StoreError::NotFound);
                }
                touch(tx, d)
            })
            .await
    }
}

fn require_dialogue(conn: &Connection, d: DialogueId) -> Result<(), StoreError> {
    let ok: bool = conn
        .prepare_cached("SELECT EXISTS(SELECT 1 FROM dialogues WHERE id = ?1)")
        .and_then(|mut s| s.query_row([d.blob()], |r| r.get(0)))
        .db()?;
    if ok {
        Ok(())
    } else {
        Err(StoreError::NotFound)
    }
}

fn insert_turn(conn: &Connection, d: DialogueId, t: &Turn) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO dialogue_turns(id, dialogue_id, n, role, content, thinking, sent_content, mode, move,
           status, model, metrics, created_at, problem)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        params![
            t.id.blob(),
            d.blob(),
            t.n,
            enum_str(&t.role)?,
            t.content,
            t.thinking,
            t.sent_content,
            enum_str(&t.mode)?,
            t.move_id,
            enum_str(&t.status)?,
            t.model,
            t.metrics.as_ref().map(to_json).transpose()?,
            ts(t.created_at),
            t.problem,
        ],
    )
    .db()?;
    Ok(())
}

/// Leaves one reply to the message `t` answers. A `whole` one takes the place of the earlier ones; any other gives way
/// to an earlier one, unless there is nothing in that. Returns whether `t` stands.
fn one_reply(conn: &Connection, t: TurnId, whole: bool) -> Result<bool, StoreError> {
    let earlier: Vec<(TurnId, String)> = conn
        .prepare_cached(
            "SELECT o.id, o.content FROM dialogue_turns t JOIN dialogue_turns o ON o.dialogue_id = t.dialogue_id
             WHERE t.id = ?1 AND t.role = 'assistant' AND t.status <> 'superseded'
               AND o.role = 'assistant' AND o.status <> 'superseded' AND o.n < t.n
               AND NOT EXISTS (SELECT 1 FROM dialogue_turns u WHERE u.dialogue_id = t.dialogue_id
                 AND u.role = 'user' AND u.status <> 'superseded' AND u.n > o.n AND u.n < t.n)
             ORDER BY o.n",
        )
        .and_then(|mut s| s.query_map([t.blob()], |r| Ok((get_id(r, 0)?, r.get(1)?)))?.collect())
        .db()?;
    let supersede = |old: TurnId, by: TurnId| {
        conn.execute(
            "UPDATE dialogue_turns SET status = 'superseded', superseded_by = ?2 WHERE id = ?1",
            params![old.blob(), by.blob()],
        )
        .db()
    };
    match earlier.iter().rfind(|(_, text)| !whole && !text.trim().is_empty()) {
        Some((stays, _)) => {
            supersede(t, *stays)?;
            Ok(false)
        }
        None => {
            for (old, _) in &earlier {
                supersede(*old, t)?;
            }
            Ok(true)
        }
    }
}

fn require_turn(conn: &Connection, t: TurnId) -> Result<(), StoreError> {
    let ok: bool = conn
        .prepare_cached("SELECT EXISTS(SELECT 1 FROM dialogue_turns WHERE id = ?1)")
        .and_then(|mut s| s.query_row([t.blob()], |r| r.get(0)))
        .db()?;
    if ok {
        Ok(())
    } else {
        Err(StoreError::NotFound)
    }
}

fn touch(conn: &Connection, d: DialogueId) -> Result<(), StoreError> {
    conn.prepare_cached("UPDATE dialogues SET updated_at = ?2 WHERE id = ?1")
        .and_then(|mut s| s.execute(params![d.blob(), ts(now())]))
        .db()?;
    Ok(())
}

const SUMMARY_COLS: &str = "d.id, d.mode, d.title,
  (SELECT count(*) FROM dialogue_turns t WHERE t.dialogue_id = d.id AND t.status <> 'superseded'), d.updated_at";

fn summary_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<DialogueSummary> {
    Ok(DialogueSummary {
        id: get_id(r, 0)?,
        mode: get_enum(r, 1)?,
        title: r.get(2)?,
        turns: get_u32(r, 3)?,
        updated_at: get_ts(r, 4)?,
    })
}

fn summary_conn(conn: &Connection, d: DialogueId) -> Result<Option<DialogueSummary>, StoreError> {
    conn.prepare_cached(&format!(
        "SELECT {SUMMARY_COLS} FROM dialogues d WHERE d.id = ?1"
    ))
    .and_then(|mut s| s.query_row([d.blob()], summary_row).optional())
    .db()
}

fn load_conn(conn: &Connection, d: DialogueId) -> Result<Option<DialogueRecord>, StoreError> {
    let Some(summary) = summary_conn(conn, d)? else {
        return Ok(None);
    };
    struct Row {
        seed: Option<String>,
        seed_kind: String,
        seed_entry: Option<cb_types::EntryId>,
        seed_doc: Option<cb_types::DocId>,
        seed_text: Option<String>,
        system_prompt: String,
        context_block: Option<String>,
        challenge: Challenge,
        use_book: bool,
        archived: bool,
        deleted_at: Option<Timestamp>,
        model: Option<String>,
        state: String,
        ledger: String,
        ledger_through: u32,
        folded_through: u32,
    }
    let row = conn
        .prepare_cached(
            "SELECT seed, seed_kind, seed_entry, seed_doc, seed_text, system_prompt, context_block, challenge,
               use_book, archived, model, state, ledger, ledger_through, folded_through, deleted_at
             FROM dialogues WHERE id = ?1",
        )
        .and_then(|mut s| {
            s.query_row([d.blob()], |r| {
                Ok(Row {
                    seed: r.get(0)?,
                    seed_kind: r.get(1)?,
                    seed_entry: get_opt_id(r, 2)?,
                    seed_doc: get_opt_id(r, 3)?,
                    seed_text: r.get(4)?,
                    system_prompt: r.get(5)?,
                    context_block: r.get(6)?,
                    challenge: get_enum(r, 7)?,
                    use_book: r.get(8)?,
                    archived: r.get(9)?,
                    model: r.get(10)?,
                    state: r.get(11)?,
                    ledger: r.get(12)?,
                    ledger_through: get_u32(r, 13)?,
                    folded_through: get_u32(r, 14)?,
                    deleted_at: get_opt_ts(r, 15)?,
                })
            })
        })
        .db()?;
    let seed_text = row.seed_text.clone().unwrap_or_default();
    let seed = match row.seed.as_deref() {
        Some(json) => from_json(json)?,
        // Rows written before the `seed` column: rebuild what the seed_* columns hold.
        None => match (row.seed_kind.as_str(), row.seed_entry, row.seed_doc) {
            ("entry", Some(e), _) => Seed::Entry(e),
            ("selection", _, Some(doc)) => Seed::Selection {
                doc,
                text: seed_text.clone(),
                start: 0,
            },
            ("text", _, _) => Seed::Text(seed_text.clone()),
            _ => Seed::None,
        },
    };
    let mut stmt = conn
        .prepare_cached(
            "SELECT id, n, role, content, sent_content, thinking, mode, move, status, model, metrics, created_at,
               superseded_by, problem
             FROM dialogue_turns WHERE dialogue_id = ?1 ORDER BY n, seq",
        )
        .db()?;
    let turns = stmt
        .query_map([d.blob()], |r| {
            Ok((
                Turn {
                    id: get_id(r, 0)?,
                    n: get_u32(r, 1)?,
                    role: get_enum(r, 2)?,
                    content: r.get(3)?,
                    sent_content: r.get(4)?,
                    thinking: r.get(5)?,
                    mode: get_enum(r, 6)?,
                    move_id: r.get(7)?,
                    status: get_enum(r, 8)?,
                    model: r.get(9)?,
                    metrics: get_opt_json(r, 10)?,
                    problem: r.get(13)?,
                    created_at: get_ts(r, 11)?,
                },
                get_opt_id::<TurnId>(r, 12)?,
            ))
        })
        .db()?
        .collect::<rusqlite::Result<Vec<_>>>()
        .db()?;
    Ok(Some(DialogueRecord {
        summary,
        seed,
        seed_text,
        system_prompt: row.system_prompt,
        context_block: row.context_block,
        challenge: row.challenge,
        use_book: row.use_book,
        archived: row.archived,
        deleted_at: row.deleted_at,
        model: row.model,
        turns,
        state_json: row.state,
        ledger_json: row.ledger,
        ledger_through: row.ledger_through,
        folded_through: row.folded_through,
    }))
}

fn list_conn(conn: &Connection, q: &DialogueQuery) -> Result<Page<DialogueSummary>, StoreError> {
    let mut wheres: Vec<String> = vec![LISTED.into()];
    let mut params: Vec<Value> = Vec::new();
    if !q.include_archived {
        wheres.push("d.archived = 0".into());
    }
    if let Some(text) = q.text.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        // Unicode casefolding on both sides (SQLite's lower() folds ASCII only): "ÉTÉ" finds "Été".
        let mut any = vec!["cb_has_terms(d.title, ?)".to_owned()];
        params.push(Value::Text(text.to_lowercase()));
        if let Some(m) = fts::sanitize(text) {
            any.push(
                "d.id IN (SELECT t.dialogue_id FROM dialogue_turns t WHERE t.status <> 'superseded'
                   AND t.seq IN (SELECT rowid FROM dialogue_fts WHERE dialogue_fts MATCH ?))"
                    .to_owned(),
            );
            params.push(Value::Text(m));
        }
        wheres.push(format!("({})", any.join(" OR ")));
    }
    let where_sql = wheres.join(" AND ");
    let total: i64 = conn
        .prepare_cached(&format!(
            "SELECT count(*) FROM dialogues d WHERE {where_sql}"
        ))
        .and_then(|mut s| s.query_row(params_from_iter(params.iter()), |r| r.get(0)))
        .db()?;
    let limit = if q.limit == 0 { DEFAULT_LIST } else { q.limit };
    let mut all = params;
    all.push(Value::Integer(i64::from(limit)));
    all.push(Value::Integer(i64::from(q.offset)));
    let mut stmt = conn
        .prepare_cached(&format!(
            "SELECT {SUMMARY_COLS} FROM dialogues d WHERE {where_sql} ORDER BY d.updated_at DESC, d.seq DESC
             LIMIT ? OFFSET ?"
        ))
        .db()?;
    let items = stmt
        .query_map(params_from_iter(all.iter()), summary_row)
        .db()?
        .collect::<rusqlite::Result<Vec<_>>>()
        .db()?;
    Ok(Page {
        items,
        total: u64::try_from(total.max(0)).unwrap_or(0),
        offset: q.offset,
    })
}
