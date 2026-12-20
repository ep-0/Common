//! `Docs`: library documents keyed by a stable `DocId`, recent files, snapshots, the document full-text index and
//! citation (usage) tracking in `doc_citations` (DESIGN §4.4, §5.1).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use cb_types::{
    DocId, DocMeta, EntryId, InsertKind, InsertPayload, InsertTarget, ResourceId, SnapshotMeta,
    Timestamp,
};
use rusqlite::{Connection, OptionalExtension, params};

use super::shared::{mark_reviewed, require_entry};
use crate::db::{
    Db, IdBlob, enum_str, fold, get_enum, get_id, get_opt_id, get_ts, get_u32, now, path_str, ts,
};
use crate::{Store, StoreError};

/// Default number of recent documents when `limit` is 0.
const DEFAULT_RECENT: u32 = 20;

/// One citation or entry use found in a saved document, the input of [`Docs::reconcile_citations`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CitationRef {
    /// The entry used (or whose source was cited).
    pub entry: EntryId,
    /// `None` = the entry itself was used; `Some` = one of its sources was cited.
    pub resource: Option<ResourceId>,
    /// How it was inserted.
    pub kind: InsertKind,
    /// The key as it appears in the text (quote, citation).
    pub cite_key: Option<String>,
}

/// Document repository; obtained from [`Store::docs`].
#[derive(Clone, Copy, Debug)]
pub struct Docs<'a> {
    pub(crate) store: &'a Store,
}

/// The file name of `path` without its extension (a document's title when it has none).
pub(crate) fn stem(path: &str) -> String {
    let name = path.rsplit(['\\', '/']).next().unwrap_or(path);
    match name.rsplit_once('.') {
        Some((s, _)) if !s.is_empty() => s.to_owned(),
        _ => name.to_owned(),
    }
}

pub(super) const DOC_COLS: &str = "id, path, title, word_count, updated_at";

pub(super) fn doc_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<DocMeta> {
    let path: String = r.get(1)?;
    let title: Option<String> = r.get(2)?;
    Ok(DocMeta {
        id: get_id(r, 0)?,
        title: title
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| stem(&path)),
        path: PathBuf::from(path),
        word_count: crate::db::get_opt_u32(r, 3)?.unwrap_or(0),
        updated_at: get_ts(r, 4)?,
    })
}

/// The document at `path`, compared by [`path_key`]: case-insensitively (Unicode) and with `/` equal to `\`
/// (Windows file names). The same key decides `upsert`, `move_path` and the UNIQUE index, so a file has one row.
pub(super) fn by_path_conn(conn: &Connection, path: &str) -> Result<Option<DocMeta>, StoreError> {
    conn.prepare_cached(&format!(
        "SELECT {DOC_COLS} FROM documents WHERE path_key = ?1"
    ))
    .and_then(|mut s| s.query_row([path_key(path)], doc_row).optional())
    .db()
}

pub(super) fn by_id_conn(conn: &Connection, doc: DocId) -> Result<Option<DocMeta>, StoreError> {
    conn.prepare_cached(&format!("SELECT {DOC_COLS} FROM documents WHERE id = ?1"))
        .and_then(|mut s| s.query_row([doc.blob()], doc_row).optional())
        .db()
}

pub(super) fn require_doc(conn: &Connection, doc: DocId) -> Result<(), StoreError> {
    let ok: bool = conn
        .prepare_cached("SELECT EXISTS(SELECT 1 FROM documents WHERE id = ?1)")
        .and_then(|mut s| s.query_row([doc.blob()], |r| r.get(0)))
        .db()?;
    if ok {
        Ok(())
    } else {
        Err(StoreError::NotFound)
    }
}

/// `Quote` and `Citation` are both found as `[@key]` in the text, so reconcile treats them as one class.
fn class(k: InsertKind) -> u8 {
    match k {
        InsertKind::Quote | InsertKind::Citation => 0,
        InsertKind::Link => 1,
        InsertKind::NoteText => 2,
    }
}

