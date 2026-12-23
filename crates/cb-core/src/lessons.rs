//! Lessons: adding them, where the person is in them, and what was made from them.
//!
//! The lesson file is stored as it was given and read again when it is wanted. What the person made says where it is from
//! by ids and titles of that time, and is looked up in the lessons as they are now: after an update it stands under the
//! same chapter and idea, or under none if that is gone.

use std::collections::HashMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use cb_api::CoreError;
use cb_store::{CourseRow, StoredWork};
use cb_text::lessons::{self as text, LessonsRead};
use cb_types::{
    Challenge, CoreEvent, Course, CourseId, CourseSummary, CourseView, DialogueId, DialogueMode, DialogueView, DocId,
    EntryId, KnownLessons, LessonDone, LessonPlace, LessonRef, LessonSay, LessonWork, LessonsCheck, LessonsFrom,
    SaveReason, Seed, StartDialogue, Timestamp, WorkRef,
};

use crate::api::{Ce as _, Core, dlg, open_doc};
use crate::{essays, shelf, versions};

const FAILED: &str = "Could not read the lessons";
const NOT_KEPT: &str = "Could not save the lessons";

/// What the core keeps at hand about lessons.
#[derive(Default)]
pub(crate) struct Lessons {
    /// The lesson files that were read, by the time they were added.
    read: Mutex<HashMap<CourseId, (Timestamp, Arc<Course>)>>,
    /// Held while lessons are changed or something is begun from them, so that pressing a button twice does it once.
    one: tokio::sync::Mutex<()>,
}

fn refused(title: &str, what_to_do: impl Into<String>) -> CoreError {
    CoreError::new(title, what_to_do, false)
}

fn there_already() -> CoreError {
    refused("You already have lessons for this book", "Update those, or remove them first.")
}

fn not_there() -> CoreError {
    refused("These lessons are gone", "They were deleted for good. Your notes, dialogues and essays are still there.")
}

/// The lessons and what is stored beside them.
async fn load(c: &Core, id: CourseId) -> Result<(CourseRow, Arc<Course>), CoreError> {
    let row = c.store.lessons().get(id).await.ce(FAILED)?.ok_or_else(not_there)?;
    let kept = || c.lessons.read.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((at, course)) = kept().get(&id)
        && *at == row.updated_at
    {
        return Ok((row, Arc::clone(course)));
    }
    let (row, source) = c.store.lessons().source(id).await.ce(FAILED)?.ok_or_else(not_there)?;
    let course = Arc::new(text::stored(&source));
    kept().insert(id, (row.updated_at, Arc::clone(&course)));
    Ok((row, course))
}

/// The same, unless they are in the trash.
async fn load_live(c: &Core, id: CourseId) -> Result<(CourseRow, Arc<Course>), CoreError> {
    let (row, course) = load(c, id).await?;
    if row.deleted_at.is_some() {
        return Err(refused("These lessons are in the trash", "Bring them back first."));
    }
    Ok((row, course))
}

/// Where the person was, if that is still there.
fn at(row: &CourseRow, course: &Course) -> Option<LessonRef> {
    let (chapter, idea) = row.at.clone()?;
    let whole = LessonRef { course: row.id, chapter, idea };
    if course.find(&whole).is_some() {
        return Some(whole);
    }
    let chapter = LessonRef { idea: None, ..whole };
    course.find(&chapter).map(|_| chapter)
}

pub(crate) async fn all(c: &Core) -> Result<Vec<CourseSummary>, CoreError> {
    let mut all = Vec::new();
    for row in c.store.lessons().all().await.ce(FAILED)? {
        // One that can't be read doesn't keep the others from the page.
        let Ok((row, course)) = load(c, row.id).await else { continue };
        let at = at(&row, &course);
        let title = |at: &LessonRef| course.chapter(&at.chapter).map(|c| c.title.clone()).unwrap_or_default();
        all.push(CourseSummary {
            id: row.id,
            title: course.title.clone(),
            work: course.work.clone(),
            author: course.author.clone(),
            year: course.year.clone(),
            at: at.map(|at| (at.clone(), title(&at))),
        });
    }
    Ok(all)
}

