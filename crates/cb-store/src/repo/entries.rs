//! `Entries`: entries, their append-only originals, immutable refinements, analyses, tags and tag blocks, quote
//! attributions, links, stable cite keys, the Book query and facets (DESIGN §4.4, §5.1).

use std::collections::{HashMap, HashSet};

use cb_types::{
    Analysis, Capture, CiteTargetView, DeleteMode, EntryDetail, EntryId, EntryKind, EntryOrigin,
    EntryPatch, EntryQuery, EntryStatus, EntrySummary, Facets, HeadlinePref, InsightCapture,
    LinkKind, ModelProvenance, NearDuplicate, OriginalText, Page, Placement, Provenance,
    QuoteAttribution, Refinement, RefinementId, RefinementKind, RelatedEntry, StatedSource, TaskKind,
    TextAuthor, Timestamp,
};
use rusqlite::{Connection, OptionalExtension, params};

use super::shared::{
    self, NewEntry, add_tag, insert_entry, insert_original, mark_reviewed, normalize_tag,
    refresh_sort_keys, require_entry, require_summary, summaries, summary_by_id, tag_key,
    touch_updated, unblock_tag,
};
use super::{entry_query, query_log, resources, stages};
use crate::db::{
    Db, IdBlob, days_before, enum_str, from_json, get_id, get_json, get_opt_json, get_ts, get_u32,
    now, parse_enum, to_json, ts,
};
use crate::{Store, StoreError};

/// Characters of an entry's text shown as a related entry's excerpt.
const EXCERPT_CHARS: usize = 200;
/// Default page size of `tag_vocabulary` when `limit` is 0.
const DEFAULT_VOCABULARY: u32 = 100;

/// Entry repository; obtained from [`Store::entries`].
#[derive(Clone, Copy, Debug)]
pub struct Entries<'a> {
    pub(crate) store: &'a Store,
}