impl Docs<'_> {
    /// Creates or updates the row for `path` (keeping its `DocId`) with the title and word count.
    ///
    /// Paths compare case-insensitively (Unicode) and `/` equals `\` (Windows file names); an existing row keeps the
    /// spelling of its path.
    pub async fn upsert(
        &self,
        path: PathBuf,
        title: String,
        words: u32,
    ) -> Result<DocMeta, StoreError> {
        let p = path_str(&path);
        self.store
            .write("docs.upsert", move |tx| {
                let at = ts(now());
                match by_path_conn(tx, &p)? {
                    Some(existing) => {
                        tx.execute(
                            "UPDATE documents SET title = ?2, word_count = ?3, updated_at = ?4 WHERE id = ?1",
                            params![existing.id.blob(), title, words, at],
                        )
                        .db()?;
                        by_id_conn(tx, existing.id)?.ok_or(StoreError::NotFound)
                    }
                    None => {
                        let id = DocId::new();
                        tx.execute(
                            "INSERT INTO documents(id, path, path_key, title, word_count, created_at, updated_at)
                             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
                            params![id.blob(), p, path_key(&p), title, words, at],
                        )
                        .db()?;
                        by_id_conn(tx, id)?.ok_or(StoreError::NotFound)
                    }
                }
            })
            .await
    }

    /// The document at `path`, if known.
    pub async fn by_path(&self, path: PathBuf) -> Result<Option<DocMeta>, StoreError> {
        let p = path_str(&path);
        self.store.read(move |conn| by_path_conn(conn, &p)).await
    }

    /// The document with id `doc`, if known.
    pub async fn by_id(&self, doc: DocId) -> Result<Option<DocMeta>, StoreError> {
        self.store.read(move |conn| by_id_conn(conn, doc)).await
    }

    /// Rename, move, Save As and trash keep the DocId, so doc_citations, the folio and recovery stay attached.
    /// For a folder, every row whose path starts with `from\` is rewritten in the same transaction.
    /// Returns (doc, old path, new path) for every row rewritten.
    ///
    /// Paths compare case-insensitively; `\` and `/` both separate folders. A known document already at a target
    /// path (Save As over another document) is replaced: its row is removed together with its full-text row and its
    /// citations (its text is gone), its snapshots move to the document that replaced it (the file's earlier
    /// versions stay recoverable), and its folio becomes a manual collection (the entries stay grouped).
    pub async fn move_path(
        &self,
        from: PathBuf,
        to: PathBuf,
    ) -> Result<Vec<(DocId, PathBuf, PathBuf)>, StoreError> {
        let from = path_str(&from);
        let to = path_str(&to);
        self.store
            .write("docs.move_path", move |tx| move_path_tx(tx, &from, &to))
            .await
    }

    /// Forgets the document at `path` (or every document in that folder) with its earlier versions: the file is deleted
    /// for good. A folio becomes a manual collection, so the notes in it stay together. Returns the documents.
    pub async fn forget_path(&self, path: PathBuf) -> Result<Vec<DocId>, StoreError> {
        let path = path_str(&path);
        self.store
            .write("docs.forget_path", move |tx| {
                let all: Vec<(DocId, String)> = {
                    let mut stmt = tx.prepare_cached("SELECT id, path FROM documents").db()?;
                    let rows = stmt.query_map([], |r| Ok((get_id(r, 0)?, r.get(1)?))).db()?;
                    rows.collect::<rusqlite::Result<_>>().db()?
                };
                let mut gone = Vec::new();
                for (doc, at) in all {
                    if moved_path(&at, &path, &path).is_none() {
                        continue;
                    }
                    super::lessons::drop_own_folio(tx, doc)?;
                    tx.execute(
                        "UPDATE collections SET kind = 'manual', doc_id = NULL WHERE kind = 'folio' AND doc_id = ?1",
                        [doc.blob()],
                    )
                    .db()?;
                    tx.execute("DELETE FROM documents WHERE id = ?1", [doc.blob()]).db()?;
                    gone.push(doc);
                }
                Ok(gone)
            })
            .await
    }

    /// Sets documents.last_opened_at to now.
    pub async fn touch_opened(&self, doc: DocId) -> Result<(), StoreError> {
        self.store
            .write("docs.touch_opened", move |tx| {
                let n = tx
                    .execute(
                        "UPDATE documents SET last_opened_at = ?2 WHERE id = ?1",
                        params![doc.blob(), ts(now())],
                    )
                    .db()?;
                if n == 0 {
                    return Err(StoreError::NotFound);
                }
                Ok(())
            })
            .await
    }

    /// Recently opened documents with their last_opened_at, newest first.
    pub async fn recent(&self, limit: u32) -> Result<Vec<(DocMeta, Timestamp)>, StoreError> {
        let limit = if limit == 0 { DEFAULT_RECENT } else { limit };
        self.store
            .read(move |conn| {
                let mut stmt = conn
                    .prepare_cached(&format!(
                        "SELECT {DOC_COLS}, last_opened_at FROM documents WHERE last_opened_at IS NOT NULL
                         ORDER BY last_opened_at DESC, seq DESC LIMIT ?1"
                    ))
                    .db()?;
                let rows = stmt
                    .query_map([limit], |r| Ok((doc_row(r)?, get_ts(r, 5)?)))
                    .db()?;
                rows.collect::<rusqlite::Result<_>>().db()
            })
            .await
    }

    /// Clears last_opened_at (removes the document from Recent files).
    pub async fn forget_recent(&self, doc: DocId) -> Result<(), StoreError> {
        self.store
            .write("docs.forget_recent", move |tx| {
                tx.execute(
                    "UPDATE documents SET last_opened_at = NULL WHERE id = ?1",
                    [doc.blob()],
                )
                .db()?;
                Ok(())
            })
            .await
    }

    /// The text of snapshot `id` of `doc`, if it exists.
    pub async fn snapshot_text(&self, doc: DocId, id: i64) -> Result<Option<String>, StoreError> {
        self.store
            .read(move |conn| {
                conn.prepare_cached(
                    "SELECT content FROM doc_snapshots WHERE id = ?1 AND doc_id = ?2",
                )
                .and_then(|mut s| {
                    s.query_row(params![id, doc.blob()], |r| r.get(0))
                        .optional()
                })
                .db()
            })
            .await
    }

    /// Replaces the document's row in the document full-text index.
    pub async fn index_text(
        &self,
        doc: DocId,
        title: String,
        body: String,
    ) -> Result<(), StoreError> {
        self.store
            .write("docs.index_text", move |tx| {
                let seq: i64 = tx
                    .query_row(
                        "SELECT seq FROM documents WHERE id = ?1",
                        [doc.blob()],
                        |r| r.get(0),
                    )
                    .optional()
                    .db()?
                    .ok_or(StoreError::NotFound)?;
                tx.execute("DELETE FROM doc_fts WHERE rowid = ?1", [seq])
                    .db()?;
                tx.execute(
                    "INSERT INTO doc_fts(rowid, title, body) VALUES (?1, ?2, ?3)",
                    params![seq, title, body],
                )
                .db()?;
                Ok(())
            })
            .await
    }

    /// Stores a snapshot of `body`; returns the snapshot id.
    pub async fn snapshot(
        &self,
        doc: DocId,
        body: String,
        reason: String,
    ) -> Result<i64, StoreError> {
        self.store
            .write("docs.snapshot", move |tx| {
                require_doc(tx, doc)?;
                let words = cb_text::md::counts(&body).words;
                tx.execute(
                    "INSERT INTO doc_snapshots(doc_id, content, reason, words, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![
                        doc.blob(),
                        body,
                        reason,
                        i64::from(words),
                        ts(now())
                    ],
                )
                .db()?;
                Ok(tx.last_insert_rowid())
            })
            .await
    }

    /// The document's snapshots, newest first.
    pub async fn snapshots(&self, doc: DocId) -> Result<Vec<SnapshotMeta>, StoreError> {
        self.store
            .read(move |conn| {
                let mut stmt = conn
                    .prepare_cached(
                        "SELECT id, created_at, reason, words FROM doc_snapshots WHERE doc_id = ?1 ORDER BY id DESC",
                    )
                    .db()?;
                let rows = stmt
                    .query_map([doc.blob()], |r| {
                        Ok(SnapshotMeta {
                            id: r.get(0)?,
                            created_at: get_ts(r, 1)?,
                            reason: r.get(2)?,
                            words: get_u32(r, 3)?,
                        })
                    })
                    .db()?;
                rows.collect::<rusqlite::Result<_>>().db()
            })
            .await
    }

    /// Right after an insert (so the entry is housed before the next save). NoteText rows keep the inserted paragraph.
    ///
    /// Inserting is a user action on the entry: it leaves the Inbox. `NotFound` if the document, entry or resource
    /// does not exist.
    pub async fn record_citation(
        &self,
        doc: DocId,
        payload: InsertPayload,
    ) -> Result<(), StoreError> {
        self.store
            .write("docs.record_citation", move |tx| {
                require_doc(tx, doc)?;
                let (entry, resource) = match payload.target {
                    InsertTarget::Entry(e) => (e, None),
                    InsertTarget::Resource { entry, resource } => (entry, Some(resource)),
                };
                require_entry(tx, entry)?;
                if let Some(r) = resource {
                    require_resource(tx, r)?;
                }
                let kind = payload.format.kind();
                let note = (kind == InsertKind::NoteText).then_some(payload.text.as_str());
                upsert_citation(
                    tx,
                    doc,
                    entry,
                    resource,
                    kind,
                    payload.cite_key.as_deref(),
                    note,
                )?;
                mark_reviewed(tx, entry, now())
            })
            .await
    }

    /// On every save. cb-core computes `present` from the saved text: every `[@key]` (cb_text::md::cite_keys, resolved
    /// with resolve_cite_key), every `cb://entry/<id>` link (md::entry_links), and every existing note_text row whose
    /// stored paragraph still aligns with the text (cb_faithful::align_verbatim similarity >= 0.8). Rows not present are
    /// deleted; present keys and links without a row are added (a hand-typed key houses its entry too).
    ///
    /// Quote and citation rows both match a `[@key]`. References to entries or resources that no longer exist are
    /// skipped. `NotFound` if the document does not exist.
    pub async fn reconcile_citations(
        &self,
        doc: DocId,
        present: Vec<CitationRef>,
    ) -> Result<(), StoreError> {
        self.store
            .write("docs.reconcile_citations", move |tx| {
                reconcile_tx(tx, doc, &present)
            })
            .await
    }

    /// Every use recorded for `doc`, with the stored paragraph of the note_text rows.
    pub async fn uses(&self, doc: DocId) -> Result<Vec<(CitationRef, Option<String>)>, StoreError> {
        self.store
            .read(move |conn| {
                let mut stmt = conn
                    .prepare_cached(
                        "SELECT entry_id, resource_id, insert_kind, cite_key, note_text FROM doc_citations
                         WHERE doc_id = ?1 ORDER BY id",
                    )
                    .db()?;
                let rows = stmt
                    .query_map([doc.blob()], |r| {
                        let (entry, resource) = (get_id(r, 0)?, get_opt_id(r, 1)?);
                        Ok((CitationRef { entry, resource, kind: get_enum(r, 2)?, cite_key: r.get(3)? }, r.get(4)?))
                    })
                    .db()?;
                rows.collect::<rusqlite::Result<_>>().db()
            })
            .await
    }

    /// (entry, stored paragraph) of every note_text row of `doc`: the input to the alignment above.
    pub async fn note_texts(&self, doc: DocId) -> Result<Vec<(EntryId, String)>, StoreError> {
        self.store
            .read(move |conn| {
                let mut stmt = conn
                    .prepare_cached(
                        "SELECT entry_id, note_text FROM doc_citations
                         WHERE doc_id = ?1 AND insert_kind = 'note_text' AND note_text IS NOT NULL ORDER BY id",
                    )
                    .db()?;
                let rows = stmt
                    .query_map([doc.blob()], |r| Ok((get_id::<EntryId>(r, 0)?, r.get::<_, String>(1)?)))
                    .db()?;
                rows.collect::<rusqlite::Result<_>>().db()
            })
            .await
    }
}

