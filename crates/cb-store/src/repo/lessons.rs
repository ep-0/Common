//! `Lessons`: the lesson files that were added, where the person is in them, and what was made from them.
//!
//! A note says in its origin where it is from and a dialogue in its seed, so both can be stored whatever became of the
//! lessons. Those are read here in Rust: an old row with something else in it is passed over and never empties a page.

use std::collections::HashMap;
use std::path::PathBuf;

use cb_types::{CourseId, DialogueId, DocId, EntryId, EntryOrigin, LessonDone, LessonPlace, Seed, Timestamp, WorkRef};
use rusqlite::{Connection, OptionalExtension, params};

use super::docs::{require_doc, stem};
use crate::db::{Db, IdBlob, from_json, get_id, get_opt_ts, get_ts, now, to_json, ts};
use crate::{Store, StoreError};

/// The lessons; obtained from [`Store::lessons`].
#[derive(Clone, Copy, Debug)]
pub struct Lessons<'a> {
    pub(crate) store: &'a Store,
}

/// The lessons for one book, without the file itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CourseRow {
    pub id: CourseId,
    pub key: String,
    /// The chapter and the idea the person was at.
    pub at: Option<(String, Option<String>)>,
    /// The lessons from before the last update are there.
    pub has_before: bool,
    /// Changes whenever `source` does.
    pub updated_at: Timestamp,
    pub deleted_at: Option<Timestamp>,
}

/// Something that was made from a chapter or an idea, as it was stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredWork {
    pub what: WorkRef,
    /// Where it was made, as the lessons were then.
    pub place: LessonPlace,
    pub title: String,
    pub created_at: Timestamp,
    /// An essay's file.
    pub path: Option<PathBuf>,
    /// Whether the person has said anything in a dialogue; true for everything else.
    pub said: bool,
}

const COLS: &str = "id, key, at_chapter, at_idea, source_before IS NOT NULL, updated_at, deleted_at";

fn course_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<CourseRow> {
    let idea: Option<String> = r.get(3)?;
    Ok(CourseRow {
        id: get_id(r, 0)?,
        key: r.get(1)?,
        at: r.get::<_, Option<String>>(2)?.map(|chapter| (chapter, idea)),
        has_before: r.get(4)?,
        updated_at: get_ts(r, 5)?,
        deleted_at: get_opt_ts(r, 6)?,
    })
}

fn row_of(conn: &Connection, id: CourseId) -> Result<Option<CourseRow>, StoreError> {
    conn.prepare_cached(&format!("SELECT {COLS} FROM courses WHERE id = ?1"))
        .and_then(|mut s| s.query_row([id.blob()], course_row).optional())
        .db()
}

/// The lessons that are not in the trash and have this key.
fn live_with_key(conn: &Connection, key: &str) -> Result<Option<CourseId>, StoreError> {
    conn.prepare_cached("SELECT id FROM courses WHERE key = ?1 AND deleted_at IS NULL")
        .and_then(|mut s| s.query_row([key], |r| get_id(r, 0)).optional())
        .db()
}

/// Whether other lessons than `id` have `key`.
fn taken(conn: &Connection, key: &str, id: CourseId) -> Result<bool, StoreError> {
    Ok(live_with_key(conn, key)?.is_some_and(|other| other != id))
}