impl Entries<'_> {
    /// Creates an entry with original v1 = `c.text` exactly as captured.
    ///
    /// Every insert path (create, create_from_capture, create_insight) assigns entries.cite_key in the same transaction:
    /// cb_text::cite::base_key(stated author, stated work, stated locator, None, title) plus "-2", "-3", ... until it is
    /// unique across entries.cite_key, resources.cite_key and cite_key_aliases (one writer, so no race). Never changed later.
    pub async fn create(
        &self,
        c: Capture,
        heuristic_kind: EntryKind,
        title: String,
    ) -> Result<EntrySummary, StoreError> {
        self.store
            .write("entries.create", move |tx| {
                create_tx(tx, &c, None, heuristic_kind, &title)
            })
            .await
    }

    /// Appends a new original version (append-only; v1 is never changed) and returns its version number. An edit by
    /// the user is a user action, so it also sets `reviewed_at` (§5.1 Inbox), and the note shows what they wrote from
    /// then on, not a rewording of it; a model-authored version (a transcription, a correction) is not, and leaves the
    /// entry where it was.
    pub async fn add_original(
        &self,
        id: EntryId,
        text: String,
        author: TextAuthor,
    ) -> Result<u32, StoreError> {
        self.store
            .write("entries.add_original", move |tx| {
                require_entry(tx, id)?;
                let at = now();
                let version = next_version(tx, id)?;
                insert_original(tx, id, version, &text, &author, at)?;
                tx.execute(
                    "UPDATE entries SET current_version = ?2,
                       display_refinement = CASE WHEN headline = 'auto' THEN NULL ELSE display_refinement END
                     WHERE id = ?1",
                    params![id.blob(), version],
                )
                .db()?;
                if matches!(author, TextAuthor::User) {
                    tx.execute(
                        "UPDATE entries SET headline = 'original', display_refinement = NULL WHERE id = ?1",
                        [id.blob()],
                    )
                    .db()?;
                    mark_reviewed(tx, id, at)?;
                }
                touch_updated(tx, id, at)?;
                Ok(version)
            })
            .await
    }

    /// What was only read off an earlier text goes along with the new one: a title nobody gave, and the source when
    /// the new text names another. `source` is the one the earlier text names and the new one. What is stored is looked
    /// at here, in the same step: the person may have given another source a moment ago.
    pub async fn follow_text(
        &self,
        id: EntryId,
        title: String,
        source: Option<(StatedSource, StatedSource)>,
    ) -> Result<(), StoreError> {
        self.store
            .write("entries.follow_text", move |tx| {
                require_entry(tx, id)?;
                let title = title.trim();
                if !title.is_empty() {
                    tx.execute(
                        "UPDATE entries SET title = ?2 WHERE id = ?1 AND title_prov = 'heuristic'",
                        params![id.blob(), title],
                    )
                    .db()?;
                }
                if let Some((read_before, now)) = source
                    && stated_source(tx, id)? == read_before.tidy()
                {
                    set_source(tx, id, now)?;
                }
                refresh_sort_keys(tx, id)
            })
            .await
    }

    /// Every original version, oldest first.
    pub async fn originals(&self, id: EntryId) -> Result<Vec<OriginalText>, StoreError> {
        self.store.read(move |conn| originals_conn(conn, id)).await
    }

    /// Inserts an immutable refinement (keyed by its `original_version`).
    pub async fn insert_refinement(&self, r: Refinement) -> Result<(), StoreError> {
        self.store
            .write("entries.insert_refinement", move |tx| {
                require_entry(tx, r.entry)?;
                insert_refinement_conn(tx, &r)
            })
            .await
    }

    /// Chooses the refinement shown as the headline (`None` = show the original).
    ///
    /// A refinement the user pinned (`set_headline(Refinement(..))`) wins: while the headline is pinned this call
    /// changes nothing. `NotFound` when the entry or the refinement (of this entry) does not exist.
    pub async fn set_display_refinement(
        &self,
        id: EntryId,
        r: Option<RefinementId>,
    ) -> Result<(), StoreError> {
        self.store
            .write("entries.set_display_refinement", move |tx| {
                require_entry(tx, id)?;
                if let Some(rid) = r {
                    require_refinement_of(tx, id, rid)?;
                }
                tx.execute(
                    "UPDATE entries SET display_refinement = ?2 WHERE id = ?1 AND headline <> 'refinement'",
                    params![id.blob(), r.map(IdBlob::blob)],
                )
                .db()?;
                Ok(())
            })
            .await
    }

    /// Stores an analysis keyed by (original_version, prompt_version, model).
    pub async fn put_analysis(&self, id: EntryId, a: Analysis) -> Result<(), StoreError> {
        self.store
            .write("entries.put_analysis", move |tx| {
                require_entry(tx, id)?;
                tx.execute(
                    "INSERT INTO analyses(entry_id, original_version, prompt_version, model, data, degraded, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                     ON CONFLICT(entry_id, original_version, prompt_version, model)
                     DO UPDATE SET data = excluded.data, degraded = excluded.degraded, created_at = excluded.created_at",
                    params![
                        id.blob(),
                        a.original_version,
                        a.provenance.prompt_version,
                        a.provenance.model,
                        to_json(&a)?,
                        a.degraded,
                        ts(now()),
                    ],
                )
                .db()?;
                Ok(())
            })
            .await
    }

    /// The newest analysis of the entry's current original version, if any.
    pub async fn latest_analysis(&self, id: EntryId) -> Result<Option<Analysis>, StoreError> {
        self.store
            .read(move |conn| latest_analysis_conn(conn, id))
            .await
    }

    /// Applies model metadata without overriding User/Heuristic-better fields; skips blocked tags.
    ///
    /// Only an analysis of the entry's current original version is applied (a stale one changes nothing). Kind: a
    /// user-set kind and a heuristic verbatim kind (quote, excerpt) are kept, anything else takes the model's kind.
    /// Title: replaced unless the user set it. Tags: the entry's model tags become the analysis tags, minus blocked
    /// tags (user tags are never touched). Not a user action: the entry stays in the Inbox.
    pub async fn apply_model_metadata(
        &self,
        id: EntryId,
        a: &Analysis,
    ) -> Result<EntrySummary, StoreError> {
        let a = a.clone();
        self.store
            .write("entries.apply_model_metadata", move |tx| {
                apply_model_metadata_tx(tx, id, &a)
            })
            .await
    }

    /// Applies a user edit. Removing a model tag adds a block; sets `reviewed_at` (§4.1). Never changes the cite key.
    ///
    /// A blank title is ignored (an entry's title is never emptied by a patch). `reviewed: Some(false)` puts the entry
    /// back in the Inbox even when other fields change.
    pub async fn patch(&self, id: EntryId, p: EntryPatch) -> Result<EntrySummary, StoreError> {
        self.store
            .write("entries.patch", move |tx| patch_tx(tx, id, p))
            .await
    }

    /// Sets the enrichment status shown in the Book.
    pub async fn set_status(&self, id: EntryId, s: EntryStatus) -> Result<(), StoreError> {
        self.store
            .write("entries.set_status", move |tx| {
                let n = tx
                    .execute(
                        "UPDATE entries SET status = ?2 WHERE id = ?1",
                        params![id.blob(), enum_str(&s)?],
                    )
                    .db()?;
                if n == 0 {
                    return Err(StoreError::NotFound);
                }
                Ok(())
            })
            .await
    }

    /// Stores (replaces) the quotation provenance result.
    pub async fn put_attribution(
        &self,
        id: EntryId,
        a: QuoteAttribution,
    ) -> Result<(), StoreError> {
        self.store
            .write("entries.put_attribution", move |tx| {
                require_entry(tx, id)?;
                tx.execute(
                    "INSERT INTO quote_attributions(entry_id, status, author_basis, found_author, wikidata_qid, data, checked_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                     ON CONFLICT(entry_id) DO UPDATE SET status = excluded.status, author_basis = excluded.author_basis,
                       found_author = excluded.found_author, wikidata_qid = excluded.wikidata_qid,
                       data = excluded.data, checked_at = excluded.checked_at",
                    params![
                        id.blob(),
                        enum_str(&a.status)?,
                        a.author_basis.map(|b| enum_str(&b)).transpose()?,
                        a.found_author.as_deref().map(str::trim).filter(|s| !s.is_empty()),
                        a.wikidata_qid,
                        to_json(&a)?,
                        ts(a.checked_at),
                    ],
                )
                .db()?;
                refresh_sort_keys(tx, id)?;
                Ok(())
            })
            .await
    }

    /// Stores links from `id`: (destination, kind, score).
    ///
    /// Upserts each link (a NaN score is stored as 0). Self-links and links to entries that do not exist are skipped.
    ///
    /// Computed kinds (semantic, lexical) are replaced as a set:
    /// - an input made only of computed links, the empty input included, is the linker's complete result: every
    ///   outgoing semantic and lexical link not in it is removed (re-linking that finds no neighbours clears them);
    /// - an input that also holds other kinds (a manual link, a dialogue link, ...) replaces only the computed kinds
    ///   that appear in it.
    ///
    /// Links of the other kinds are never removed here.
    pub async fn put_links(
        &self,
        id: EntryId,
        links: Vec<(EntryId, LinkKind, f32)>,
    ) -> Result<(), StoreError> {
        self.store
            .write("entries.put_links", move |tx| put_links_tx(tx, id, &links))
            .await
    }

    /// Outgoing links and backlinks (served by the `entry_links_dst` index).
    ///
    /// Links to trashed entries are left out; a pair linked both ways (or twice) appears once per kind with the
    /// higher score. Sorted by score, highest first.
    pub async fn links(&self, id: EntryId) -> Result<Vec<RelatedEntry>, StoreError> {
        self.store.read(move |conn| links_conn(conn, id)).await
    }

    /// One entry's Book row, or `None` if it does not exist.
    pub async fn summary(&self, id: EntryId) -> Result<Option<EntrySummary>, StoreError> {
        self.store.read(move |conn| summary_by_id(conn, id)).await
    }

    /// Everything the entry page shows, or `None` if the entry does not exist.
    pub async fn detail(&self, id: EntryId) -> Result<Option<EntryDetail>, StoreError> {
        self.store.read(move |conn| detail_conn(conn, id)).await
    }

    /// Implements every EntrySort in both SortDir directions with the tie and empty-last rules of §4.1.
    pub async fn query(&self, q: EntryQuery) -> Result<Page<EntrySummary>, StoreError> {
        self.store
            .read(move |conn| {
                let (seqs, total) = entry_query::page(conn, &q, now())?;
                Ok(Page {
                    items: summaries(conn, &seqs)?,
                    total,
                    offset: q.offset,
                })
            })
            .await
    }

    /// Facet counts over the entries matching `q`.
    pub async fn facets(&self, q: EntryQuery) -> Result<Facets, StoreError> {
        self.store
            .read(move |conn| entry_query::facets(conn, &q, now()))
            .await
    }

    /// entries.cite_key, then cite_key_aliases (merged entries), then resources.cite_key; case-insensitive.
    ///
    /// A leading `@` and surrounding whitespace are ignored. The key of an entry absorbed by a merge resolves to the
    /// keeper. A resource resolves with the entry it was saved for (else the latest entry it was suggested for).
    pub async fn resolve_cite_key(
        &self,
        key: String,
    ) -> Result<Option<CiteTargetView>, StoreError> {
        self.store
            .read(move |conn| resolve_cite_key_conn(conn, &key))
            .await
    }

    /// The most-used tag names, for prompts.
    pub async fn tag_vocabulary(&self, limit: u32) -> Result<Vec<String>, StoreError> {
        let limit = if limit == 0 {
            DEFAULT_VOCABULARY
        } else {
            limit
        };
        self.store
            .read(move |conn| {
                let mut stmt = conn
                    .prepare_cached(
                        "SELECT t.name FROM tags t JOIN entry_tags et ON et.tag_id = t.id
                         JOIN entries e ON e.id = et.entry_id WHERE e.deleted_at IS NULL
                         GROUP BY t.id ORDER BY count(*) DESC, t.name LIMIT ?1",
                    )
                    .db()?;
                let rows = stmt.query_map([limit], |r| r.get::<_, String>(0)).db()?;
                rows.collect::<rusqlite::Result<_>>().db()
            })
            .await
    }

    /// Tags the user removed from this entry; model metadata never re-adds them.
    pub async fn blocked_tags(&self, id: EntryId) -> Result<Vec<String>, StoreError> {
        self.store
            .read(move |conn| blocked_tags_conn(conn, id))
            .await
    }

    /// Soft-deletes (trash) or purges the entry, per `mode`.
    ///
    /// Archive sets `archived` (a user action: the entry leaves the Inbox); SoftDelete moves it to the Trash;
    /// Restore clears both. Purging is [`Entries::purge_deleted_older_than`].
    pub async fn delete(&self, id: EntryId, mode: DeleteMode) -> Result<(), StoreError> {
        self.store
            .write("entries.delete", move |tx| {
                require_entry(tx, id)?;
                let at = now();
                match mode {
                    DeleteMode::Archive => {
                        tx.execute("UPDATE entries SET archived = 1 WHERE id = ?1", [id.blob()])
                            .db()?;
                        mark_reviewed(tx, id, at)?;
                    }
                    DeleteMode::SoftDelete => {
                        tx.execute(
                            "UPDATE entries SET deleted_at = ?2 WHERE id = ?1 AND deleted_at IS NULL",
                            params![id.blob(), ts(at)],
                        )
                        .db()?;
                    }
                    DeleteMode::Restore => {
                        tx.execute(
                            "UPDATE entries SET deleted_at = NULL, archived = 0 WHERE id = ?1",
                            [id.blob()],
                        )
                        .db()?;
                    }
                }
                touch_updated(tx, id, at)
            })
            .await
    }

    /// Purges entries soft-deleted more than `days` days ago; returns how many were purged.
    ///
    /// The cite keys of purged entries (and of entries merged into them) stay reserved, so an essay's `[@key]` never
    /// starts pointing at a different note. Their embeddings are deleted too.
    pub async fn purge_deleted_older_than(&self, days: u32) -> Result<u32, StoreError> {
        self.store
            .write("entries.purge", move |tx| {
                let at = now();
                let cutoff = ts(days_before(at, days));
                let ids: Vec<EntryId> = {
                    let mut stmt = tx
                        .prepare("SELECT id FROM entries WHERE deleted_at IS NOT NULL AND deleted_at < ?1")
                        .db()?;
                    let rows = stmt.query_map([&cutoff], |r| get_id(r, 0)).db()?;
                    rows.collect::<rusqlite::Result<_>>().db()?
                };
                for id in &ids {
                    purge_one(tx, *id, at)?;
                }
                Ok(u32::try_from(ids.len()).unwrap_or(u32::MAX))
            })
            .await
    }

    /// The notes in the trash with the time they were put there, the last one first. A note that was merged into another
    /// is not listed: nobody deleted it, and what it said is in the other one.
    pub async fn trashed(&self) -> Result<Vec<(EntryId, String, Timestamp)>, StoreError> {
        self.store
            .read(|conn| {
                conn.prepare_cached(&format!(
                    "SELECT e.id, ifnull(nullif(trim(e.title), ''), (SELECT o.text FROM entry_originals o
                         WHERE o.entry_id = e.id ORDER BY o.version DESC LIMIT 1)), e.deleted_at
                     FROM entries e WHERE {THROWN_AWAY} ORDER BY e.deleted_at DESC, e.seq DESC"
                ))
                .and_then(|mut s| {
                    s.query_map([], |r| {
                        let title: Option<String> = r.get(1)?;
                        Ok((get_id(r, 0)?, title.unwrap_or_default(), get_ts(r, 2)?))
                    })?
                    .collect()
                })
                .db()
            })
            .await
    }

    /// Deletes these notes for good. One that is not in the trash is left alone. Returns the ones that are gone. Their
    /// cite keys stay reserved, as with [`Entries::purge_deleted_older_than`].
    pub async fn purge(&self, ids: Vec<EntryId>) -> Result<Vec<EntryId>, StoreError> {
        self.store
            .write("entries.purge_some", move |tx| {
                let at = now();
                let mut gone = Vec::new();
                for id in &ids {
                    let there: bool = tx
                        .prepare_cached(&format!(
                            "SELECT EXISTS(SELECT 1 FROM entries e WHERE e.id = ?1 AND {THROWN_AWAY})"
                        ))
                        .and_then(|mut s| s.query_row([id.blob()], |r| r.get(0)))
                        .db()?;
                    if there {
                        purge_one(tx, *id, at)?;
                        gone.push(*id);
                    }
                }
                Ok(gone)
            })
            .await
    }

    /// Called on the writer thread right after CaptureJournal::append; idempotent by Capture::id and by journal_seq
    /// (a retry or a replay of the same capture returns the existing entry).
    ///
    /// The same capture is recognized by its id. A *different* capture whose `journal_seq` is already used by
    /// another entry is stored as a new entry (without the repeated sequence number, logged as a warning), so an Ok
    /// result always means "this capture is in the database".
    pub async fn create_from_capture(
        &self,
        c: Capture,
        journal_seq: u64,
        heuristic_kind: EntryKind,
        title: String,
    ) -> Result<EntrySummary, StoreError> {
        let seq = i64::try_from(journal_seq).map_err(|_| {
            StoreError::Internal(format!("journal sequence {journal_seq} is out of range"))
        })?;
        self.store
            .write("entries.create_from_capture", move |tx| {
                create_tx(tx, &c, Some(seq), heuristic_kind, &title)
            })
            .await
    }

    /// Sets the sticky headline choice (and `reviewed_at`).
    pub async fn set_headline(&self, id: EntryId, pref: HeadlinePref) -> Result<(), StoreError> {
        self.store
            .write("entries.set_headline", move |tx| {
                require_entry(tx, id)?;
                match pref {
                    HeadlinePref::Auto => {
                        tx.execute("UPDATE entries SET headline = 'auto' WHERE id = ?1", [id.blob()])
                            .db()?;
                    }
                    HeadlinePref::Original => {
                        tx.execute("UPDATE entries SET headline = 'original' WHERE id = ?1", [id.blob()])
                            .db()?;
                    }
                    HeadlinePref::Refinement(rid) => {
                        require_refinement_of(tx, id, rid)?;
                        tx.execute(
                            "UPDATE entries SET headline = 'refinement', display_refinement = ?2 WHERE id = ?1",
                            params![id.blob(), rid.blob()],
                        )
                        .db()?;
                    }
                }
                let at = now();
                mark_reviewed(tx, id, at)?;
                touch_updated(tx, id, at)
            })
            .await
    }

    /// Near-duplicate by text: a live entry whose `norm_hash` matches `normalized`
    /// (`cb_text::capture::normalize_for_dupe` output).
    pub async fn same_normalized_text(
        &self,
        normalized: String,
    ) -> Result<Option<EntryId>, StoreError> {
        self.store
            .read(move |conn| same_normalized_conn(conn, &normalized, None))
            .await
    }

    /// Moves `absorb`'s originals into `keep` as new versions, plus its links and tags; soft-deletes `absorb`; absorb's
    /// cite_key -> cite_key_aliases(keep).
    ///
    /// Also carried over: collection memberships, suggested and saved sources, and uses in documents. `keep`'s current
    /// version (its headline) is unchanged. Merging an entry into itself does nothing.
    pub async fn merge(&self, keep: EntryId, absorb: EntryId) -> Result<(), StoreError> {
        self.store
            .write("entries.merge", move |tx| merge_tx(tx, keep, absorb))
            .await
    }

    /// Records that the entry was seen (`last_seen_at`), for sort:stale and resurfacing.
    pub async fn touch_seen(&self, id: EntryId) -> Result<(), StoreError> {
        self.store
            .write("entries.touch_seen", move |tx| {
                let n = tx
                    .execute(
                        "UPDATE entries SET last_seen_at = ?2 WHERE id = ?1",
                        params![id.blob(), ts(now())],
                    )
                    .db()?;
                if n == 0 {
                    return Err(StoreError::NotFound);
                }
                Ok(())
            })
            .await
    }

    /// LLM calls already spent on this original version of the entry, for the per-entry call cap (§4.13).
    ///
    /// Counted by [`crate::Audit::record`]: every audited generative call (not embedding, prewarm or calibration)
    /// whose owner is the entry.
    pub async fn count_llm_calls(
        &self,
        id: EntryId,
        original_version: u32,
    ) -> Result<u32, StoreError> {
        self.store
            .read(move |conn| {
                let n: Option<i64> = conn
                    .prepare_cached(
                        "SELECT calls FROM entry_llm_calls WHERE entry_id = ?1 AND original_version = ?2",
                    )
                    .and_then(|mut s| {
                        s.query_row(params![id.blob(), original_version], |r| r.get(0))
                            .optional()
                    })
                    .db()?;
                Ok(crate::db::count_u32(n.unwrap_or(0)))
            })
            .await
    }

    /// Harvest / Keep this: one transaction creates the entry (kind = InsightKind::entry_kind(), insight_kind set),
    /// original v1 with author 'user' or 'model' (+ author_model), the optional Distilled refinement (status ok), tags
    /// (prov 'user'), origin Dialogue{..}, and the derived_from link to the seed. Never enriched with a rephrase.
    /// Created reviewed (not in the Inbox).
    pub async fn create_insight(&self, c: InsightCapture) -> Result<EntrySummary, StoreError> {
        self.store
            .write("entries.create_insight", move |tx| {
                create_insight_tx(tx, &c)
            })
            .await
    }

    /// The same for several, all or nothing.
    pub async fn create_insights(&self, all: Vec<InsightCapture>) -> Result<Vec<EntrySummary>, StoreError> {
        self.store
            .write("entries.create_insights", move |tx| {
                all.iter().map(|c| create_insight_tx(tx, c)).collect()
            })
            .await
    }
}