/// What was made from the lessons, except essays in the trash and dialogues in which nothing was said.
async fn made_from(c: &Core, id: CourseId) -> Result<Vec<StoredWork>, CoreError> {
    let mut made = c.store.lessons().made_from(id).await.ce(FAILED)?;
    made.retain(|w| w.said && w.path.as_deref().is_none_or(|p| !c.library_of(p).in_trash(p)));
    Ok(made)
}

pub(crate) async fn one(c: &Core, id: CourseId) -> Result<CourseView, CoreError> {
    let (row, course) = load(c, id).await?;
    let yours = made_from(c, id).await?.into_iter().map(|w| {
        let place = text::now_at(&course, &w.place);
        LessonWork {
            at: place.at,
            chapter_title: place.chapter_title,
            idea_title: place.idea_title,
            what: w.what,
            title: w.title,
            created_at: w.created_at,
        }
    });
    Ok(CourseView {
        id,
        yours: yours.collect(),
        at: at(&row, &course),
        done: c.store.lessons().done(id).await.ce(FAILED)?,
        can_go_back: row.has_before,
        deleted: row.deleted_at.is_some(),
        course: Course::clone(&course),
    })
}

/// The text in a lesson file, or what is wrong with it as a file.
fn read_file(path: &Path) -> std::io::Result<Result<String, cb_types::LessonProblem>> {
    let mut bytes = Vec::new();
    // Whatever was chosen may be huge; no more of it is read than tells that it is too large.
    let most = text::MOST_BYTES as u64 + 1;
    std::fs::File::open(path)?.take(most).read_to_end(&mut bytes)?;
    Ok(text::decode(&bytes))
}

pub(crate) async fn check(c: &Core, from: LessonsFrom) -> Result<LessonsCheck, CoreError> {
    let source = match from {
        LessonsFrom::Text(t) => t,
        LessonsFrom::File(path) => {
            let read = tokio::task::spawn_blocking(move || read_file(&path)).await;
            let read = read.map_err(|e| CoreError::internal(e.to_string()))?.map_err(|e| {
                tracing::info!(error = %e, "a lesson file could not be read");
                CoreError::new("Couldn't open that file", "It may have been moved, or another program is using it.", true)
            })?;
            match read {
                Ok(t) => t,
                Err(problem) => {
                    return Ok(LessonsCheck {
                        text: String::new(),
                        work: String::new(),
                        author: String::new(),
                        chapters: 0,
                        problems: vec![problem],
                        known: None,
                    });
                }
            }
        }
    };
    let read = text::read(&source);
    let known = match &read.course {
        Some(new) => match c.store.lessons().with_key(new.key.clone()).await.ce(FAILED)? {
            Some(id) => {
                let (changed, added, gone) = text::compare(&*load(c, id).await?.1, new);
                Some(KnownLessons { id, changed, added, gone })
            }
            None => None,
        },
        None => None,
    };
    let LessonsRead { problems, work, author, chapters, .. } = read;
    Ok(LessonsCheck { text: source, work, author, chapters, problems, known })
}

/// The lessons in `source`, if they can be added.
fn fit_to_add(source: &str) -> Result<Course, CoreError> {
    let LessonsRead { course, problems, .. } = text::read(source);
    course.ok_or_else(|| {
        let first = problems.into_iter().find(|p| p.stops).map(|p| p.text);
        refused("These lessons can't be added yet", first.unwrap_or_default())
    })
}

pub(crate) async fn add(c: &Core, source: String, update: Option<CourseId>) -> Result<CourseId, CoreError> {
    let new = fit_to_add(&source)?;
    let _one = c.lessons.one.lock().await;
    let id = match update {
        None => match from_trash(c, &new, &source).await? {
            Some(id) => id,
            None => {
                let id = CourseId::new();
                if !c.store.lessons().add(id, new.key, source).await.ce(NOT_KEPT)? {
                    return Err(there_already());
                }
                id
            }
        },
        Some(id) => {
            let (row, old) = load_live(c, id).await?;
            if !text::same_book(&old, &new) {
                return Err(refused(
                    "These lessons are for another book",
                    format!("They are for \"{}\", not for \"{}\". Add them as new lessons instead.", new.work, old.work),
                ));
            }
            let (_, present) = c.store.lessons().source(id).await.ce(FAILED)?.ok_or_else(not_there)?;
            // Nothing is new, and the lessons before the last update would be given up for nothing.
            if present == source {
                return Ok(id);
            }
            put_in_place(c, &row, &old, &new, source).await?;
            id
        }
    };
    c.emit(CoreEvent::LessonsChanged);
    Ok(id)
}