impl Lessons<'_> {
    /// The lessons that are not in the trash, the last opened first.
    pub async fn all(&self) -> Result<Vec<CourseRow>, StoreError> {
        self.list("deleted_at IS NULL ORDER BY ifnull(opened_at, added_at) DESC, seq DESC").await
    }

    /// The ones in the trash, the last deleted first.
    pub async fn trashed(&self) -> Result<Vec<CourseRow>, StoreError> {
        self.list("deleted_at IS NOT NULL ORDER BY deleted_at DESC, seq DESC").await
    }

    async fn list(&self, which: &'static str) -> Result<Vec<CourseRow>, StoreError> {
        self.store
            .read(move |conn| {
                conn.prepare_cached(&format!("SELECT {COLS} FROM courses WHERE {which}"))
                    .and_then(|mut s| s.query_map([], course_row)?.collect())
                    .db()
            })
            .await
    }

    /// One of them, also from the trash.
    pub async fn get(&self, id: CourseId) -> Result<Option<CourseRow>, StoreError> {
        self.store.read(move |conn| row_of(conn, id)).await
    }

    /// The lesson file with the row it belongs to.
    pub async fn source(&self, id: CourseId) -> Result<Option<(CourseRow, String)>, StoreError> {
        self.store
            .read(move |conn| {
                let source = |r: &rusqlite::Row<'_>| Ok((course_row(r)?, r.get(7)?));
                conn.prepare_cached(&format!("SELECT {COLS}, source FROM courses WHERE id = ?1"))
                    .and_then(|mut s| s.query_row([id.blob()], source).optional())
                    .db()
            })
            .await
    }

    /// The lesson file from before the last update.
    pub async fn source_before(&self, id: CourseId) -> Result<Option<String>, StoreError> {
        self.store
            .read(move |conn| {
                conn.prepare_cached("SELECT source_before FROM courses WHERE id = ?1")
                    .and_then(|mut s| s.query_row([id.blob()], |r| r.get(0)).optional())
                    .db()
                    .map(Option::flatten)
            })
            .await
    }

    /// The lessons that are there under this key, not counting the trash.
    pub async fn with_key(&self, key: String) -> Result<Option<CourseId>, StoreError> {
        self.store.read(move |conn| live_with_key(conn, &key)).await
    }

    /// Adds lessons. `false`, and nothing done, if there are some with this key.
    pub async fn add(&self, id: CourseId, key: String, source: String) -> Result<bool, StoreError> {
        self.store
            .write("lessons.add", move |tx| {
                if live_with_key(tx, &key)?.is_some() {
                    return Ok(false);
                }
                tx.execute(
                    "INSERT INTO courses(id, key, source, added_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?4)",
                    params![id.blob(), key, source, ts(now())],
                )
                .db()?;
                Ok(true)
            })
            .await
    }

    /// Puts `source` in place of what is there, which is kept as the one before. `at` is where the person is in the new
    /// lessons, and `renamed` the chapters that have another id there: old, new. What is done in them stays done. `false`,
    /// and nothing done, if other lessons have this key.
    pub async fn replace(
        &self,
        id: CourseId,
        key: String,
        source: String,
        at: Option<(String, Option<String>)>,
        renamed: Vec<(String, String)>,
    ) -> Result<bool, StoreError> {
        self.store
            .write("lessons.replace", move |tx| {
                if row_of(tx, id)?.is_none() {
                    return Err(StoreError::NotFound);
                }
                if taken(tx, &key, id)? {
                    return Ok(false);
                }
                let (chapter, idea) = at.map_or((None, None), |(c, i)| (Some(c), i));
                tx.execute(
                    "UPDATE courses SET source_before = source, source = ?3, key = ?2, at_chapter = ?4, at_idea = ?5,
                       updated_at = ?6 WHERE id = ?1",
                    params![id.blob(), key, source, chapter, idea, ts(now())],
                )
                .db()?;
                if !renamed.is_empty() {
                    let mut all: Vec<LessonDone> = Vec::new();
                    for mut done in marked(tx, id)? {
                        if let Some((_, now)) = renamed.iter().find(|(was, _)| *was == done.chapter) {
                            done.chapter.clone_from(now);
                        }
                        if !all.contains(&done) {
                            all.push(done);
                        }
                    }
                    keep_marked(tx, id, &all)?;
                }
                Ok(true)
            })
            .await
    }

    /// Where the person is.
    pub async fn leave_off(&self, id: CourseId, chapter: String, idea: Option<String>) -> Result<(), StoreError> {
        self.store
            .write("lessons.leave_off", move |tx| {
                let n = tx
                    .execute(
                        "UPDATE courses SET at_chapter = ?2, at_idea = ?3, opened_at = ?4 WHERE id = ?1",
                        params![id.blob(), chapter, idea, ts(now())],
                    )
                    .db()?;
                if n == 0 { Err(StoreError::NotFound) } else { Ok(()) }
            })
            .await
    }

    /// Puts the lessons in the trash. Nothing that was made from them is touched.
    pub async fn trash(&self, id: CourseId) -> Result<(), StoreError> {
        self.store
            .write("lessons.trash", move |tx| {
                let sql = "UPDATE courses SET deleted_at = ifnull(deleted_at, ?2) WHERE id = ?1";
                let n = tx.execute(sql, params![id.blob(), ts(now())]).db()?;
                if n == 0 { Err(StoreError::NotFound) } else { Ok(()) }
            })
            .await
    }

    /// Takes lessons out of the trash. `false`, and nothing done, if lessons with their key were added since.
    pub async fn restore(&self, id: CourseId) -> Result<bool, StoreError> {
        self.store
            .write("lessons.restore", move |tx| {
                let row = row_of(tx, id)?.ok_or(StoreError::NotFound)?;
                if taken(tx, &row.key, id)? {
                    return Ok(false);
                }
                tx.execute("UPDATE courses SET deleted_at = NULL WHERE id = ?1", [id.blob()]).db()?;
                Ok(true)
            })
            .await
    }

    /// Deletes these for good, if they are in the trash. Returns the ones that are gone.
    pub async fn purge(&self, ids: Vec<CourseId>) -> Result<Vec<CourseId>, StoreError> {
        self.store
            .write("lessons.purge", move |tx| {
                let mut gone = Vec::new();
                for id in ids {
                    let sql = "DELETE FROM courses WHERE id = ?1 AND deleted_at IS NOT NULL";
                    if tx.execute(sql, [id.blob()]).db()? > 0 {
                        tx.execute("DELETE FROM app_meta WHERE key = ?1", [done_key(id)]).db()?;
                        gone.push(id);
                    }
                }
                Ok(gone)
            })
            .await
    }

    /// Notes that the essay was begun at `place`.
    pub async fn add_essay(&self, doc: DocId, place: LessonPlace) -> Result<(), StoreError> {
        self.store
            .write("lessons.add_essay", move |tx| {
                require_doc(tx, doc)?;
                tx.execute(
                    "INSERT OR REPLACE INTO course_essays(doc_id, course_id, place) VALUES (?1, ?2, ?3)",
                    params![doc.blob(), place.at.course.blob(), to_json(&place)?],
                )
                .db()?;
                Ok(())
            })
            .await
    }

    /// The steps of these lessons that the person marked as done.
    pub async fn done(&self, course: CourseId) -> Result<Vec<LessonDone>, StoreError> {
        let kept = self.store.meta().get(done_key(course)).await?;
        Ok(kept.and_then(|json| from_json(&json).ok()).unwrap_or_default())
    }

    /// Marks a step as done, or no longer. `false` if it was so already.
    pub async fn mark(&self, course: CourseId, what: LessonDone, done: bool) -> Result<bool, StoreError> {
        self.store
            .write("lessons.mark", move |tx| {
                if row_of(tx, course)?.is_none() {
                    return Err(StoreError::NotFound);
                }
                let mut all = marked(tx, course)?;
                if all.contains(&what) == done {
                    return Ok(false);
                }
                if done {
                    all.push(what);
                } else {
                    all.retain(|d| *d != what);
                }
                keep_marked(tx, course, &all)?;
                Ok(true)
            })
            .await
    }

    /// Remembers that `doc` holds the notes on a chapter, and the text it was given to begin with.
    pub async fn keep_sheet(&self, doc: DocId, text: String) -> Result<(), StoreError> {
        self.store.meta().set(sheet_key(doc), text).await
    }

    /// The text that notes on a chapter were given to begin with. `None` for every other essay.
    pub async fn sheet(&self, doc: DocId) -> Result<Option<String>, StoreError> {
        self.store.meta().get(sheet_key(doc)).await
    }

    /// Sets these notes aside for an essay by itself, and remembers which, so that they can be told from the ones the
    /// person set aside.
    pub async fn set_aside(&self, doc: DocId, notes: Vec<EntryId>) -> Result<(), StoreError> {
        // Written down first: otherwise a blank essay would stay for notes nobody set aside.
        self.store.meta().set(aside_key(doc), to_json(&notes)?).await?;
        let folio = self.store.collections().folio_for_doc(doc).await?;
        for note in notes {
            self.store.collections().add(folio, note).await?;
        }
        Ok(())
    }

    /// The notes that were set aside for an essay by themselves.
    pub async fn set_aside_for(&self, doc: DocId) -> Result<Vec<EntryId>, StoreError> {
        let kept = self.store.meta().get(aside_key(doc)).await?;
        Ok(kept.and_then(|json| from_json(&json).ok()).unwrap_or_default())
    }

    /// Everything that was made from these lessons, the last made first. Notes and dialogues in the trash are left out;
    /// whether an essay is there only its file says.
    pub async fn made_from(&self, course: CourseId) -> Result<Vec<StoredWork>, StoreError> {
        self.store.read(move |conn| made_from(conn, course)).await
    }

    /// Where something was made.
    pub async fn place_of(&self, what: WorkRef) -> Result<Option<LessonPlace>, StoreError> {
        self.store
            .read(move |conn| match what {
                WorkRef::Note(id) => {
                    let origin: Option<String> = conn
                        .prepare_cached("SELECT origin FROM entries WHERE id = ?1")
                        .and_then(|mut s| s.query_row([id.blob()], |r| r.get(0)).optional())
                        .db()?;
                    match origin.and_then(|o| from_json(&o).ok()) {
                        Some(EntryOrigin::Lesson { place }) => Ok(Some(place)),
                        // Kept from a dialogue about an idea.
                        Some(EntryOrigin::Dialogue { dialogue, .. }) => seed_place(conn, dialogue),
                        _ => Ok(None),
                    }
                }
                WorkRef::Dialogue(id) => seed_place(conn, id),
                WorkRef::Essay(id) => {
                    let place: Option<String> = conn
                        .prepare_cached("SELECT place FROM course_essays WHERE doc_id = ?1")
                        .and_then(|mut s| s.query_row([id.blob()], |r| r.get(0)).optional())
                        .db()?;
                    Ok(place.and_then(|p| from_json(&p).ok()))
                }
            })
            .await
    }
}