/// Task kinds that are not generative calls on an entry (they never count against the per-entry cap).
pub(crate) fn counts_against_entry(task: TaskKind) -> bool {
    !matches!(
        task,
        TaskKind::Embed | TaskKind::Prewarm | TaskKind::Calibrate
    )
}

fn create_tx(
    conn: &Connection,
    c: &Capture,
    journal_seq: Option<i64>,
    heuristic_kind: EntryKind,
    title: &str,
) -> Result<EntrySummary, StoreError> {
    if let Some(existing) = summary_by_id(conn, c.id)? {
        return Ok(existing);
    }
    // The capture is new (its id is unknown). A journal record always carries the same capture id, so an entry that
    // already holds this sequence number is a *different* capture: a repeated sequence (a journal lost while the clock
    // was behind, a data folder copied between machines). The new capture is stored anyway, without a sequence
    // number; answering with the other entry would let the caller mark the record committed and lose the capture.
    let mut journal_seq = journal_seq;
    if let Some(js) = journal_seq {
        let by_seq: Option<EntryId> = conn
            .prepare_cached("SELECT id FROM entries WHERE journal_seq = ?1")
            .and_then(|mut s| s.query_row([js], |r| get_id(r, 0)).optional())
            .db()?;
        if let Some(other) = by_seq {
            tracing::warn!(
                entry = %c.id,
                %other,
                journal_seq = js,
                "a capture journal sequence number repeats; storing the new capture without it"
            );
            journal_seq = None;
        }
    }
    let (kind, kind_prov) = c
        .kind_hint
        .unwrap_or((heuristic_kind, Provenance::Heuristic));
    let at = now();
    insert_entry(
        conn,
        &NewEntry {
            id: c.id,
            kind,
            kind_prov,
            insight_kind: None,
            title: title.trim(),
            title_prov: Provenance::Heuristic,
            origin: &c.origin,
            user_source: c.user_source.as_deref(),
            stated_author: c.author.as_deref(),
            stated_work: c.work.as_deref(),
            stated_locator: c.locator.as_deref(),
            journal_seq,
            text: &c.text,
            author: &TextAuthor::User,
            private: c.private,
            reviewed: false,
            now: at,
        },
    )?;
    for t in &c.tags {
        add_tag(conn, c.id, t, Provenance::User, at)?;
    }
    refresh_sort_keys(conn, c.id)?;
    require_summary(conn, c.id)
}