/// Lessons that were removed and are added again are the same ones, or the person's notes, dialogues and essays would hang
/// on the ones in the trash.
async fn from_trash(c: &Core, new: &Course, source: &str) -> Result<Option<CourseId>, CoreError> {
    let trashed = c.store.lessons().trashed().await.ce(FAILED)?;
    let Some(row) = trashed.into_iter().find(|row| row.key == new.key) else { return Ok(None) };
    let (_, old) = load(c, row.id).await?;
    if !c.store.lessons().restore(row.id).await.ce(NOT_KEPT)? {
        return Err(there_already());
    }
    c.emit(CoreEvent::ListsChanged);
    let (_, present) = c.store.lessons().source(row.id).await.ce(FAILED)?.ok_or_else(not_there)?;
    if present != source {
        put_in_place(c, &row, &old, new, source.to_owned()).await?;
    }
    Ok(Some(row.id))
}

/// Puts `new`, read from `source`, in place of `old`, which is kept. The person stays where they were.
async fn put_in_place(c: &Core, row: &CourseRow, old: &Course, new: &Course, source: String) -> Result<(), CoreError> {
    let was = at(row, old);
    let follow = |at: &LessonRef| text::place_of(old, at).and_then(|p| text::follow(new, &p));
    let is = was.and_then(|at| follow(&at).or_else(|| follow(&LessonRef { idea: None, ..at })));
    let is = is.map(|at| (at.chapter, at.idea));
    let called = |chapter: &cb_types::Chapter| {
        let at = LessonRef { course: row.id, chapter: chapter.id.clone(), idea: None };
        follow(&at).map(|now| (at.chapter, now.chapter)).filter(|(was, now)| was != now)
    };
    let renamed = old.chapters.iter().filter_map(called).collect();
    if !c.store.lessons().replace(row.id, new.key.clone(), source, is, renamed).await.ce(NOT_KEPT)? {
        return Err(there_already());
    }
    c.lessons.read.lock().unwrap_or_else(PoisonError::into_inner).remove(&row.id);
    Ok(())
}

pub(crate) async fn before(c: &Core, id: CourseId) -> Result<(), CoreError> {
    let _one = c.lessons.one.lock().await;
    let (row, old) = load_live(c, id).await?;
    let Some(source) = c.store.lessons().source_before(id).await.ce(FAILED)? else {
        return Err(refused("There are no lessons from before", "These were never updated."));
    };
    put_in_place(c, &row, &old, &text::stored(&source), source).await?;
    c.emit(CoreEvent::LessonsChanged);
    Ok(())
}

pub(crate) async fn save_copy(c: &Core, id: CourseId, dest: PathBuf) -> Result<(), CoreError> {
    let (_, source) = c.store.lessons().source(id).await.ce(FAILED)?.ok_or_else(not_there)?;
    let written = tokio::task::spawn_blocking(move || cb_settings::fsx::atomic_write(&dest, source.as_bytes())).await;
    written.map_err(|e| CoreError::internal(e.to_string()))?.map_err(|e| {
        tracing::warn!(error = %e, "a copy of a lesson file could not be written");
        CoreError::new("Couldn't save the copy", "Choose another folder, or close the file if another program has it open.", true)
    })
}

pub(crate) async fn remove(c: &Core, id: CourseId) -> Result<(), CoreError> {
    let _one = c.lessons.one.lock().await;
    load(c, id).await?;
    c.store.lessons().trash(id).await.ce("Could not move the lessons to the trash")?;
    c.emit(CoreEvent::LessonsChanged);
    c.emit(CoreEvent::ListsChanged);
    Ok(())
}

/// The lessons in the trash: which, what they are called and since when.
pub(crate) async fn trashed(c: &Core) -> Result<Vec<(CourseId, String, Option<Timestamp>)>, CoreError> {
    let mut all = Vec::new();
    for row in c.store.lessons().trashed().await.ce(FAILED)? {
        all.push((row.id, load(c, row.id).await?.1.title.clone(), row.deleted_at));
    }
    Ok(all)
}

