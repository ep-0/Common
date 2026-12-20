//! Helpers shared by the repositories: entry lookup, the single insert path for entries, stable cite keys, tags, the
//! casefolded sort keys, the Inbox, and the Book row (`EntrySummary`) builder.

use std::collections::{HashMap, HashSet};

use cb_types::{
    EntryId, EntryKind, EntryOrigin, EntryStatus, EntrySummary, InsightKind, Provenance, TagView,
    TextAuthor, Timestamp,
};
use rusqlite::{Connection, OptionalExtension, Transaction, params};

use crate::StoreError;
use crate::db::{
    Db, IdBlob, count_u32, enum_str, fold, get_enum, get_id, get_opt_enum, get_opt_ts, get_ts,
    get_u32, to_json, ts,
};

/// The `seq` of entry `id`, if it exists.
pub(crate) fn entry_seq(conn: &Connection, id: EntryId) -> Result<Option<i64>, StoreError> {
    conn.prepare_cached("SELECT seq FROM entries WHERE id = ?1")
        .and_then(|mut s| s.query_row([id.blob()], |r| r.get(0)).optional())
        .db()
}

/// The `seq` of entry `id`, or `NotFound`.
pub(crate) fn require_entry(conn: &Connection, id: EntryId) -> Result<i64, StoreError> {
    entry_seq(conn, id)?.ok_or(StoreError::NotFound)
}

/// Sets `reviewed_at` (the entry leaves the Inbox) unless it is already set.
pub(crate) fn mark_reviewed(
    conn: &Connection,
    id: EntryId,
    now: Timestamp,
) -> Result<(), StoreError> {
    conn.prepare_cached("UPDATE entries SET reviewed_at = COALESCE(reviewed_at, ?2) WHERE id = ?1")
        .and_then(|mut s| s.execute(params![id.blob(), ts(now)]))
        .db()?;
    Ok(())
}

/// Records a user action on the entry: `updated_at` = now ("recently touched").
pub(crate) fn touch_updated(
    conn: &Connection,
    id: EntryId,
    now: Timestamp,
) -> Result<(), StoreError> {
    conn.prepare_cached("UPDATE entries SET updated_at = ?2 WHERE id = ?1")
        .and_then(|mut s| s.execute(params![id.blob(), ts(now)]))
        .db()?;
    Ok(())
}

/// A tag name as stored: trimmed, without leading `#`, inner whitespace collapsed; `None` when nothing is left.
pub(crate) fn normalize_tag(raw: &str) -> Option<String> {
    let name = raw.trim().trim_start_matches('#').trim();
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    (!name.is_empty()).then_some(name)
}

/// The comparison key of a tag name (`tags.name_key`): the Unicode casefold used for every tag lookup, so the
/// user's "Émotion" and the model's "émotion" are one tag.
pub(crate) fn tag_key(name: &str) -> String {
    fold(name)
}

/// The id of tag `name` (compared by [`tag_key`]), creating it if needed. An existing tag keeps its spelling.
pub(crate) fn tag_id(conn: &Connection, name: &str, now: Timestamp) -> Result<i64, StoreError> {
    let key = tag_key(name);
    conn.prepare_cached(
        "INSERT OR IGNORE INTO tags(name, name_key, created_at) VALUES (?1, ?2, ?3)",
    )
    .and_then(|mut s| s.execute(params![name, key, ts(now)]))
    .db()?;
    conn.prepare_cached("SELECT id FROM tags WHERE name_key = ?1")
        .and_then(|mut s| s.query_row([key], |r| r.get(0)))
        .db()
}

/// Removes every tag block of `entry` whose name has the same [`tag_key`] as `name`.
pub(crate) fn unblock_tag(conn: &Connection, entry: EntryId, name: &str) -> Result<(), StoreError> {
    let key = tag_key(name);
    let blocked: Vec<String> = {
        let mut stmt = conn
            .prepare_cached("SELECT tag_name FROM entry_tag_blocks WHERE entry_id = ?1")
            .db()?;
        let rows = stmt
            .query_map([entry.blob()], |r| r.get::<_, String>(0))
            .db()?;
        rows.collect::<rusqlite::Result<_>>().db()?
    };
    for b in blocked.iter().filter(|b| tag_key(b) == key) {
        conn.execute(
            "DELETE FROM entry_tag_blocks WHERE entry_id = ?1 AND tag_name = ?2",
            params![entry.blob(), b],
        )
        .db()?;
    }
    Ok(())
}