fn create_insight_tx(conn: &Connection, c: &InsightCapture) -> Result<EntrySummary, StoreError> {
    let id = EntryId::new();
    let at = now();
    let origin = EntryOrigin::Dialogue {
        dialogue: c.dialogue,
        turns: c.turns.clone(),
    };
    let title_source = c
        .distilled
        .as_ref()
        .map(|(s, _)| s.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&c.original);
    let title = insight_title(title_source);
    insert_entry(
        conn,
        &NewEntry {
            id,
            kind: c.kind.entry_kind(),
            kind_prov: Provenance::User,
            insight_kind: Some(c.kind),
            title: &title,
            title_prov: Provenance::Heuristic,
            origin: &origin,
            user_source: None,
            stated_author: None,
            stated_work: None,
            stated_locator: None,
            journal_seq: None,
            text: &c.original,
            author: &c.author,
            private: c.private,
            reviewed: true,
            now: at,
        },
    )?;
    if let Some((statement, prov)) = &c.distilled {
        insert_refinement_conn(
            conn,
            &Refinement {
                id: RefinementId::new(),
                entry: id,
                original_version: 1,
                kind: RefinementKind::Distilled,
                text: statement.clone(),
                provenance: Some(prov.clone()),
                faith: None,
                status: cb_types::RefinementStatus::Ok,
                created_at: at,
            },
        )?;
    }
    for t in &c.tags {
        add_tag(conn, id, t, Provenance::User, at)?;
    }
    if let Some(seed) = c.seed.filter(|s| *s != id)
        && shared::entry_seq(conn, seed)?.is_some()
    {
        conn.execute(
            "INSERT INTO entry_links(src, dst, kind, score, created_at) VALUES (?1, ?2, 'derived_from', 1.0, ?3)
             ON CONFLICT(src, dst, kind) DO NOTHING",
            params![id.blob(), seed.blob(), ts(at)],
        )
        .db()?;
    }
    refresh_sort_keys(conn, id)?;
    require_summary(conn, id)
}