pub(crate) async fn restore(c: &Core, id: CourseId) -> Result<(), CoreError> {
    let _one = c.lessons.one.lock().await;
    load(c, id).await?;
    if !c.store.lessons().restore(id).await.ce("Could not bring the lessons back")? {
        return Err(refused("You already have lessons for this book", "Remove those first to bring these back."));
    }
    c.emit(CoreEvent::LessonsChanged);
    c.emit(CoreEvent::ListsChanged);
    Ok(())
}

pub(crate) async fn leave_off(c: &Core, at: LessonRef) -> Result<(), CoreError> {
    let (row, course) = load(c, at.course).await?;
    if course.find(&at).is_none() {
        return Err(refused("That chapter is gone", "The lessons were changed. Choose another chapter."));
    }
    let moved = row.at != Some((at.chapter.clone(), at.idea.clone()));
    c.store.lessons().leave_off(at.course, at.chapter, at.idea).await.ce(NOT_KEPT)?;
    if moved {
        c.emit(CoreEvent::LessonsChanged);
    }
    Ok(())
}

fn no_such_idea() -> CoreError {
    refused("That idea is gone", "The lessons were changed. Choose another one.")
}

pub(crate) async fn discuss(c: &Core, at: LessonRef, again: bool) -> Result<DialogueView, CoreError> {
    let _one = c.lessons.one.lock().await;
    let (_, course) = load_live(c, at.course).await?;
    let seed = text::seed(&course, &at).ok_or_else(no_such_idea)?;
    if !again {
        let made = c.store.lessons().made_from(at.course).await.ce(FAILED)?;
        let last = made.iter().find_map(|w| match w.what {
            WorkRef::Dialogue(id) if text::follow(&course, &w.place).as_ref() == Some(&at) => Some((id, w.said)),
            _ => None,
        });
        if let Some((id, said)) = last {
            let view = dlg(c.dialogue.view(id).await)?;
            // One that was only opened has nothing to keep it for once the lesson says something else.
            if said || matches!(&view.seed, Seed::Lesson(old) if **old == seed) {
                return Ok(view);
            }
        }
    }
    let Some(question) = seed.questions.first().map(|q| q.text.clone()) else { return Err(no_such_idea()) };
    let start = StartDialogue {
        mode: DialogueMode::Open,
        title: seed.place.idea_title.clone(),
        seed: Seed::Lesson(Box::new(seed)),
        first_message: None,
        challenge: Challenge::Gentle,
        use_book: false,
        depth: None,
    };
    let view = dlg(c.dialogue.start_from_point(start, question).await)?;
    c.emit(CoreEvent::LessonsChanged);
    Ok(view)
}

pub(crate) async fn say(c: &Core, id: DialogueId, say: LessonSay) -> Result<DialogueView, CoreError> {
    dlg(c.dialogue.lesson_say(id, say).await)
}

/// The notes that were set aside for an essay when it was begun from a chapter. The person didn't do that, so a blank
/// essay with only these can go.
pub(crate) async fn set_aside_for(c: &Core, doc: DocId) -> Vec<EntryId> {
    c.store.lessons().set_aside_for(doc).await.unwrap_or_default()
}

pub(crate) async fn begin_essay(c: &Core, at: LessonRef, title: String) -> Result<DocId, CoreError> {
    const NOT_BEGUN: &str = "Could not begin the essay";
    let (_, course) = load_live(c, at.course).await?;
    let place = text::place_of(&course, &at).ok_or_else(no_such_idea)?;
    let title = text::essay_title(&title).unwrap_or_else(|| cb_types::UNTITLED.to_owned());
    let made = made_from(c, at.course).await?;
    let path = c.library.create(c.library.root(), &title).ce(NOT_BEGUN)?;
    let meta = open_doc(c, path, Some(title)).await?.meta;
    // The name is the app's, so the first line may give the essay another one, and closed without a word it goes.
    essays::keep_own_title(c, meta.id, &meta.title).await;

    // From here on the essay is there, whatever else goes wrong.
    let notes: Vec<EntryId> = made
        .iter()
        .rev()
        .filter(|w| text::now_at(&course, &w.place).at.chapter == at.chapter)
        .filter_map(|w| if let WorkRef::Note(id) = w.what { Some(id) } else { None })
        .collect();
    if !notes.is_empty()
        && let Err(e) = c.store.lessons().set_aside(meta.id, notes).await
    {
        tracing::warn!(%e, "the notes of a chapter could not be set aside for an essay");
    }
    if let Err(e) = c.store.lessons().add_essay(meta.id, place).await {
        tracing::warn!(%e, "could not note which chapter an essay belongs to");
    }
    c.emit(CoreEvent::LessonsChanged);
    Ok(meta.id)
}