/// Migration 3 post-step: fills `tags.name_key`, merges tags that only differ in (Unicode) case into the oldest one
/// (a user tag wins over a model tag on the same entry), then creates the UNIQUE index on the key.
pub(crate) fn backfill_tag_keys(conn: &Connection) -> Result<(), StoreError> {
    let rows: Vec<(i64, String)> = {
        let mut stmt = conn.prepare("SELECT id, name FROM tags ORDER BY id").db()?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).db()?;
        rows.collect::<rusqlite::Result<_>>().db()?
    };
    let mut first: HashMap<String, i64> = HashMap::new();
    for (id, name) in rows {
        let key = tag_key(&name);
        if let Some(&keep) = first.get(&key) {
            tracing::info!(tag = %name, "merging a tag that differs from another only in case");
            conn.execute(
                "UPDATE entry_tags SET prov = 'user'
                 WHERE tag_id = ?1 AND entry_id IN (SELECT entry_id FROM entry_tags WHERE tag_id = ?2 AND prov = 'user')",
                params![keep, id],
            )
            .db()?;
            conn.execute(
                "UPDATE OR IGNORE entry_tags SET tag_id = ?1 WHERE tag_id = ?2",
                params![keep, id],
            )
            .db()?;
            conn.execute("DELETE FROM tags WHERE id = ?1", [id]).db()?;
        } else {
            conn.execute(
                "UPDATE tags SET name_key = ?2 WHERE id = ?1",
                params![id, key],
            )
            .db()?;
            first.insert(key, id);
        }
    }
    conn.execute_batch("CREATE UNIQUE INDEX tags_name_key ON tags(name_key);")
        .db()
}

/// Puts tag `name` on the entry. A user tag replaces a model tag of the same name (prov becomes `user`); a model tag
/// never downgrades a user tag. Returns false when `name` normalizes to nothing.
pub(crate) fn add_tag(
    conn: &Connection,
    entry: EntryId,
    name: &str,
    prov: Provenance,
    now: Timestamp,
) -> Result<bool, StoreError> {
    let Some(name) = normalize_tag(name) else {
        return Ok(false);
    };
    let prov = if prov == Provenance::User {
        "user"
    } else {
        "model"
    };
    let tag = tag_id(conn, &name, now)?;
    conn.prepare_cached(
        "INSERT INTO entry_tags(entry_id, tag_id, prov) VALUES (?1, ?2, ?3)
         ON CONFLICT(entry_id, tag_id) DO UPDATE SET prov = 'user' WHERE excluded.prov = 'user' AND prov <> 'user'",
    )
    .and_then(|mut s| s.execute(params![entry.blob(), tag, prov]))
    .db()?;
    Ok(true)
}

/// True when `key` is used anywhere in the cite-key namespace (entries, resources, merge aliases, retired keys).
pub(crate) fn cite_key_taken(conn: &Connection, key: &str) -> Result<bool, StoreError> {
    conn.prepare_cached(
        "SELECT EXISTS(SELECT 1 FROM entries WHERE cite_key = ?1)
             OR EXISTS(SELECT 1 FROM resources WHERE cite_key = ?1)
             OR EXISTS(SELECT 1 FROM cite_key_aliases WHERE key = ?1)
             OR EXISTS(SELECT 1 FROM cite_key_retired WHERE key = ?1)",
    )
    .and_then(|mut s| s.query_row([key], |r| r.get(0)))
    .db()
}

/// A key unique across the whole namespace: `base`, else `base-2`, `base-3`, ... (the smallest free suffix). Runs on
/// the single writer inside the insert transaction, so two inserts can never race for a key.
pub(crate) fn allocate_cite_key(conn: &Connection, base: &str) -> Result<String, StoreError> {
    let base = if base.is_empty() { "note" } else { base };
    if !cite_key_taken(conn, base)? {
        return Ok(base.to_owned());
    }
    let pattern = format!("{}-%", escape_like(base));
    let mut used: HashSet<String> = HashSet::new();
    for sql in [
        "SELECT cite_key FROM entries WHERE cite_key LIKE ?1 ESCAPE '\\'",
        "SELECT cite_key FROM resources WHERE cite_key LIKE ?1 ESCAPE '\\'",
        "SELECT key FROM cite_key_aliases WHERE key LIKE ?1 ESCAPE '\\'",
        "SELECT key FROM cite_key_retired WHERE key LIKE ?1 ESCAPE '\\'",
    ] {
        let mut stmt = conn.prepare_cached(sql).db()?;
        let rows = stmt.query_map([&pattern], |r| r.get::<_, String>(0)).db()?;
        for k in rows {
            used.insert(k.db()?.to_ascii_lowercase());
        }
    }
    let base_lower = base.to_ascii_lowercase();
    let mut n: u64 = 2;
    loop {
        let candidate = format!("{base_lower}-{n}");
        if !used.contains(&candidate) {
            return Ok(format!("{base}-{n}"));
        }
        n += 1;
    }
}