/// A short title for a harvested insight: its first line, cut at a word boundary near 80 characters.
fn insight_title(text: &str) -> String {
    const MAX: usize = 80;
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or_default();
    if line.chars().count() <= MAX {
        return line.to_owned();
    }
    let mut out = String::new();
    for word in line.split_whitespace() {
        if out.chars().count() + word.chars().count() + 1 > MAX {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    if out.is_empty() {
        out = line.chars().take(MAX).collect();
    }
    out.push('…');
    out
}

fn next_version(conn: &Connection, id: EntryId) -> Result<u32, StoreError> {
    let v: i64 = conn
        .prepare_cached(
            "SELECT COALESCE(MAX(version), 0) + 1 FROM entry_originals WHERE entry_id = ?1",
        )
        .and_then(|mut s| s.query_row([id.blob()], |r| r.get(0)))
        .db()?;
    u32::try_from(v).map_err(|_| StoreError::Internal("too many original versions".into()))
}

fn require_refinement_of(
    conn: &Connection,
    id: EntryId,
    rid: RefinementId,
) -> Result<(), StoreError> {
    let ok: bool = conn
        .prepare_cached("SELECT EXISTS(SELECT 1 FROM refinements WHERE id = ?1 AND entry_id = ?2)")
        .and_then(|mut s| s.query_row(params![rid.blob(), id.blob()], |r| r.get(0)))
        .db()?;
    if ok {
        Ok(())
    } else {
        Err(StoreError::NotFound)
    }
}

pub(crate) fn originals_conn(
    conn: &Connection,
    id: EntryId,
) -> Result<Vec<OriginalText>, StoreError> {
    let mut stmt = conn
        .prepare_cached(
            "SELECT version, text, author, author_model, created_at FROM entry_originals
             WHERE entry_id = ?1 ORDER BY version",
        )
        .db()?;
    let rows = stmt
        .query_map([id.blob()], |r| {
            let who: String = r.get(2)?;
            let model: Option<String> = r.get(3)?;
            Ok(OriginalText {
                version: get_u32(r, 0)?,
                text: r.get(1)?,
                author: if who == "model" {
                    TextAuthor::Model {
                        model: model.unwrap_or_default(),
                    }
                } else {
                    TextAuthor::User
                },
                created_at: get_ts(r, 4)?,
            })
        })
        .db()?;
    rows.collect::<rusqlite::Result<_>>().db()
}

fn insert_refinement_conn(conn: &Connection, r: &Refinement) -> Result<(), StoreError> {
    let prov: Option<&ModelProvenance> = r.provenance.as_ref();
    conn.prepare_cached(
        "INSERT INTO refinements(id, entry_id, original_version, kind, style, text, model, model_digest, prompt_id,
           prompt_version, faith, status, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
         ON CONFLICT(id) DO NOTHING",
    )
    .and_then(|mut s| {
        s.execute(params![
            r.id.blob(),
            r.entry.blob(),
            r.original_version,
            r.kind.tag(),
            r.kind.style().map(|st| enum_str(&st)).transpose().map_err(boxed)?,
            r.text,
            prov.map(|p| p.model.as_str()),
            prov.and_then(|p| p.digest.as_deref()),
            prov.map(|p| p.prompt_id.as_str()),
            prov.map(|p| p.prompt_version),
            r.faith.as_ref().map(to_json).transpose().map_err(boxed)?,
            enum_str(&r.status).map_err(boxed)?,
            ts(r.created_at),
        ])
    })
    .db()?;
    Ok(())
}

fn boxed(e: StoreError) -> rusqlite::Error {
    rusqlite::Error::ToSqlConversionFailure(Box::new(e))
}

fn refinements_conn(conn: &Connection, id: EntryId) -> Result<Vec<Refinement>, StoreError> {
    let mut stmt = conn
        .prepare_cached(
            "SELECT id, original_version, kind, style, text, model, model_digest, prompt_id, prompt_version, faith,
               status, created_at
             FROM refinements WHERE entry_id = ?1 ORDER BY created_at, id",
        )
        .db()?;
    let rows = stmt
        .query_map([id.blob()], |r| {
            let kind: String = r.get(2)?;
            let style: Option<String> = r.get(3)?;
            let model: Option<String> = r.get(5)?;
            Ok((
                get_id::<RefinementId>(r, 0)?,
                get_u32(r, 1)?,
                kind,
                style,
                r.get::<_, String>(4)?,
                model,
                r.get::<_, Option<String>>(6)?,
                r.get::<_, Option<String>>(7)?,
                crate::db::get_opt_u32(r, 8)?,
                get_opt_json::<cb_types::FaithReport>(r, 9)?,
                crate::db::get_enum::<cb_types::RefinementStatus>(r, 10)?,
                get_ts(r, 11)?,
            ))
        })
        .db()?;
    let mut out = Vec::new();
    for row in rows {
        let (
            rid,
            version,
            kind,
            style,
            text,
            model,
            digest,
            prompt_id,
            prompt_version,
            faith,
            status,
            created_at,
        ) = row.db()?;
        let kind = match kind.as_str() {
            "rephrase" => {
                RefinementKind::Rephrase(parse_enum(style.as_deref().unwrap_or("clarify"))?)
            }
            "gloss" => RefinementKind::Gloss,
            "user_edit" => RefinementKind::UserEdit,
            "distilled" => RefinementKind::Distilled,
            other => {
                return Err(StoreError::Internal(format!(
                    "unexpected refinement kind {other:?}"
                )));
            }
        };
        let provenance = model.map(|model| ModelProvenance {
            model,
            digest,
            prompt_id: prompt_id.unwrap_or_default(),
            prompt_version: prompt_version.unwrap_or(0),
        });
        out.push(Refinement {
            id: rid,
            entry: id,
            original_version: version,
            kind,
            text,
            provenance,
            faith,
            status,
            created_at,
        });
    }
    Ok(out)
}

fn latest_analysis_conn(conn: &Connection, id: EntryId) -> Result<Option<Analysis>, StoreError> {
    conn.prepare_cached(
        "SELECT a.data FROM analyses a JOIN entries e ON e.id = a.entry_id
         WHERE a.entry_id = ?1 AND a.original_version = e.current_version
         ORDER BY a.created_at DESC, a.prompt_version DESC LIMIT 1",
    )
    .and_then(|mut s| s.query_row([id.blob()], |r| get_json(r, 0)).optional())
    .db()
}

fn blocked_tags_conn(conn: &Connection, id: EntryId) -> Result<Vec<String>, StoreError> {
    let mut stmt = conn
        .prepare_cached(
            "SELECT tag_name FROM entry_tag_blocks WHERE entry_id = ?1 ORDER BY tag_name",
        )
        .db()?;
    let rows = stmt
        .query_map([id.blob()], |r| r.get::<_, String>(0))
        .db()?;
    rows.collect::<rusqlite::Result<_>>().db()
}

fn apply_model_metadata_tx(
    conn: &Connection,
    id: EntryId,
    a: &Analysis,
) -> Result<EntrySummary, StoreError> {
    let row: Option<(String, String, String, i64)> = conn
        .prepare_cached(
            "SELECT kind, kind_prov, title_prov, current_version FROM entries WHERE id = ?1",
        )
        .and_then(|mut s| {
            s.query_row([id.blob()], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .optional()
        })
        .db()?;
    let Some((kind, kind_prov, title_prov, current)) = row else {
        return Err(StoreError::NotFound);
    };
    if i64::from(a.original_version) != current {
        tracing::debug!(entry = %id, "ignoring metadata of a superseded original version");
        return require_summary(conn, id);
    }
    let kind: EntryKind = parse_enum(&kind)?;
    let kind_prov: Provenance = parse_enum(&kind_prov)?;
    let keep_kind =
        kind_prov == Provenance::User || (kind_prov == Provenance::Heuristic && kind.is_verbatim());
    if !keep_kind && a.kind != EntryKind::Insight {
        conn.execute(
            "UPDATE entries SET kind = ?2, kind_prov = 'model' WHERE id = ?1",
            params![id.blob(), enum_str(&a.kind)?],
        )
        .db()?;
    }
    let title = a.title.trim();
    if title_prov != "user" && !title.is_empty() {
        conn.execute(
            "UPDATE entries SET title = ?2, title_prov = 'model' WHERE id = ?1",
            params![id.blob(), title],
        )
        .db()?;
    }
    if !a.language.trim().is_empty() {
        conn.execute(
            "UPDATE entries SET language = ?2 WHERE id = ?1",
            params![id.blob(), a.language.trim()],
        )
        .db()?;
    }
    let blocked: HashSet<String> = blocked_tags_conn(conn, id)?
        .into_iter()
        .map(|t| crate::db::fold(&t))
        .collect();
    conn.execute(
        "DELETE FROM entry_tags WHERE entry_id = ?1 AND prov = 'model'",
        [id.blob()],
    )
    .db()?;
    let at = now();
    for t in &a.tags {
        // Model tags are lowercased (§8.4), so "Ethics" and "ethics" from two analyses are one tag.
        if let Some(name) = normalize_tag(t).map(|n| n.to_lowercase())
            && !blocked.contains(&crate::db::fold(&name))
        {
            add_tag(conn, id, &name, Provenance::Model, at)?;
        }
    }
    refresh_sort_keys(conn, id)?;
    require_summary(conn, id)
}

/// The source in its parts, as it is stored.
fn stated_source(conn: &Connection, id: EntryId) -> Result<StatedSource, StoreError> {
    conn.prepare_cached("SELECT stated_author, stated_work, stated_locator FROM entries WHERE id = ?1")
        .and_then(|mut s| {
            s.query_row([id.blob()], |r| {
                Ok(StatedSource { author: r.get(0)?, work: r.get(1)?, place: r.get(2)? })
            })
        })
        .db()
}

/// Writes the source in its parts and in words. What was found out about the old one goes: it would be shown in the
/// place of the new one.
fn set_source(conn: &Connection, id: EntryId, source: StatedSource) -> Result<(), StoreError> {
    let source = source.tidy();
    let before: Option<String> = conn
        .prepare_cached("SELECT user_source FROM entries WHERE id = ?1")
        .and_then(|mut s| s.query_row([id.blob()], |r| r.get(0)))
        .db()?;
    let words = cb_text::quotation::source_in_words(&source, &stated_source(conn, id)?, before.as_deref());
    conn.execute("DELETE FROM quote_attributions WHERE entry_id = ?1", [id.blob()])
        .db()?;
    conn.execute(
        "UPDATE entries SET stated_author = ?2, stated_work = ?3, stated_locator = ?4, user_source = ?5 WHERE id = ?1",
        params![id.blob(), source.author, source.work, source.place, words],
    )
    .db()?;
    Ok(())
}

fn patch_tx(conn: &Connection, id: EntryId, p: EntryPatch) -> Result<EntrySummary, StoreError> {
    let row: Option<(String, i64)> = conn
        .prepare_cached("SELECT kind, seq FROM entries WHERE id = ?1")
        .and_then(|mut s| {
            s.query_row([id.blob()], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()
        })
        .db()?;
    if row.is_none() {
        return Err(StoreError::NotFound);
    }
    let at = now();
    let title = p.title.as_deref().map(str::trim).filter(|t| !t.is_empty());
    let acted = title.is_some()
        || p.kind.is_some()
        || !p.tags_add.is_empty()
        || !p.tags_remove.is_empty()
        || p.user_source.is_some()
        || p.source.is_some()
        || p.pinned.is_some()
        || p.archived.is_some()
        || p.private.is_some()
        || p.starred.is_some();
    if let Some(t) = title {
        conn.execute(
            "UPDATE entries SET title = ?2, title_prov = 'user' WHERE id = ?1",
            params![id.blob(), t],
        )
        .db()?;
    }
    if let Some(k) = p.kind {
        conn.execute(
            "UPDATE entries SET kind = ?2, kind_prov = 'user',
               insight_kind = CASE WHEN ?2 IN ('insight', 'question') THEN insight_kind ELSE NULL END
             WHERE id = ?1",
            params![id.blob(), enum_str(&k)?],
        )
        .db()?;
    }
    for raw in &p.tags_remove {
        let Some(name) = normalize_tag(raw) else {
            continue;
        };
        let key = tag_key(&name);
        let tagged: Option<String> = conn
            .prepare_cached(
                "SELECT t.name FROM entry_tags et JOIN tags t ON t.id = et.tag_id
                 WHERE et.entry_id = ?1 AND t.name_key = ?2",
            )
            .and_then(|mut s| s.query_row(params![id.blob(), key], |r| r.get(0)).optional())
            .db()?;
        if let Some(stored) = &tagged {
            // The model must not bring it back, whoever it was from. Blocked under the tag's stored spelling.
            conn.execute(
                "INSERT INTO entry_tag_blocks(entry_id, tag_name) VALUES (?1, ?2) ON CONFLICT DO NOTHING",
                params![id.blob(), stored],
            )
            .db()?;
        }
        conn.execute(
            "DELETE FROM entry_tags WHERE entry_id = ?1 AND tag_id IN (SELECT id FROM tags WHERE name_key = ?2)",
            params![id.blob(), key],
        )
        .db()?;
    }
    for raw in &p.tags_add {
        let Some(name) = normalize_tag(raw) else {
            continue;
        };
        unblock_tag(conn, id, &name)?;
        add_tag(conn, id, &name, Provenance::User, at)?;
    }
    if let Some(src) = &p.user_source {
        let src = src.as_deref().map(str::trim).filter(|s| !s.is_empty());
        // Its parts would speak of the old one.
        conn.execute(
            "UPDATE entries SET user_source = ?2, stated_work = NULL, stated_locator = NULL WHERE id = ?1",
            params![id.blob(), src],
        )
        .db()?;
    }
    if let Some(source) = p.source {
        set_source(conn, id, source)?;
    }
    for (col, v) in [
        ("pinned", p.pinned),
        ("archived", p.archived),
        ("private", p.private),
        ("starred", p.starred),
    ] {
        if let Some(v) = v {
            conn.execute(
                &format!("UPDATE entries SET {col} = ?2 WHERE id = ?1"),
                params![id.blob(), v],
            )
            .db()?;
        }
    }
    match p.reviewed {
        Some(false) => {
            conn.execute(
                "UPDATE entries SET reviewed_at = NULL WHERE id = ?1",
                [id.blob()],
            )
            .db()?;
        }
        Some(true) => mark_reviewed(conn, id, at)?,
        None if acted => mark_reviewed(conn, id, at)?,
        None => {}
    }
    if acted || p.reviewed.is_some() {
        touch_updated(conn, id, at)?;
    }
    refresh_sort_keys(conn, id)?;
    require_summary(conn, id)
}

fn put_links_tx(
    conn: &Connection,
    id: EntryId,
    links: &[(EntryId, LinkKind, f32)],
) -> Result<(), StoreError> {
    require_entry(conn, id)?;
    let at = ts(now());
    const COMPUTED: [LinkKind; 2] = [LinkKind::Semantic, LinkKind::Lexical];
    let computed_only = links.iter().all(|(_, k, _)| COMPUTED.contains(k));
    for computed in COMPUTED {
        if !computed_only && !links.iter().any(|(_, k, _)| *k == computed) {
            continue;
        }
        let wanted: HashSet<EntryId> = links
            .iter()
            .filter(|(_, k, _)| *k == computed)
            .map(|(d, _, _)| *d)
            .collect();
        let kind = enum_str(&computed)?;
        let existing: Vec<EntryId> = {
            let mut stmt = conn
                .prepare_cached("SELECT dst FROM entry_links WHERE src = ?1 AND kind = ?2")
                .db()?;
            let rows = stmt
                .query_map(params![id.blob(), kind], |r| get_id(r, 0))
                .db()?;
            rows.collect::<rusqlite::Result<_>>().db()?
        };
        for dst in existing.into_iter().filter(|d| !wanted.contains(d)) {
            conn.execute(
                "DELETE FROM entry_links WHERE src = ?1 AND dst = ?2 AND kind = ?3",
                params![id.blob(), dst.blob(), kind],
            )
            .db()?;
        }
    }
    for (dst, kind, score) in links {
        if *dst == id || shared::entry_seq(conn, *dst)?.is_none() {
            continue;
        }
        let score = if score.is_finite() {
            f64::from(*score)
        } else {
            0.0
        };
        conn.prepare_cached(
            "INSERT INTO entry_links(src, dst, kind, score, created_at) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(src, dst, kind) DO UPDATE SET score = excluded.score",
        )
        .and_then(|mut s| {
            s.execute(params![
                id.blob(),
                dst.blob(),
                enum_str(kind).map_err(boxed)?,
                score,
                at
            ])
        })
        .db()?;
    }
    Ok(())
}

/// Outgoing links and backlinks of `id` (backlinks use the `entry_links_dst` index).
pub(crate) const LINKS_SQL: &str = "
SELECT o.seq, x.kind, x.score FROM (
  SELECT dst AS other, kind, score FROM entry_links WHERE src = ?1
  UNION ALL
  SELECT src AS other, kind, score FROM entry_links WHERE dst = ?1
) x JOIN entries o ON o.id = x.other
WHERE o.deleted_at IS NULL AND o.id <> ?1";

fn links_conn(conn: &Connection, id: EntryId) -> Result<Vec<RelatedEntry>, StoreError> {
    let mut best: HashMap<(i64, LinkKind), f32> = HashMap::new();
    {
        let mut stmt = conn.prepare_cached(LINKS_SQL).db()?;
        let rows = stmt
            .query_map([id.blob()], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    crate::db::get_enum::<LinkKind>(r, 1)?,
                    r.get::<_, f64>(2)?,
                ))
            })
            .db()?;
        for row in rows {
            let (seq, kind, score) = row.db()?;
            let score = score as f32;
            let e = best.entry((seq, kind)).or_insert(score);
            if score > *e {
                *e = score;
            }
        }
    }
    let seqs: Vec<i64> = {
        let mut s: Vec<i64> = best.keys().map(|(seq, _)| *seq).collect();
        s.sort_unstable();
        s.dedup();
        s
    };
    let by_seq: HashMap<i64, EntrySummary> = {
        let list = summaries(conn, &seqs)?;
        seqs.iter().copied().zip(list).collect()
    };
    let mut out: Vec<(i64, RelatedEntry)> = best
        .into_iter()
        .filter_map(|((seq, kind), score)| {
            by_seq.get(&seq).map(|s| {
                (
                    seq,
                    RelatedEntry {
                        id: s.id,
                        title: s.title.clone(),
                        excerpt: excerpt(&s.display_text),
                        score,
                        kind,
                    },
                )
            })
        })
        .collect();
    out.sort_by(|a, b| {
        b.1.score
            .total_cmp(&a.1.score)
            .then_with(|| b.0.cmp(&a.0))
            .then_with(|| (a.1.kind as u8).cmp(&(b.1.kind as u8)))
    });
    Ok(out.into_iter().map(|(_, r)| r).collect())
}

fn excerpt(text: &str) -> String {
    let mut out: String = text.chars().take(EXCERPT_CHARS).collect();
    if text.chars().count() > EXCERPT_CHARS {
        out.push('…');
    }
    out
}

fn detail_conn(conn: &Connection, id: EntryId) -> Result<Option<EntryDetail>, StoreError> {
    let Some(summary) = summary_by_id(conn, id)? else {
        return Ok(None);
    };
    let source = stated_source(conn, id)?;
    let (origin, user_source, headline, display, norm_hash): (String, Option<String>, String, Option<[u8; 16]>, Option<i64>) =
        conn.prepare_cached(
            "SELECT origin, user_source, headline, display_refinement, norm_hash FROM entries WHERE id = ?1",
        )
        .and_then(|mut s| s.query_row([id.blob()], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))))
        .db()?;
    let headline = match (headline.as_str(), display) {
        ("original", _) => HeadlinePref::Original,
        ("refinement", Some(b)) => HeadlinePref::Refinement(RefinementId::from_blob(b)),
        _ => HeadlinePref::Auto,
    };
    let attribution: Option<QuoteAttribution> = conn
        .prepare_cached("SELECT data FROM quote_attributions WHERE entry_id = ?1")
        .and_then(|mut s| s.query_row([id.blob()], |r| get_json(r, 0)).optional())
        .db()?;
    Ok(Some(EntryDetail {
        originals: originals_conn(conn, id)?,
        refinements: refinements_conn(conn, id)?,
        analysis: latest_analysis_conn(conn, id)?,
        resources: resources::for_entry_conn(conn, id)?,
        attribution,
        related: links_conn(conn, id)?,
        stages: stages::get_conn(conn, id)?,
        origin: from_json(&origin)?,
        user_source,
        source,
        placements: placements_conn(conn, id)?,
        headline,
        near_duplicates: near_duplicates_conn(conn, id, norm_hash)?,
        sent_to_internet: query_log::for_entry_conn(conn, id)?,
        summary,
    }))
}

