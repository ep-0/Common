//! [`Store::add_from`]: adds the notes and dialogues of another copy of the database to this one. What is here already
//! (the same id) is left as it is, so adding the same copy twice changes nothing.
//!
//! The other copy is never opened for writing: [`prepare_import`] makes a checked copy of it first and brings that to
//! this version's schema.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension as _, Transaction, params};

use crate::copy::copy_database;
use crate::db::{Db, now, path_str};
use crate::repo::shared::{allocate_cite_key, cite_key_taken, tag_id};
use crate::{Store, StoreError, StoreOptions};

/// What [`Store::add_from`] added. Lessons come along uncounted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Added {
    /// Notes, trashed ones included.
    pub notes: u64,
    pub dialogues: u64,
}

/// Copies the database at `from` into the empty folder `work` and migrates the copy. Returns it, for
/// [`Store::add_from`]. Blocking; `from` is only read.
pub fn prepare_import(from: &Path, work: &Path) -> Result<PathBuf, StoreError> {
    let copy = work.join("older.sqlite3");
    copy_database(from, &copy)?;
    let store = Store::open(&copy, StoreOptions::default())?;
    futures::executor::block_on(store.close(std::time::Duration::from_secs(30)))?;
    Ok(copy)
}

impl Store {
    /// Adds every note and dialogue of the database at `copy` (from [`prepare_import`]) that is not here yet, in one
    /// transaction: notes with all their versions, rewordings, tags, readings and links, and the collections they
    /// are in. Essays are files and are not part of it.
    pub async fn add_from(&self, copy: PathBuf) -> Result<Added, StoreError> {
        self.write_raw("import.add_from", move |conn| {
            conn.execute("ATTACH DATABASE ?1 AS older", [path_str(&copy)])
                .db()?;
            let added = in_transaction(conn);
            if let Err(e) = conn.execute_batch("DETACH DATABASE older") {
                tracing::warn!(%e, "could not let go of the copy the notes came from");
            }
            added
        })
        .await
    }
}

fn in_transaction(conn: &mut Connection) -> Result<Added, StoreError> {
    let tx = conn.transaction().db()?;
    tx.execute_batch(
        "CREATE TEMP TABLE new_notes AS SELECT id, cite_key, seq FROM older.entries
           WHERE id NOT IN (SELECT id FROM main.entries);
         CREATE TEMP TABLE new_dialogues AS SELECT id FROM older.dialogues
           WHERE id NOT IN (SELECT id FROM main.dialogues);
         CREATE TEMP TABLE new_collections AS SELECT id FROM older.collections
           WHERE kind <> 'folio' AND id NOT IN (SELECT id FROM main.collections);
         CREATE TEMP TABLE same_resource(old BLOB PRIMARY KEY, new BLOB NOT NULL);",
    )
    .db()?;
    let added = Added {
        notes: notes(&tx)?,
        dialogues: dialogues(&tx)?,
    };
    lessons(&tx)?;
    tx.execute_batch(
        "DROP TABLE temp.new_notes; DROP TABLE temp.new_dialogues; DROP TABLE temp.new_collections;
         DROP TABLE temp.same_resource;",
    )
    .db()?;
    tx.commit().db()?;
    Ok(added)
}

fn notes(tx: &Transaction<'_>) -> Result<u64, StoreError> {
    let new: Vec<(Vec<u8>, String)> = rows(tx, "SELECT id, cite_key FROM temp.new_notes ORDER BY seq")?;
    // `journal_seq` belongs to the other copy's journal, and the triggers count what is added below.
    let cols = columns(tx, "entries", &["seq", "journal_seq", "cite_key", "n_sources", "n_used"])?;
    let insert = format!(
        "INSERT INTO main.entries(cite_key, {cols}) SELECT ?2, {cols} FROM older.entries WHERE id = ?1"
    );
    for (id, key) in &new {
        let key = free_key(tx, key)?;
        tx.prepare_cached(&insert)
            .and_then(|mut s| s.execute(params![id, key]))
            .db()?;
    }
    for table in ["entry_originals", "refinements", "analyses", "entry_tag_blocks", "quote_attributions",
        "stage_status", "entry_llm_calls"]
    {
        let cols = columns(tx, table, &[])?;
        run(tx, &format!(
            "INSERT OR IGNORE INTO main.{table}({cols}) SELECT {cols} FROM older.{table}
               WHERE entry_id IN (SELECT id FROM temp.new_notes)"
        ))?;
    }
    let cols = columns(tx, "query_log", &["id"])?;
    run(tx, &format!(
        "INSERT INTO main.query_log({cols}) SELECT {cols} FROM older.query_log
           WHERE entry_id IN (SELECT id FROM temp.new_notes)"
    ))?;
    tags(tx)?;
    readings(tx)?;

    let cols = columns(tx, "entry_links", &[])?;
    run(tx, &format!(
        "INSERT OR IGNORE INTO main.entry_links({cols}) SELECT {cols} FROM older.entry_links
           WHERE (src IN (SELECT id FROM temp.new_notes) OR dst IN (SELECT id FROM temp.new_notes))
             AND src IN (SELECT id FROM main.entries) AND dst IN (SELECT id FROM main.entries)"
    ))?;
    let aliases: Vec<(String, Vec<u8>, String)> = rows(
        tx,
        "SELECT key, entry_id, created_at FROM older.cite_key_aliases
           WHERE entry_id IN (SELECT id FROM temp.new_notes)",
    )?;
    for (key, entry, at) in aliases {
        if !cite_key_taken(tx, &key)? {
            tx.execute(
                "INSERT INTO main.cite_key_aliases(key, entry_id, created_at) VALUES (?1, ?2, ?3)",
                params![key, entry, at],
            )
            .db()?;
        }
    }
    collections(tx)?;
    let cols = columns(tx, "embeddings", &[])?;
    run(tx, &format!("INSERT OR IGNORE INTO main.embeddings({cols}) SELECT {cols} FROM older.embeddings"))?;
    Ok(new.len() as u64)
}