fn require_resource(conn: &Connection, r: ResourceId) -> Result<(), StoreError> {
    let ok: bool = conn
        .prepare_cached("SELECT EXISTS(SELECT 1 FROM resources WHERE id = ?1)")
        .and_then(|mut s| s.query_row([r.blob()], |row| row.get(0)))
        .db()?;
    if ok {
        Ok(())
    } else {
        Err(StoreError::NotFound)
    }
}

fn upsert_citation(
    conn: &Connection,
    doc: DocId,
    entry: EntryId,
    resource: Option<ResourceId>,
    kind: InsertKind,
    cite_key: Option<&str>,
    note: Option<&str>,
) -> Result<(), StoreError> {
    let kind_s = enum_str(&kind)?;
    let existing: Option<i64> = conn
        .prepare_cached(
            "SELECT id FROM doc_citations WHERE doc_id = ?1 AND entry_id = ?2 AND resource_id IS ?3 AND insert_kind = ?4",
        )
        .and_then(|mut s| {
            s.query_row(params![doc.blob(), entry.blob(), resource.map(IdBlob::blob), kind_s], |r| r.get(0))
                .optional()
        })
        .db()?;
    let at = ts(now());
    match existing {
        Some(id) => {
            conn.execute(
                "UPDATE doc_citations SET cite_key = COALESCE(?2, cite_key), note_text = COALESCE(?3, note_text),
                   inserted_at = ?4 WHERE id = ?1",
                params![id, cite_key, note, at],
            )
            .db()?;
        }
        None => {
            conn.execute(
                "INSERT INTO doc_citations(doc_id, entry_id, resource_id, insert_kind, cite_key, note_text, inserted_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![doc.blob(), entry.blob(), resource.map(IdBlob::blob), kind_s, cite_key, note, at],
            )
            .db()?;
        }
    }
    Ok(())
}