fn placements_conn(conn: &Connection, id: EntryId) -> Result<Vec<Placement>, StoreError> {
    let mut stmt = conn
        .prepare_cached(
            "SELECT DISTINCT dc.doc_id, d.title, d.path, dc.insert_kind FROM doc_citations dc
             JOIN documents d ON d.id = dc.doc_id
             WHERE dc.entry_id = ?1 AND dc.resource_id IS NULL ORDER BY d.seq, dc.insert_kind",
        )
        .db()?;
    let rows = stmt
        .query_map([id.blob()], |r| {
            let title: Option<String> = r.get(1)?;
            let path: String = r.get(2)?;
            Ok(Placement {
                doc: get_id(r, 0)?,
                doc_title: title
                    .filter(|t| !t.trim().is_empty())
                    .unwrap_or_else(|| super::docs::stem(&path)),
                kind: crate::db::get_enum(r, 3)?,
            })
        })
        .db()?;
    rows.collect::<rusqlite::Result<_>>().db()
}

fn near_duplicates_conn(
    conn: &Connection,
    id: EntryId,
    norm_hash: Option<i64>,
) -> Result<Vec<NearDuplicate>, StoreError> {
    let mut out: Vec<NearDuplicate> = Vec::new();
    let mut seen: HashSet<EntryId> = HashSet::new();
    {
        let mut stmt = conn
            .prepare_cached(
                "SELECT o.id, x.score, o.norm_hash IS ?2 FROM (
                   SELECT dst AS other, score FROM entry_links WHERE src = ?1 AND kind = 'duplicate'
                   UNION ALL
                   SELECT src AS other, score FROM entry_links WHERE dst = ?1 AND kind = 'duplicate'
                 ) x JOIN entries o ON o.id = x.other WHERE o.deleted_at IS NULL ORDER BY x.score DESC",
            )
            .db()?;
        let rows = stmt
            .query_map(params![id.blob(), norm_hash], |r| {
                Ok((
                    get_id::<EntryId>(r, 0)?,
                    r.get::<_, f64>(1)?,
                    r.get::<_, bool>(2)?,
                ))
            })
            .db()?;
        for row in rows {
            let (other, score, exact) = row.db()?;
            if other != id && seen.insert(other) {
                out.push(NearDuplicate {
                    other,
                    score: score as f32,
                    exact_text: exact,
                });
            }
        }
    }
    if let Some(h) = norm_hash {
        let mut stmt = conn
            .prepare_cached(
                "SELECT id FROM entries WHERE norm_hash = ?1 AND id <> ?2 AND deleted_at IS NULL ORDER BY seq",
            )
            .db()?;
        let rows = stmt
            .query_map(params![h, id.blob()], |r| get_id::<EntryId>(r, 0))
            .db()?;
        for other in rows {
            let other = other.db()?;
            if seen.insert(other) {
                out.push(NearDuplicate {
                    other,
                    score: 1.0,
                    exact_text: true,
                });
            }
        }
    }
    Ok(out)
}