fn escape_like(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// xxh3 of `cb_text::capture::normalize_for_dupe(text)`, as stored in `entries.norm_hash`.
pub(crate) fn norm_hash_of_normalized(normalized: &str) -> i64 {
    i64::from_le_bytes(xxhash_rust::xxh3::xxh3_64(normalized.as_bytes()).to_le_bytes())
}

/// Everything the single entry insert path needs.
pub(crate) struct NewEntry<'a> {
    pub(crate) id: EntryId,
    pub(crate) kind: EntryKind,
    pub(crate) kind_prov: Provenance,
    pub(crate) insight_kind: Option<InsightKind>,
    pub(crate) title: &'a str,
    pub(crate) title_prov: Provenance,
    pub(crate) origin: &'a EntryOrigin,
    pub(crate) user_source: Option<&'a str>,
    pub(crate) stated_author: Option<&'a str>,
    pub(crate) stated_work: Option<&'a str>,
    pub(crate) stated_locator: Option<&'a str>,
    pub(crate) journal_seq: Option<i64>,
    pub(crate) text: &'a str,
    pub(crate) author: &'a TextAuthor,
    pub(crate) private: bool,
    pub(crate) reviewed: bool,
    pub(crate) now: Timestamp,
}

/// Trims an optional user-stated field; blank becomes `None`.
pub(crate) fn clean_opt(s: Option<&str>) -> Option<&str> {
    s.map(str::trim).filter(|s| !s.is_empty())
}

/// The single insert path for entries: the row (with its stable cite key, assigned here and never changed), original
/// v1 and the sort keys. Returns the new row's `seq`.
pub(crate) fn insert_entry(conn: &Connection, n: &NewEntry<'_>) -> Result<i64, StoreError> {
    let stated_author = clean_opt(n.stated_author);
    let stated_work = clean_opt(n.stated_work);
    let stated_locator = clean_opt(n.stated_locator);
    let base = cb_text::cite::base_key(stated_author, stated_work, stated_locator, None, n.title);
    let cite_key = allocate_cite_key(conn, &base)?;
    let norm = norm_hash_of_normalized(&cb_text::capture::normalize_for_dupe(n.text));
    let now = ts(n.now);
    let kind = enum_str(&n.kind)?;
    let insight_kind = n.insight_kind.map(|k| enum_str(&k)).transpose()?;
    let kind_prov = enum_str(&n.kind_prov)?;
    let title_prov = enum_str(&n.title_prov)?;
    let origin = to_json(n.origin)?;
    let reviewed_at = n.reviewed.then_some(now.as_str());
    conn.prepare_cached(
        "INSERT INTO entries(id, kind, insight_kind, kind_prov, title, title_prov, origin, user_source, stated_author,
           stated_work, stated_locator, journal_seq, norm_hash, private, reviewed_at, cite_key, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?17)",
    )
    .and_then(|mut s| {
        s.execute(params![
            n.id.blob(),
            kind,
            insight_kind,
            kind_prov,
            n.title,
            title_prov,
            origin,
            clean_opt(n.user_source),
            stated_author,
            stated_work,
            stated_locator,
            n.journal_seq,
            norm,
            n.private,
            reviewed_at,
            cite_key,
            now,
        ])
    })
    .db()?;
    let seq = conn.last_insert_rowid();
    insert_original(conn, n.id, 1, n.text, n.author, n.now)?;
    refresh_sort_keys(conn, n.id)?;
    Ok(seq)
}