fn reconcile_tx(conn: &Connection, doc: DocId, present: &[CitationRef]) -> Result<(), StoreError> {
    require_doc(conn, doc)?;
    let rows: Vec<(i64, EntryId, Option<ResourceId>, InsertKind)> = {
        let mut stmt = conn
            .prepare_cached("SELECT id, entry_id, resource_id, insert_kind FROM doc_citations WHERE doc_id = ?1")
            .db()?;
        let rows = stmt
            .query_map([doc.blob()], |r| {
                Ok((r.get(0)?, get_id(r, 1)?, get_opt_id(r, 2)?, get_enum(r, 3)?))
            })
            .db()?;
        rows.collect::<rusqlite::Result<_>>().db()?
    };
    let wanted: HashSet<(EntryId, Option<ResourceId>, u8)> = present
        .iter()
        .map(|c| (c.entry, c.resource, class(c.kind)))
        .collect();
    let mut have: HashSet<(EntryId, Option<ResourceId>, u8)> = HashSet::new();
    for (id, entry, resource, kind) in rows {
        let key = (entry, resource, class(kind));
        if wanted.contains(&key) {
            have.insert(key);
        } else {
            conn.execute("DELETE FROM doc_citations WHERE id = ?1", [id])
                .db()?;
        }
    }
    let at = now();
    let mut added: HashSet<(EntryId, Option<ResourceId>, u8)> = HashSet::new();
    for c in present {
        let key = (c.entry, c.resource, class(c.kind));
        if have.contains(&key) || !added.insert(key) {
            continue;
        }
        if super::shared::entry_seq(conn, c.entry)?.is_none() {
            continue;
        }
        if let Some(r) = c.resource
            && require_resource(conn, r).is_err()
        {
            continue;
        }
        upsert_citation(
            conn,
            doc,
            c.entry,
            c.resource,
            c.kind,
            c.cite_key.as_deref(),
            None,
        )?;
        mark_reviewed(conn, c.entry, at)?;
    }
    Ok(())
}