/// A live entry (other than `except`) whose original v1 normalizes to `normalized`.
pub(crate) fn same_normalized_conn(
    conn: &Connection,
    normalized: &str,
    except: Option<EntryId>,
) -> Result<Option<EntryId>, StoreError> {
    let h = shared::norm_hash_of_normalized(normalized);
    let mut stmt = conn
        .prepare_cached(
            "SELECT e.id, o.text FROM entries e JOIN entry_originals o ON o.entry_id = e.id AND o.version = 1
             WHERE e.norm_hash = ?1 AND e.deleted_at IS NULL ORDER BY e.seq",
        )
        .db()?;
    let rows = stmt
        .query_map([h], |r| {
            Ok((get_id::<EntryId>(r, 0)?, r.get::<_, String>(1)?))
        })
        .db()?;
    for row in rows {
        let (id, text) = row.db()?;
        if Some(id) != except && cb_text::capture::normalize_for_dupe(&text) == normalized {
            return Ok(Some(id));
        }
    }
    Ok(None)
}

fn resolve_cite_key_conn(
    conn: &Connection,
    key: &str,
) -> Result<Option<CiteTargetView>, StoreError> {
    let key = key.trim().trim_start_matches('@').trim();
    if key.is_empty() {
        return Ok(None);
    }
    // A merge alias shadows the absorbed entry's own (now trashed) key.
    let alias: Option<EntryId> = conn
        .prepare_cached("SELECT entry_id FROM cite_key_aliases WHERE key = ?1")
        .and_then(|mut s| s.query_row([key], |r| get_id(r, 0)).optional())
        .db()?;
    if let Some(id) = alias {
        return Ok(summary_by_id(conn, id)?.map(CiteTargetView::Entry));
    }
    let entry: Option<EntryId> = conn
        .prepare_cached("SELECT id FROM entries WHERE cite_key = ?1")
        .and_then(|mut s| s.query_row([key], |r| get_id(r, 0)).optional())
        .db()?;
    if let Some(id) = entry {
        return Ok(summary_by_id(conn, id)?.map(CiteTargetView::Entry));
    }
    let res: Option<cb_types::ResourceId> = conn
        .prepare_cached("SELECT id FROM resources WHERE cite_key = ?1")
        .and_then(|mut s| s.query_row([key], |r| get_id(r, 0)).optional())
        .db()?;
    let Some(rid) = res else {
        return Ok(None);
    };
    let owner: Option<EntryId> = conn
        .prepare_cached(
            "SELECT er.entry_id FROM entry_resources er JOIN entries e ON e.id = er.entry_id
             WHERE er.resource_id = ?1
             ORDER BY er.state = 'saved' DESC, e.deleted_at IS NULL DESC, er.updated_at DESC LIMIT 1",
        )
        .and_then(|mut s| s.query_row([rid.blob()], |r| get_id(r, 0)).optional())
        .db()?;
    let Some(entry) = owner else {
        return Ok(None);
    };
    Ok(
        resources::get_conn(conn, rid)?
            .map(|resource| CiteTargetView::Resource { resource, entry }),
    )
}