/// Appends one original version (the FTS row is rebuilt by trigger).
pub(crate) fn insert_original(
    conn: &Connection,
    id: EntryId,
    version: u32,
    text: &str,
    author: &TextAuthor,
    now: Timestamp,
) -> Result<(), StoreError> {
    let (who, model) = match author {
        TextAuthor::User => ("user", None),
        TextAuthor::Model { model } => ("model", Some(model.as_str())),
    };
    conn.prepare_cached(
        "INSERT INTO entry_originals(entry_id, version, text, author, author_model, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )
    .and_then(|mut s| s.execute(params![id.blob(), version, text, who, model, ts(now)]))
    .db()?;
    Ok(())
}

/// Recomputes `title_fold`, `author_fold` and `tag_first` of one entry (casefolding is done here, in Rust).
pub(crate) fn refresh_sort_keys(conn: &Connection, id: EntryId) -> Result<(), StoreError> {
    let row: Option<(String, Option<String>)> = conn
        .prepare_cached(
            "SELECT e.title, COALESCE(NULLIF(trim(qa.found_author), ''), e.stated_author)
             FROM entries e LEFT JOIN quote_attributions qa ON qa.entry_id = e.id WHERE e.id = ?1",
        )
        .and_then(|mut s| {
            s.query_row([id.blob()], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()
        })
        .db()?;
    let Some((title, author)) = row else {
        return Ok(());
    };
    let mut stmt = conn
        .prepare_cached(
            "SELECT t.name FROM entry_tags et JOIN tags t ON t.id = et.tag_id WHERE et.entry_id = ?1",
        )
        .db()?;
    let mut tag_first: Option<String> = None;
    for name in stmt
        .query_map([id.blob()], |r| r.get::<_, String>(0))
        .db()?
    {
        let f = fold(&name.db()?);
        if !f.is_empty() && tag_first.as_ref().is_none_or(|t| f < *t) {
            tag_first = Some(f);
        }
    }
    let author_fold = author.map(|a| fold(&a)).filter(|a| !a.is_empty());
    conn.prepare_cached(
        "UPDATE entries SET title_fold = ?2, author_fold = ?3, tag_first = ?4 WHERE id = ?1",
    )
    .and_then(|mut s| s.execute(params![id.blob(), fold(&title), author_fold, tag_first]))
    .db()?;
    Ok(())
}

/// Migration 2 post-step: computes the sort keys of every existing entry.
pub(crate) fn refresh_all_sort_keys(tx: &Transaction<'_>) -> Result<(), StoreError> {
    let ids: Vec<EntryId> = {
        let mut stmt = tx.prepare("SELECT id FROM entries").db()?;
        let rows = stmt.query_map([], |r| get_id::<EntryId>(r, 0)).db()?;
        rows.collect::<rusqlite::Result<_>>().db()?
    };
    for id in ids {
        refresh_sort_keys(tx, id)?;
    }
    Ok(())
}

/// The Book row of one entry.
pub(crate) fn summary_by_id(
    conn: &Connection,
    id: EntryId,
) -> Result<Option<EntrySummary>, StoreError> {
    match entry_seq(conn, id)? {
        Some(seq) => Ok(summaries(conn, &[seq])?.into_iter().next()),
        None => Ok(None),
    }
}

/// The Book row of one entry that must exist.
pub(crate) fn require_summary(conn: &Connection, id: EntryId) -> Result<EntrySummary, StoreError> {
    summary_by_id(conn, id)?.ok_or(StoreError::NotFound)
}

const SUMMARY_SQL: &str = "
SELECT e.seq, e.id, e.kind, e.title, e.created_at, e.updated_at, e.status, e.pinned, e.archived, e.private,
       e.n_used, e.n_sources, e.starred, e.insight_kind, e.last_seen_at, e.cite_key, e.reviewed_at IS NULL,
       e.headline, e.current_version,
       (SELECT o.text FROM entry_originals o WHERE o.entry_id = e.id AND o.version = e.current_version),
       r.text, r.status, r.original_version, r.kind,
       qa.status,
       COALESCE(NULLIF(trim(qa.found_author), ''), e.stated_author),
       (SELECT count(*) FROM entry_resources er WHERE er.entry_id = e.id AND er.state = 'saved'),
       (SELECT r2.status FROM refinements r2 WHERE r2.entry_id = e.id AND r2.original_version = e.current_version
          ORDER BY r2.created_at DESC, r2.id DESC LIMIT 1) = 'flagged'
FROM entries e
LEFT JOIN refinements r ON r.id = e.display_refinement AND r.entry_id = e.id
LEFT JOIN quote_attributions qa ON qa.entry_id = e.id
WHERE e.seq IN (SELECT value FROM json_each(?1))";

const SUMMARY_TAGS_SQL: &str = "
SELECT e.seq, t.name, et.prov FROM entries e
JOIN entry_tags et ON et.entry_id = e.id JOIN tags t ON t.id = et.tag_id
WHERE e.seq IN (SELECT value FROM json_each(?1))";

/// The Book rows of `seqs`, in the order given (unknown seqs are skipped).
pub(crate) fn summaries(conn: &Connection, seqs: &[i64]) -> Result<Vec<EntrySummary>, StoreError> {
    if seqs.is_empty() {
        return Ok(Vec::new());
    }
    let list = to_json(seqs)?;
    let mut by_seq: HashMap<i64, EntrySummary> = HashMap::with_capacity(seqs.len());
    {
        let mut stmt = conn.prepare_cached(SUMMARY_SQL).db()?;
        let rows = stmt.query_map([&list], summary_row).db()?;
        for row in rows {
            let (seq, s) = row.db()?;
            by_seq.insert(seq, s);
        }
    }
    {
        let mut stmt = conn.prepare_cached(SUMMARY_TAGS_SQL).db()?;
        let rows = stmt
            .query_map([&list], |r| {
                let prov: String = r.get(2)?;
                Ok((
                    r.get::<_, i64>(0)?,
                    TagView {
                        name: r.get(1)?,
                        provenance: if prov == "user" {
                            Provenance::User
                        } else {
                            Provenance::Model
                        },
                    },
                ))
            })
            .db()?;
        for row in rows {
            let (seq, tag) = row.db()?;
            if let Some(s) = by_seq.get_mut(&seq) {
                s.tags.push(tag);
            }
        }
    }
    let mut out = Vec::with_capacity(seqs.len());
    for seq in seqs {
        if let Some(mut s) = by_seq.remove(seq) {
            s.tags
                .sort_by_cached_key(|t| (fold(&t.name), t.name.clone()));
            out.push(s);
        }
    }
    Ok(out)
}

fn summary_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<(i64, EntrySummary)> {
    let kind: EntryKind = get_enum(r, 2)?;
    let headline: String = r.get(17)?;
    let current_version: i64 = r.get(18)?;
    let original: Option<String> = r.get(19)?;
    let ref_text: Option<String> = r.get(20)?;
    let ref_status: Option<String> = r.get(21)?;
    let ref_version: Option<i64> = r.get(22)?;
    let ref_kind: Option<String> = r.get(23)?;
    let refined = match (headline.as_str(), ref_text) {
        // Someone else's words are never shown reworded, also when a rewording was chosen before it was a quotation.
        _ if kind.is_verbatim() => None,
        ("original", _) | (_, None) => None,
        ("refinement", Some(t)) => Some(t),
        (_, Some(t)) => {
            let auto_ok = ref_status.as_deref() == Some("ok")
                && ref_version == Some(current_version)
                && matches!(ref_kind.as_deref(), Some("rephrase" | "user_edit"));
            auto_ok.then_some(t)
        }
    };
    let showing_refinement = refined.is_some();
    let display_text = refined.or(original).unwrap_or_default();
    let summary = EntrySummary {
        id: get_id(r, 1)?,
        kind,
        title: r.get(3)?,
        display_text,
        showing_refinement,
        tags: Vec::new(),
        created_at: get_ts(r, 4)?,
        updated_at: get_ts(r, 5)?,
        status: get_enum::<EntryStatus>(r, 6)?,
        pinned: r.get(7)?,
        archived: r.get(8)?,
        private: r.get(9)?,
        placed_in_docs: get_u32(r, 10)?,
        saved_resources: get_u32(r, 26)?,
        resources: get_u32(r, 11)?,
        attribution: get_opt_enum(r, 24)?,
        flagged: r.get::<_, Option<bool>>(27)?.unwrap_or(false),
        starred: r.get(12)?,
        insight_kind: get_opt_enum(r, 13)?,
        author: r
            .get::<_, Option<String>>(25)?
            .map(|a| a.trim().to_owned())
            .filter(|a| !a.is_empty()),
        last_seen_at: get_opt_ts(r, 14)?,
        cite_key: r.get(15)?,
        in_inbox: r.get(16)?,
    };
    Ok((r.get(0)?, summary))
}

/// `count(*)`-style helper for u32 results.
pub(crate) fn count(
    conn: &Connection,
    sql: &str,
    p: impl rusqlite::Params,
) -> Result<u32, StoreError> {
    let n: i64 = conn
        .prepare_cached(sql)
        .and_then(|mut s| s.query_row(p, |r| r.get(0)))
        .db()?;
    Ok(count_u32(n))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tag_names_are_normalized() {
        assert_eq!(normalize_tag("  #stoicism "), Some("stoicism".to_owned()));
        assert_eq!(normalize_tag("##a   b"), Some("a b".to_owned()));
        assert_eq!(normalize_tag(" # "), None);
        assert_eq!(normalize_tag(""), None);
    }

    #[test]
    fn like_patterns_are_escaped() {
        assert_eq!(escape_like("a_b%c\\"), "a\\_b\\%c\\\\");
    }
}