fn is_sep(c: char) -> bool {
    matches!(c, '\\' | '/')
}

/// Two path characters are the same for Windows: equal ignoring case, or both folder separators.
fn same_path_char(a: char, b: char) -> bool {
    a == b || (is_sep(a) && is_sep(b)) || a.to_lowercase().eq(b.to_lowercase())
}

/// The rest of `path` after `prefix` when `path` starts with it (compared with [`same_path_char`]), else `None`.
fn strip_path_prefix<'p>(path: &'p str, prefix: &str) -> Option<&'p str> {
    let mut rest = path.char_indices();
    for pc in prefix.chars() {
        let (_, c) = rest.next()?;
        if !same_path_char(c, pc) {
            return None;
        }
    }
    Some(rest.next().map_or("", |(i, _)| &path[i..]))
}

/// The comparison key of a path (`documents.path_key`): casefolded, with `/` as `\` (Windows file names).
pub(crate) fn path_key(p: &str) -> String {
    fold(p).replace('/', "\\")
}

/// The path a moved document gets, or `None` when `path` is neither `from` nor inside the folder `from`. Case and
/// the kind of separator do not matter; the part of `path` below `from` keeps its spelling.
pub(super) fn moved_path(path: &str, from: &str, to: &str) -> Option<String> {
    let from_trim = from.trim_end_matches(is_sep);
    if from_trim.is_empty() {
        return None;
    }
    match strip_path_prefix(path, from_trim)? {
        "" => Some(to.to_owned()),
        rest if rest.starts_with(is_sep) => Some(format!("{}{rest}", to.trim_end_matches(is_sep))),
        _ => None,
    }
}