/// A note (`e`) the person deleted, as opposed to one that a merge put into another.
const THROWN_AWAY: &str = "e.deleted_at IS NOT NULL
    AND NOT EXISTS (SELECT 1 FROM cite_key_aliases a WHERE a.key = e.cite_key AND a.entry_id <> e.id)";

fn purge_one(conn: &Connection, id: EntryId, at: Timestamp) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO cite_key_retired(key, retired_at)
           SELECT cite_key, ?2 FROM entries WHERE id = ?1
           UNION SELECT key, ?2 FROM cite_key_aliases WHERE entry_id = ?1
         ON CONFLICT(key) DO NOTHING",
        params![id.blob(), ts(at)],
    )
    .db()?;
    conn.execute(
        "DELETE FROM embeddings WHERE owner_kind = 'original' AND substr(owner_id, 1, 16) = ?1",
        [id.blob()],
    )
    .db()?;
    conn.execute(
        "DELETE FROM embeddings WHERE owner_kind = 'refinement'
           AND owner_id IN (SELECT id FROM refinements WHERE entry_id = ?1)",
        [id.blob()],
    )
    .db()?;
    conn.execute("DELETE FROM entries WHERE id = ?1", [id.blob()])
        .db()?;
    Ok(())
}

fn merge_tx(conn: &Connection, keep: EntryId, absorb: EntryId) -> Result<(), StoreError> {
    require_entry(conn, keep)?;
    require_entry(conn, absorb)?;
    if keep == absorb {
        return Ok(());
    }
    let at = now();
    // Originals: appended to keep as new versions, oldest first; keep's current version is unchanged.
    let first = next_version(conn, keep)?;
    for (version, o) in (first..).zip(originals_conn(conn, absorb)?) {
        insert_original(conn, keep, version, &o.text, &o.author, at)?;
    }
    // Links in both directions (never a self-link); the higher score wins.
    conn.execute(
        "INSERT INTO entry_links(src, dst, kind, score, created_at)
           SELECT ?1, dst, kind, score, created_at FROM entry_links WHERE src = ?2 AND dst <> ?1 AND true
         ON CONFLICT(src, dst, kind) DO UPDATE SET score = max(score, excluded.score)",
        params![keep.blob(), absorb.blob()],
    )
    .db()?;
    conn.execute(
        "INSERT INTO entry_links(src, dst, kind, score, created_at)
           SELECT src, ?1, kind, score, created_at FROM entry_links WHERE dst = ?2 AND src <> ?1 AND true
         ON CONFLICT(src, dst, kind) DO UPDATE SET score = max(score, excluded.score)",
        params![keep.blob(), absorb.blob()],
    )
    .db()?;
    // Tags (a tag keep's user blocked stays off unless it was a user tag on the absorbed entry).
    let tags: Vec<(String, String)> = {
        let mut stmt = conn
            .prepare_cached(
                "SELECT t.name, et.prov FROM entry_tags et JOIN tags t ON t.id = et.tag_id WHERE et.entry_id = ?1",
            )
            .db()?;
        let rows = stmt
            .query_map([absorb.blob()], |r| Ok((r.get(0)?, r.get(1)?)))
            .db()?;
        rows.collect::<rusqlite::Result<_>>().db()?
    };
    let blocked: HashSet<String> = blocked_tags_conn(conn, keep)?
        .into_iter()
        .map(|t| crate::db::fold(&t))
        .collect();
    for (name, prov) in tags {
        if prov == "user" {
            unblock_tag(conn, keep, &name)?;
            add_tag(conn, keep, &name, Provenance::User, at)?;
        } else if !blocked.contains(&crate::db::fold(&name)) {
            add_tag(conn, keep, &name, Provenance::Model, at)?;
        }
    }
    // Collections (keep takes absorb's place where it was not a member already), sources and uses in documents.
    conn.execute(
        "INSERT OR IGNORE INTO collection_entries(collection_id, entry_id, position, added_at)
           SELECT collection_id, ?1, position, added_at FROM collection_entries WHERE entry_id = ?2",
        params![keep.blob(), absorb.blob()],
    )
    .db()?;
    conn.execute(
        "DELETE FROM collection_entries WHERE entry_id = ?1",
        [absorb.blob()],
    )
    .db()?;
    conn.execute(
        "INSERT OR IGNORE INTO entry_resources(entry_id, resource_id, run_id, score, rank, features, relation, why,
           state, updated_at)
           SELECT ?1, resource_id, run_id, score, rank, features, relation, why, state, updated_at
           FROM entry_resources WHERE entry_id = ?2",
        params![keep.blob(), absorb.blob()],
    )
    .db()?;
    conn.execute(
        "UPDATE OR IGNORE doc_citations SET entry_id = ?1 WHERE entry_id = ?2",
        params![keep.blob(), absorb.blob()],
    )
    .db()?;
    // The questions it bears on, and what bears on it. What is known of keep already stays.
    for side in ["entry", "question"] {
        let sql = format!("UPDATE OR IGNORE gathered SET {side} = ?1 WHERE {side} = ?2");
        conn.execute(&sql, params![keep.blob(), absorb.blob()]).db()?;
    }
    // Cite keys: absorb's key (and every alias that pointed at it) now resolve to keep.
    conn.execute(
        "UPDATE cite_key_aliases SET entry_id = ?1 WHERE entry_id = ?2",
        params![keep.blob(), absorb.blob()],
    )
    .db()?;
    conn.execute(
        "INSERT INTO cite_key_aliases(key, entry_id, created_at)
           SELECT cite_key, ?1, ?3 FROM entries WHERE id = ?2
         ON CONFLICT(key) DO UPDATE SET entry_id = excluded.entry_id",
        params![keep.blob(), absorb.blob(), ts(at)],
    )
    .db()?;
    conn.execute(
        "UPDATE entries SET deleted_at = ?2 WHERE id = ?1 AND deleted_at IS NULL",
        params![absorb.blob(), ts(at)],
    )
    .db()?;
    mark_reviewed(conn, keep, at)?;
    touch_updated(conn, keep, at)?;
    refresh_sort_keys(conn, keep)?;
    Ok(())
}