/// Whether an essay holds the notes on a chapter.
pub(crate) async fn is_sheet(c: &Core, doc: DocId) -> bool {
    begun_with(c, doc).await.is_some()
}

/// The text such notes were given to begin with.
pub(crate) async fn begun_with(c: &Core, doc: DocId) -> Option<String> {
    c.store.lessons().sheet(doc).await.ok().flatten()
}

pub(crate) async fn begin_notes(c: &Core, at: LessonRef) -> Result<DocId, CoreError> {
    const NOT_BEGUN: &str = "Could not begin the notes";
    let _one = c.lessons.one.lock().await;
    let (_, course) = load_live(c, at.course).await?;
    let at = LessonRef { idea: None, ..at };
    let place = text::place_of(&course, &at).ok_or_else(no_such_idea)?;
    let Some(chapter) = course.chapter(&at.chapter) else { return Err(no_such_idea()) };

    // The ones there are, and the folder most of them are in: wherever the person has moved it.
    let mut dirs = Vec::new();
    for work in made_from(c, at.course).await? {
        let (WorkRef::Essay(doc), Some(path)) = (work.what, &work.path) else { continue };
        if !is_sheet(c, doc).await {
            continue;
        }
        if text::now_at(&course, &work.place).at.chapter == at.chapter {
            let _files = c.doc_files.lock().await;
            if essays::found(c, doc).await.is_ok_and(|meta| meta.path.is_file()) {
                return Ok(doc);
            }
        }
        dirs.extend(path.parent().filter(|dir| shelf::takes_essays(c, dir)).map(Path::to_path_buf));
    }

    let _files = c.doc_files.lock().await;
    let dir = text::most_of(&dirs).cloned().unwrap_or_else(|| folder_for(c, &course));
    let path = essays::create(c, &dir, &chapter.title)?;
    essays::make_room(c, &path).await;
    let meta = open_doc(c, path, Some(chapter.title.clone())).await?.meta;
    let text = text::sheet(&course, chapter);
    c.store.lessons().keep_sheet(meta.id, text.clone()).await.ce(NOT_BEGUN)?;
    essays::keep_own_title(c, meta.id, &meta.title).await;
    essays::save(c, meta.id, text, SaveReason::Autosave).await?;
    // No editor has them yet: what is written here is no change of the person's.
    versions::forget(c, meta.id);
    if let Err(e) = c.store.lessons().add_essay(meta.id, place).await {
        tracing::warn!(%e, "could not note which chapter the notes belong to");
    }
    c.emit(CoreEvent::LessonsChanged);
    c.emit(CoreEvent::ListsChanged);
    Ok(meta.id)
}

/// The folder for the notes on a course, so that dozens of them don't stand among the person's essays. At the top level
/// if it can't be made.
fn folder_for(c: &Core, course: &Course) -> PathBuf {
    let root = c.library.root();
    let name = cb_types::title::file_stem_for(&course.title);
    let dir = root.join(&name);
    if shelf::takes_essays(c, &dir) { dir } else { shelf::make_folder(c, root, &name).unwrap_or_else(|_| root.to_path_buf()) }
}

pub(crate) async fn mark(c: &Core, id: CourseId, what: LessonDone, done: bool) -> Result<(), CoreError> {
    let (_, course) = load_live(c, id).await?;
    if course.chapter(&what.chapter).is_none() {
        return Err(refused("That chapter is gone", "The lessons were changed. Choose another chapter."));
    }
    if c.store.lessons().mark(id, what, done).await.ce(NOT_KEPT)? {
        c.emit(CoreEvent::LessonsChanged);
    }
    Ok(())
}

pub(crate) async fn place_of(c: &Core, what: WorkRef) -> Result<Option<LessonPlace>, CoreError> {
    let Some(place) = c.store.lessons().place_of(what).await.ce(FAILED)? else { return Ok(None) };
    // Of lessons that are gone for good only the names are left.
    Ok(Some(match load(c, place.at.course).await {
        Ok((_, course)) => text::now_at(&course, &place),
        Err(_) => place,
    }))
}