/// Tag numbers differ between the copies; the names are what they share.
fn tags(tx: &Transaction<'_>) -> Result<(), StoreError> {
    let tags: Vec<(Vec<u8>, String, String, Option<f64>)> = {
        let mut stmt = tx
            .prepare(
                "SELECT et.entry_id, t.name, et.prov, et.confidence FROM older.entry_tags et
                   JOIN older.tags t ON t.id = et.tag_id WHERE et.entry_id IN (SELECT id FROM temp.new_notes)",
            )
            .db()?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .db()?
            .collect::<Result<_, _>>()
            .db()?
    };
    for (entry, name, prov, confidence) in tags {
        let tag = tag_id(tx, &name, now())?;
        tx.execute(
            "INSERT OR IGNORE INTO main.entry_tags(entry_id, tag_id, prov, confidence) VALUES (?1, ?2, ?3, ?4)",
            params![entry, tag, prov, confidence],
        )
        .db()?;
    }
    Ok(())
}

/// The notes' readings. A source both copies know (by its id, or by what it is) stays the one that is here.
fn readings(tx: &Transaction<'_>) -> Result<(), StoreError> {
    let sources: Vec<(Vec<u8>, String, Option<String>)> = rows(
        tx,
        "SELECT id, dedupe_key, cite_key FROM older.resources WHERE id IN (SELECT resource_id FROM older.entry_resources
           WHERE entry_id IN (SELECT id FROM temp.new_notes)) OR id IN (SELECT resource_id FROM older.reading_list)",
    )?;
    let cols = columns(tx, "resources", &["cite_key"])?;
    let insert = format!("INSERT INTO main.resources(cite_key, {cols}) SELECT ?2, {cols} FROM older.resources WHERE id = ?1");
    for (id, dedupe, key) in sources {
        let here: Option<Vec<u8>> = tx
            .query_row(
                "SELECT id FROM main.resources WHERE id = ?1 OR dedupe_key = ?2 ORDER BY id = ?1 DESC LIMIT 1",
                params![id, dedupe],
                |r| r.get(0),
            )
            .optional()
            .db()?;
        let here = match here {
            Some(here) => here,
            None => {
                let key = key.map(|k| free_key(tx, &k)).transpose()?;
                tx.execute(&insert, params![id, key]).db()?;
                id.clone()
            }
        };
        tx.execute("INSERT INTO temp.same_resource(old, new) VALUES (?1, ?2)", params![id, here])
            .db()?;
    }
    for (table, only) in [("resource_hits", ""), ("entry_resources", "WHERE o.entry_id IN (SELECT id FROM temp.new_notes)")] {
        let cols = columns(tx, table, &["resource_id"])?;
        run(tx, &format!(
            "INSERT OR IGNORE INTO main.{table}(resource_id, {cols})
               SELECT m.new, {} FROM older.{table} o JOIN temp.same_resource m ON m.old = o.resource_id {only}",
            cols.split(", ").map(|c| format!("o.{c}")).collect::<Vec<_>>().join(", ")
        ))?;
    }
    // What to read: a reading that is on the list here as well stays as it is here.
    run(tx, "INSERT OR IGNORE INTO main.reading_list(resource_id, from_entry, added_at, read_at)
               SELECT m.new, (SELECT e.id FROM main.entries e WHERE e.id = o.from_entry), o.added_at, o.read_at
                 FROM older.reading_list o JOIN temp.same_resource m ON m.old = o.resource_id")
}