fn move_path_tx(
    conn: &Connection,
    from: &str,
    to: &str,
) -> Result<Vec<(DocId, PathBuf, PathBuf)>, StoreError> {
    let all: Vec<(DocId, String)> = {
        let mut stmt = conn
            .prepare_cached("SELECT id, path FROM documents ORDER BY seq")
            .db()?;
        let rows = stmt
            .query_map([], |r| Ok((get_id(r, 0)?, r.get(1)?)))
            .db()?;
        rows.collect::<rusqlite::Result<_>>().db()?
    };
    let moves: Vec<(DocId, String, String)> = all
        .iter()
        .filter_map(|(id, p)| moved_path(p, from, to).map(|n| (*id, p.clone(), n)))
        .collect();
    if moves.is_empty() {
        return Ok(Vec::new());
    }
    let moving: HashSet<DocId> = moves.iter().map(|(id, _, _)| *id).collect();
    let targets: HashMap<String, DocId> =
        moves.iter().map(|(id, _, n)| (path_key(n), *id)).collect();
    // A document that is not moving but sits at a target path is replaced (Save As over it).
    for (id, p) in &all {
        if moving.contains(id) {
            continue;
        }
        if let Some(&by) = targets.get(&path_key(p)) {
            tracing::info!(doc = %id, by = %by, "a moved document replaces another document's row");
            retire_replaced(conn, *id, by)?;
        }
    }
    // Two phases, so swapping or nesting paths never trips the UNIQUE(path) / UNIQUE(path_key) constraints.
    for (id, _, _) in &moves {
        let temp = format!("\u{1}moving:{id}");
        conn.execute(
            "UPDATE documents SET path = ?2, path_key = ?2 WHERE id = ?1",
            params![id.blob(), temp],
        )
        .db()?;
    }
    let at = ts(now());
    for (id, _, new) in &moves {
        conn.execute(
            "UPDATE documents SET path = ?2, path_key = ?3, updated_at = ?4 WHERE id = ?1",
            params![id.blob(), new, path_key(new), at],
        )
        .db()?;
    }
    Ok(moves
        .into_iter()
        .map(|(id, old, new)| (id, PathBuf::from(old), PathBuf::from(new)))
        .collect())
}