fn aside_key(doc: DocId) -> String {
    format!("lessons.aside.{doc}")
}

fn sheet_key(doc: DocId) -> String {
    format!("lessons.sheet.{doc}")
}

fn done_key(course: CourseId) -> String {
    format!("lessons.done.{course}")
}

/// The steps that are marked as done, inside a change of them.
fn marked(conn: &Connection, course: CourseId) -> Result<Vec<LessonDone>, StoreError> {
    let kept: Option<String> = conn
        .prepare_cached("SELECT value FROM app_meta WHERE key = ?1")
        .and_then(|mut s| s.query_row([done_key(course)], |r| r.get(0)).optional())
        .db()?;
    Ok(kept.and_then(|json| from_json(&json).ok()).unwrap_or_default())
}

fn keep_marked(conn: &Connection, course: CourseId, all: &[LessonDone]) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO app_meta(key, value, updated_at) VALUES (?1, ?2, ?3)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
        params![done_key(course), to_json(all)?, ts(now())],
    )
    .db()?;
    Ok(())
}

/// Removes the folio of a document that is being forgotten if the person set nothing aside in it: as a collection it
/// would be one they never made.
pub(super) fn drop_own_folio(conn: &Connection, doc: DocId) -> Result<(), StoreError> {
    conn.execute("DELETE FROM app_meta WHERE key = ?1", [sheet_key(doc)]).db()?;
    let key = aside_key(doc);
    let kept: Option<String> = conn
        .prepare_cached("SELECT value FROM app_meta WHERE key = ?1")
        .and_then(|mut s| s.query_row([&key], |r| r.get(0)).optional())
        .db()?;
    let Some(aside) = kept.and_then(|json| from_json::<Vec<EntryId>>(&json).ok()) else { return Ok(()) };
    let mut stmt = conn
        .prepare_cached(
            "SELECT e.entry_id FROM collection_entries e JOIN collections c ON c.id = e.collection_id
             WHERE c.kind = 'folio' AND c.doc_id = ?1",
        )
        .db()?;
    let notes = stmt.query_map([doc.blob()], |r| get_id::<EntryId>(r, 0)).db()?;
    let notes = notes.collect::<rusqlite::Result<Vec<_>>>().db()?;
    if notes.iter().all(|n| aside.contains(n)) {
        conn.execute("DELETE FROM collections WHERE kind = 'folio' AND doc_id = ?1", [doc.blob()]).db()?;
    }
    conn.execute("DELETE FROM app_meta WHERE key = ?1", [key]).db()?;
    Ok(())
}