/// Collections made by hand or by a search; an essay's own collection stays with the essay.
fn collections(tx: &Transaction<'_>) -> Result<(), StoreError> {
    let cols = columns(tx, "collections", &["doc_id"])?;
    run(tx, &format!(
        "INSERT INTO main.collections({cols}) SELECT {cols} FROM older.collections
           WHERE id IN (SELECT id FROM temp.new_collections)"
    ))?;
    let cols = columns(tx, "collection_entries", &[])?;
    run(tx, &format!(
        "INSERT OR IGNORE INTO main.collection_entries({cols}) SELECT {cols} FROM older.collection_entries
           WHERE (collection_id IN (SELECT id FROM temp.new_collections) OR entry_id IN (SELECT id FROM temp.new_notes))
             AND collection_id IN (SELECT id FROM main.collections) AND entry_id IN (SELECT id FROM main.entries)"
    ))
}

fn dialogues(tx: &Transaction<'_>) -> Result<u64, StoreError> {
    let cols = columns(tx, "dialogues", &["seq", "seed_entry"])?;
    let added = tx.execute(
        &format!(
            "INSERT INTO main.dialogues(seed_entry, {cols})
               SELECT (SELECT e.id FROM main.entries e WHERE e.id = seed_entry), {cols} FROM older.dialogues
                 WHERE id IN (SELECT id FROM temp.new_dialogues) ORDER BY seq"
        ),
        [],
    )
    .db()?;
    // A reply that was being written when the copy was made will not go on.
    let cols = columns(tx, "dialogue_turns", &["seq", "status"])?;
    run(tx, &format!(
        "INSERT INTO main.dialogue_turns(status, {cols})
           SELECT CASE status WHEN 'streaming' THEN 'partial' ELSE status END, {cols} FROM older.dialogue_turns
             WHERE dialogue_id IN (SELECT id FROM temp.new_dialogues) ORDER BY seq"
    ))?;
    Ok(added as u64)
}

/// The lessons that are not here yet. Where both copies have lessons for the same book, the ones here stay, and what was
/// made from the others belongs to these from now on.
fn lessons(tx: &Transaction<'_>) -> Result<(), StoreError> {
    let same: Vec<(Vec<u8>, Vec<u8>)> = rows(
        tx,
        "SELECT o.id, m.id FROM older.courses o JOIN main.courses m ON m.key = o.key AND m.deleted_at IS NULL
           WHERE o.id NOT IN (SELECT id FROM main.courses)",
    )?;
    let cols = columns(tx, "courses", &["seq"])?;
    run(tx, &format!(
        "INSERT OR IGNORE INTO main.courses({cols}) SELECT {cols} FROM older.courses
           WHERE id NOT IN (SELECT id FROM main.courses)
             AND key NOT IN (SELECT key FROM main.courses WHERE deleted_at IS NULL) ORDER BY seq"
    ))?;
    for (theirs, ours) in same {
        let name = |id: Vec<u8>| {
            let id = uuid::Uuid::from_slice(&id).map_err(|e| StoreError::Internal(e.to_string()))?;
            Ok::<_, StoreError>(id.to_string())
        };
        let (theirs, ours) = (name(theirs)?, name(ours)?);
        for (table, column, new) in [("entries", "origin", "new_notes"), ("dialogues", "seed", "new_dialogues")] {
            let sql = format!(
                "UPDATE main.{table} SET {column} = replace({column}, ?1, ?2)
                   WHERE id IN (SELECT id FROM temp.{new}) AND instr({column}, ?1) > 0"
            );
            tx.execute(&sql, params![theirs, ours]).db()?;
        }
    }
    Ok(())
}

/// `key`, or a numbered one if a note or source here has it.
fn free_key(tx: &Transaction<'_>, key: &str) -> Result<String, StoreError> {
    if cite_key_taken(tx, key)? { allocate_cite_key(tx, key) } else { Ok(key.to_owned()) }
}

/// The columns of `table` that both copies have, without `skip`, as a list for SQL.
fn columns(tx: &Transaction<'_>, table: &str, skip: &[&str]) -> Result<String, StoreError> {
    let mut stmt = tx
        .prepare(
            "SELECT name FROM pragma_table_info(?1, 'main')
               WHERE name IN (SELECT name FROM pragma_table_info(?1, 'older')) ORDER BY cid",
        )
        .db()?;
    let names = stmt
        .query_map([table], |r| r.get::<_, String>(0))
        .db()?
        .collect::<Result<Vec<_>, _>>()
        .db()?;
    let names: Vec<String> = names.into_iter().filter(|n| !skip.contains(&n.as_str())).collect();
    if names.is_empty() {
        return Err(StoreError::Internal(format!("the copy has no table {table}")));
    }
    Ok(names.join(", "))
}

fn run(tx: &Transaction<'_>, sql: &str) -> Result<(), StoreError> {
    tx.execute(sql, []).db().map(|_| ())
}

fn rows<T: for<'a> TryFrom<&'a rusqlite::Row<'a>, Error = rusqlite::Error>>(
    tx: &Transaction<'_>,
    sql: &str,
) -> Result<Vec<T>, StoreError> {
    let mut stmt = tx.prepare(sql).db()?;
    stmt.query_map([], |r| T::try_from(r))
        .db()?
        .collect::<Result<_, _>>()
        .db()
}