/// Removes document `gone`, replaced by document `by` (Save As over it): its snapshots and what was put aside with it move
/// to `by`, its folio becomes a manual collection, and the row goes with its citations (cascade) and its full-text row (trigger
/// `doc_fts_documents_ad`).
fn retire_replaced(conn: &Connection, gone: DocId, by: DocId) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE doc_snapshots SET doc_id = ?2 WHERE doc_id = ?1",
        params![gone.blob(), by.blob()],
    )
    .db()?;
    conn.execute("UPDATE cuttings SET doc_id = ?2 WHERE doc_id = ?1", params![gone.blob(), by.blob()])
        .db()?;
    conn.execute("UPDATE beside SET doc_id = ?2 WHERE doc_id = ?1", params![gone.blob(), by.blob()])
        .db()?;
    conn.execute("UPDATE OR IGNORE course_essays SET doc_id = ?2 WHERE doc_id = ?1", params![gone.blob(), by.blob()])
        .db()?;
    conn.execute(
        "UPDATE collections SET kind = 'manual', doc_id = NULL WHERE kind = 'folio' AND doc_id = ?1",
        [gone.blob()],
    )
    .db()?;
    conn.execute("DELETE FROM documents WHERE id = ?1", [gone.blob()])
        .db()?;
    Ok(())
}

/// Folds row `gone` into row `keep`, both recorded for the same file (found by the migration that introduced
/// `path_key`): citations, snapshots, the folio and the last-opened time move to `keep`, then `gone` is removed.
fn merge_same_file(conn: &Connection, keep: DocId, gone: DocId) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE OR IGNORE doc_citations SET doc_id = ?1 WHERE doc_id = ?2",
        params![keep.blob(), gone.blob()],
    )
    .db()?;
    // What is left are uses `keep` already records.
    conn.execute("DELETE FROM doc_citations WHERE doc_id = ?1", [gone.blob()])
        .db()?;
    conn.execute(
        "UPDATE doc_snapshots SET doc_id = ?1 WHERE doc_id = ?2",
        params![keep.blob(), gone.blob()],
    )
    .db()?;
    conn.execute(
        "UPDATE documents SET
           last_opened_at = (SELECT max(last_opened_at) FROM documents WHERE id IN (?1, ?2)),
           updated_at = (SELECT max(updated_at) FROM documents WHERE id IN (?1, ?2))
         WHERE id = ?1",
        params![keep.blob(), gone.blob()],
    )
    .db()?;
    let keep_has_folio: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM collections WHERE kind = 'folio' AND doc_id = ?1)",
            [keep.blob()],
            |r| r.get(0),
        )
        .db()?;
    let folio_sql = if keep_has_folio {
        "UPDATE collections SET kind = 'manual', doc_id = NULL WHERE kind = 'folio' AND doc_id = ?2"
    } else {
        "UPDATE collections SET doc_id = ?1 WHERE kind = 'folio' AND doc_id = ?2"
    };
    conn.execute(folio_sql, params![keep.blob(), gone.blob()])
        .db()?;
    conn.execute("DELETE FROM documents WHERE id = ?1", [gone.blob()])
        .db()?;
    Ok(())
}