fn place_in(seed: &str) -> Option<LessonPlace> {
    match from_json(seed) {
        Ok(Seed::Lesson(l)) => Some(l.place),
        _ => None,
    }
}

fn seed_place(conn: &Connection, d: DialogueId) -> Result<Option<LessonPlace>, StoreError> {
    let seed: Option<Option<String>> = conn
        .prepare_cached("SELECT seed FROM dialogues WHERE id = ?1 AND seed_kind = 'lesson'")
        .and_then(|mut s| s.query_row([d.blob()], |r| r.get(0)).optional())
        .db()?;
    Ok(seed.flatten().and_then(|s| place_in(&s)))
}

fn made_from(conn: &Connection, course: CourseId) -> Result<Vec<StoredWork>, StoreError> {
    let mut all: Vec<StoredWork> = Vec::new();
    // Also the dialogues in the trash: what was kept from one of them still belongs to the idea.
    let mut talks: HashMap<DialogueId, LessonPlace> = HashMap::new();
    let mut stmt = conn
        .prepare_cached(
            "SELECT d.id, d.seed, d.title, d.created_at, d.deleted_at,
               EXISTS (SELECT 1 FROM dialogue_turns t WHERE t.dialogue_id = d.id AND t.role = 'user' AND t.content <> '')
             FROM dialogues d WHERE d.seed_kind = 'lesson' AND instr(d.seed, ?1) > 0",
        )
        .db()?;
    let mut rows = stmt.query([course.to_string()]).db()?;
    while let Some(r) = rows.next().db()? {
        let place = r.get::<_, String>(1).ok().and_then(|s| place_in(&s)).filter(|p| p.at.course == course);
        let Some(place) = place else { continue };
        let id: DialogueId = get_id(r, 0).db()?;
        talks.insert(id, place.clone());
        if get_opt_ts(r, 4).db()?.is_none() {
            all.push(StoredWork {
                what: WorkRef::Dialogue(id),
                place,
                title: r.get(2).db()?,
                created_at: get_ts(r, 3).db()?,
                path: None,
                said: r.get(5).db()?,
            });
        }
    }

    let mut stmt = conn
        .prepare_cached(
            "SELECT id, origin, title, created_at FROM entries
             WHERE deleted_at IS NULL AND (instr(origin, ?1) > 0 OR (?2 AND instr(origin, '\"dialogue\"') > 0))",
        )
        .db()?;
    let mut rows = stmt.query(params![course.to_string(), !talks.is_empty()]).db()?;
    while let Some(r) = rows.next().db()? {
        let place = match r.get::<_, String>(1).ok().and_then(|o| from_json(&o).ok()) {
            Some(EntryOrigin::Lesson { place }) => Some(place).filter(|p| p.at.course == course),
            Some(EntryOrigin::Dialogue { dialogue, .. }) => talks.get(&dialogue).cloned(),
            _ => None,
        };
        let Some(place) = place else { continue };
        all.push(StoredWork {
            what: WorkRef::Note(get_id::<EntryId>(r, 0).db()?),
            place,
            title: r.get(2).db()?,
            created_at: get_ts(r, 3).db()?,
            path: None,
            said: true,
        });
    }

    let mut stmt = conn
        .prepare_cached(
            "SELECT d.id, e.place, d.title, d.created_at, d.path FROM course_essays e
               JOIN documents d ON d.id = e.doc_id WHERE e.course_id = ?1",
        )
        .db()?;
    let mut rows = stmt.query([course.blob()]).db()?;
    while let Some(r) = rows.next().db()? {
        let Some(place) = r.get::<_, String>(1).ok().and_then(|p| from_json(&p).ok()) else { continue };
        let path: String = r.get(4).db()?;
        let title = r.get::<_, Option<String>>(2).db()?.filter(|t| !t.trim().is_empty());
        all.push(StoredWork {
            what: WorkRef::Essay(get_id(r, 0).db()?),
            place,
            title: title.unwrap_or_else(|| stem(&path)),
            created_at: get_ts(r, 3).db()?,
            path: Some(PathBuf::from(path)),
            said: true,
        });
    }
    all.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    Ok(all)
}