/// Migration 3 post-step: fills `documents.path_key`, merges rows that are the same file (the oldest row keeps its
/// DocId), then creates the UNIQUE index on the key.
pub(crate) fn backfill_path_keys(conn: &Connection) -> Result<(), StoreError> {
    let rows: Vec<(DocId, String)> = {
        let mut stmt = conn
            .prepare("SELECT id, path FROM documents ORDER BY seq")
            .db()?;
        let rows = stmt
            .query_map([], |r| Ok((get_id(r, 0)?, r.get(1)?)))
            .db()?;
        rows.collect::<rusqlite::Result<_>>().db()?
    };
    let mut first: HashMap<String, DocId> = HashMap::new();
    for (id, path) in rows {
        let key = path_key(&path);
        if let Some(&keep) = first.get(&key) {
            tracing::info!(doc = %id, keep = %keep, "merging two rows recorded for the same document file");
            merge_same_file(conn, keep, id)?;
        } else {
            conn.execute(
                "UPDATE documents SET path_key = ?2 WHERE id = ?1",
                params![id.blob(), key],
            )
            .db()?;
            first.insert(key, id);
        }
    }
    conn.execute_batch("CREATE UNIQUE INDEX documents_path_key ON documents(path_key);")
        .db()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moved_paths() {
        assert_eq!(
            moved_path(r"C:\a\b.md", r"C:\a\b.md", r"C:\c.md").as_deref(),
            Some(r"C:\c.md")
        );
        assert_eq!(
            moved_path(r"c:\A\B.md", r"C:\a\b.md", r"C:\c.md").as_deref(),
            Some(r"C:\c.md")
        );
        assert_eq!(
            moved_path(r"C:\lib\x\y.md", r"C:\lib\x", r"C:\lib\z").as_deref(),
            Some(r"C:\lib\z\y.md")
        );
        assert_eq!(
            moved_path(r"C:\lib\x/y.md", r"C:\lib\x\", r"C:\lib\z").as_deref(),
            Some(r"C:\lib\z/y.md")
        );
        assert_eq!(moved_path(r"C:\lib\xy.md", r"C:\lib\x", r"C:\lib\z"), None);
        assert_eq!(moved_path(r"C:\other.md", r"C:\lib\x", r"C:\lib\z"), None);
        // Separators and case of the request do not matter; the rest keeps its spelling.
        assert_eq!(
            moved_path(
                r"C:\Book\Part 1\Sub\Two.md",
                "c:/book/part 1",
                r"C:\Book\Chapter 1"
            )
            .as_deref(),
            Some(r"C:\Book\Chapter 1\Sub\Two.md")
        );
        assert_eq!(
            moved_path(r"C:\Book\Part 1", "c:/book/part 1/", r"C:\B").as_deref(),
            Some(r"C:\B")
        );
        assert_eq!(
            moved_path(r"C:\ÉTÉ\a.md", r"C:\été", r"C:\x").as_deref(),
            Some(r"C:\x\a.md")
        );
        assert_eq!(moved_path(r"C:\a.md", "", r"C:\x"), None);
        assert_eq!(
            moved_path(r"C:\a", r"C:\a\b", r"C:\x"),
            None,
            "a shorter path is never inside a longer one"
        );
        assert_eq!(path_key(r"C:/Lib/A.md"), path_key(r"c:\lib\a.MD"));
        assert_eq!(stem(r"C:\lib\Essay one.md"), "Essay one");
        assert_eq!(stem("noext"), "noext");
        assert_eq!(stem(".hidden"), ".hidden");
    }

    #[test]
    fn stem_of_path_helper() {
        assert_eq!(stem(&path_str(std::path::Path::new("a/b.txt"))), "b");
    }
}
