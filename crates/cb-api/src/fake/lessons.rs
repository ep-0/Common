//! Lessons in the stand-in core. As in cb-core the file is kept as it was given, and what was made from it is looked up in
//! the lessons as they are now.

use std::collections::HashMap;
use std::path::Path;

use cb_text::lessons::{self as text, LessonsRead};
use cb_types::{
    Challenge, CoreEvent, Course, CourseId, CourseSummary, CourseView, DialogueId, DialogueMode,
    DialogueView, DocId, EntryId, EntryOrigin, KnownLessons, LessonDone, LessonPlace, LessonRef, LessonSay, LessonWork,
    LessonsCheck, LessonsFrom, SaveReason, Seed, StartDialogue, Timestamp, WorkRef,
};

use super::state::{Fx, State, not_found, refused};
use crate::CoreError;

#[derive(Default)]
pub(super) struct FakeLessons {
    /// The first added first.
    courses: Vec<FakeCourse>,
    /// Essays begun from a chapter.
    essays: HashMap<DocId, FakeEssay>,
}

struct FakeEssay {
    place: LessonPlace,
    begun_at: Timestamp,
    /// The notes that were set aside for it then.
    aside: Vec<EntryId>,
    /// What the notes on a chapter were given to begin with.
    sheet: Option<String>,
}

struct FakeCourse {
    id: CourseId,
    source: String,
    course: Course,
    before: Option<String>,
    at: Option<LessonRef>,
    done: Vec<LessonDone>,
    deleted_at: Option<Timestamp>,
}

impl FakeCourse {
    /// Where the person was, if that is still there.
    fn at(&self) -> Option<LessonRef> {
        let at = self.at.clone()?;
        if self.course.find(&at).is_some() {
            return Some(at);
        }
        let chapter = LessonRef { idea: None, ..at };
        self.course.find(&chapter).map(|_| chapter)
    }

    /// Puts `new` in place of these lessons, which are kept. The person stays where they were.
    fn replace(&mut self, source: String, new: Course) {
        let old = std::mem::replace(&mut self.course, new);
        let follow = |at: &LessonRef| text::place_of(&old, at).and_then(|p| text::follow(&self.course, &p));
        self.at = self.at.take().and_then(|at| follow(&at).or_else(|| follow(&LessonRef { idea: None, ..at })));
        let mut done: Vec<LessonDone> = Vec::new();
        for LessonDone { chapter, step } in std::mem::take(&mut self.done) {
            let at = LessonRef { course: self.id, chapter, idea: None };
            let is = LessonDone { chapter: follow(&at).unwrap_or(at).chapter, step };
            if !done.contains(&is) {
                done.push(is);
            }
        }
        self.done = done;
        self.before = Some(std::mem::replace(&mut self.source, source));
    }
}

fn there_already() -> CoreError {
    refused("You already have lessons for this book", "Update those, or remove them first.")
}

fn no_such_idea() -> CoreError {
    refused("That idea is gone", "The lessons were changed. Choose another one.")
}

impl State {
    fn lessons_at(&self, id: CourseId) -> Result<&FakeCourse, CoreError> {
        self.lessons.courses.iter().find(|c| c.id == id).ok_or_else(|| not_found("book"))
    }

    fn live_lessons(&mut self, id: CourseId) -> Result<&mut FakeCourse, CoreError> {
        let course = self.lessons.courses.iter_mut().find(|c| c.id == id).ok_or_else(|| not_found("book"))?;
        if course.deleted_at.is_some() {
            return Err(refused("These lessons are in the trash", "Bring them back first."));
        }
        Ok(course)
    }

    /// Whether other lessons than `except` have this key and aren't in the trash.
    fn lessons_with(&self, key: &str, except: Option<CourseId>) -> Option<&FakeCourse> {
        let mut live = self.lessons.courses.iter().filter(|c| c.deleted_at.is_none() && Some(c.id) != except);
        live.find(|c| c.course.key == key)
    }

    pub(super) fn courses(&self) -> Vec<CourseSummary> {
        let live = self.lessons.courses.iter().filter(|c| c.deleted_at.is_none());
        let summary = |c: &FakeCourse| CourseSummary {
            id: c.id,
            title: c.course.title.clone(),
            work: c.course.work.clone(),
            author: c.course.author.clone(),
            year: c.course.year.clone(),
            at: c.at().map(|at| {
                let title = c.course.chapter(&at.chapter).map(|c| c.title.clone());
                (at, title.unwrap_or_default())
            }),
        };
        live.map(summary).collect()
    }

    /// The place a note, a dialogue or an essay was made from, as it was then.
    fn made_at(&self, what: WorkRef) -> Option<LessonPlace> {
        match what {
            WorkRef::Note(id) => self.note_made_at(id),
            WorkRef::Dialogue(id) => match &self.dialogues.get(&id)?.view.seed {
                Seed::Lesson(seed) => Some(seed.place.clone()),
                _ => None,
            },
            WorkRef::Essay(id) => self.lessons.essays.get(&id).map(|e| e.place.clone()),
        }
    }

    fn note_made_at(&self, id: EntryId) -> Option<LessonPlace> {
        match &self.entries.get(&id)?.detail.origin {
            EntryOrigin::Lesson { place } => Some(place.clone()),
            // Kept from a dialogue about an idea.
            EntryOrigin::Dialogue { dialogue, .. } => self.made_at(WorkRef::Dialogue(*dialogue)),
            _ => None,
        }
    }

    /// What was made from the lessons and is still there, the last first, with the place it was made from.
    fn made_from(&self, id: CourseId) -> Vec<(LessonPlace, LessonWork)> {
        let mut made = Vec::new();
        let mut push = |place: &LessonPlace, what: WorkRef, title: String, created_at: Timestamp| {
            if place.at.course == id {
                let work = LessonWork {
                    at: place.at.clone(),
                    chapter_title: place.chapter_title.clone(),
                    idea_title: place.idea_title.clone(),
                    what,
                    title,
                    created_at,
                };
                made.push((place.clone(), work));
            }
        };
        for (id, e) in self.entries.iter().filter(|(_, e)| !e.trashed) {
            if let Some(place) = self.note_made_at(*id) {
                push(&place, WorkRef::Note(*id), e.detail.summary.title.clone(), e.detail.summary.created_at);
            }
        }
        for (id, d) in &self.dialogues {
            if let Seed::Lesson(seed) = &d.view.seed
                && d.is_listed()
            {
                push(&seed.place, WorkRef::Dialogue(*id), d.view.title.clone(), d.began_at());
            }
        }
        for (id, essay) in &self.lessons.essays {
            if let Some(title) = self.library.title_of_kept(*id) {
                push(&essay.place, WorkRef::Essay(*id), title, essay.begun_at);
            }
        }
        made.sort_by_key(|(_, w)| std::cmp::Reverse(w.created_at));
        made
    }

    pub(super) fn course(&self, id: CourseId) -> Result<CourseView, CoreError> {
        let c = self.lessons_at(id)?;
        let yours = self.made_from(id).into_iter().map(|(place, work)| {
            let place = text::now_at(&c.course, &place);
            LessonWork { at: place.at, chapter_title: place.chapter_title, idea_title: place.idea_title, ..work }
        });
        Ok(CourseView {
            id,
            course: c.course.clone(),
            at: c.at(),
            yours: yours.collect(),
            done: c.done.clone(),
            can_go_back: c.before.is_some(),
            deleted: c.deleted_at.is_some(),
        })
    }

    pub(super) fn check_lessons(&self, from: LessonsFrom) -> Result<LessonsCheck, CoreError> {
        let source = match from {
            LessonsFrom::Text(t) => t,
            LessonsFrom::File(path) => self.library.text_at(&path).ok_or_else(|| {
                CoreError::new("Couldn't open that file", "It may have been moved, or another program is using it.", true)
            })?,
        };
        let LessonsRead { course, problems, work, author, chapters } = text::read(&source);
        let known = course.and_then(|new| {
            let old = self.lessons_with(&new.key, None)?;
            let (changed, added, gone) = text::compare(&old.course, &new);
            Some(KnownLessons { id: old.id, changed, added, gone })
        });
        Ok(LessonsCheck { text: source, work, author, chapters, problems, known })
    }

    pub(super) fn add_lessons(
        &mut self,
        source: String,
        update: Option<CourseId>,
        fx: &mut Fx,
    ) -> Result<CourseId, CoreError> {
        let LessonsRead { course, problems, .. } = text::read(&source);
        let Some(new) = course else {
            let first = problems.into_iter().find(|p| p.stops).map(|p| p.text);
            return Err(refused("These lessons can't be added yet", first.unwrap_or_default()));
        };
        let taken = self.lessons_with(&new.key, update).is_some();
        let id = match update {
            None if taken => return Err(there_already()),
            None if let Some(old) = self.lessons.courses.iter_mut().rfind(|c| c.course.key == new.key) => {
                old.deleted_at = None;
                if old.source != source {
                    old.replace(source, new);
                }
                fx.emit(CoreEvent::ListsChanged);
                old.id
            }
            None => {
                let id = CourseId::new();
                let course =
                    FakeCourse { id, source, course: new, before: None, at: None, done: Vec::new(), deleted_at: None };
                self.lessons.courses.push(course);
                id
            }
            Some(id) => {
                let old = self.live_lessons(id)?;
                if !text::same_book(&old.course, &new) {
                    let (new, old) = (new.work, &old.course.work);
                    return Err(refused(
                        "These lessons are for another book",
                        format!("They are for \"{new}\", not for \"{old}\". Add them as new lessons instead."),
                    ));
                }
                if old.source == source {
                    return Ok(id);
                }
                if taken {
                    return Err(there_already());
                }
                self.live_lessons(id)?.replace(source, new);
                id
            }
        };
        fx.emit(CoreEvent::LessonsChanged);
        Ok(id)
    }

    pub(super) fn lessons_before(&mut self, id: CourseId, fx: &mut Fx) -> Result<(), CoreError> {
        let Some(source) = self.live_lessons(id)?.before.clone() else {
            return Err(refused("There are no lessons from before", "These were never updated."));
        };
        let before = text::stored(&source);
        if self.lessons_with(&before.key, Some(id)).is_some() {
            return Err(there_already());
        }
        self.live_lessons(id)?.replace(source, before);
        fx.emit(CoreEvent::LessonsChanged);
        Ok(())
    }

    /// Into the tree in memory, where `check_lessons` finds it again.
    pub(super) fn save_lessons_copy(&mut self, id: CourseId, dest: &Path) -> Result<(), CoreError> {
        let source = self.lessons_at(id)?.source.clone();
        self.library.write_file(dest, source)
    }

    pub(super) fn remove_lessons(&mut self, id: CourseId, fx: &mut Fx) -> Result<(), CoreError> {
        self.lessons_at(id)?;
        if let Some(c) = self.lessons.courses.iter_mut().find(|c| c.id == id) {
            c.deleted_at.get_or_insert_with(Timestamp::now);
        }
        fx.emit(CoreEvent::LessonsChanged);
        fx.emit(CoreEvent::ListsChanged);
        Ok(())
    }

    /// The lessons in the trash: which, what they are called and since when.
    pub(super) fn trashed_lessons(&self) -> impl Iterator<Item = (CourseId, String, Timestamp)> {
        self.lessons.courses.iter().filter_map(|c| Some((c.id, c.course.title.clone(), c.deleted_at?)))
    }

    pub(super) fn restore_lessons(&mut self, id: CourseId, fx: &mut Fx) -> Result<(), CoreError> {
        let key = self.lessons_at(id)?.course.key.clone();
        if self.lessons_with(&key, Some(id)).is_some() {
            return Err(refused("You already have lessons for this book", "Remove those first to bring these back."));
        }
        if let Some(c) = self.lessons.courses.iter_mut().find(|c| c.id == id) {
            c.deleted_at = None;
        }
        fx.emit(CoreEvent::LessonsChanged);
        fx.emit(CoreEvent::ListsChanged);
        Ok(())
    }

    /// What was made from them stays. Whether they were there, in the trash.
    pub(super) fn purge_lessons(&mut self, id: CourseId) -> bool {
        let before = self.lessons.courses.len();
        self.lessons.courses.retain(|c| c.id != id || c.deleted_at.is_none());
        self.lessons.courses.len() < before
    }

    pub(super) fn leave_off(&mut self, at: LessonRef, fx: &mut Fx) -> Result<(), CoreError> {
        let Some(c) = self.lessons.courses.iter_mut().find(|c| c.id == at.course) else {
            return Err(not_found("book"));
        };
        if c.course.find(&at).is_none() {
            return Err(refused("That chapter is gone", "The lessons were changed. Choose another chapter."));
        }
        if c.at.as_ref() != Some(&at) {
            c.at = Some(at);
            fx.emit(CoreEvent::LessonsChanged);
        }
        Ok(())
    }

    pub(super) fn discuss_idea(&mut self, at: LessonRef, again: bool, fx: &mut Fx) -> Result<DialogueView, CoreError> {
        let course = self.live_lessons(at.course)?.course.clone();
        let seed = text::seed(&course, &at).ok_or_else(no_such_idea)?;
        let Some(question) = seed.questions.first().map(|q| q.text.clone()) else { return Err(no_such_idea()) };
        if !again {
            let here = |d: &&super::state::FakeDialogue| match &d.view.seed {
                Seed::Lesson(s) => d.deleted_at.is_none() && text::follow(&course, &s.place).as_ref() == Some(&at),
                _ => false,
            };
            let last = self.dialogues.values().filter(here).max_by_key(|d| (d.began_at(), d.view.id));
            if let Some(d) = last
                && (d.is_listed() || matches!(&d.view.seed, Seed::Lesson(old) if **old == seed))
            {
                return self.dialogue_view(d.view.id);
            }
        }
        let start = StartDialogue {
            mode: DialogueMode::Open,
            title: seed.place.idea_title.clone(),
            seed: Seed::Lesson(Box::new(seed)),
            first_message: None,
            challenge: Challenge::Gentle,
            use_book: false,
            depth: None,
        };
        let view = self.start_dialogue(start, Some(question), fx)?;
        fx.emit(CoreEvent::LessonsChanged);
        Ok(view)
    }

    pub(super) fn lesson_say(&mut self, id: DialogueId, say: LessonSay) -> Result<DialogueView, CoreError> {
        self.check_idle(id)?;
        let view = self.dialogue_view(id)?;
        let Seed::Lesson(seed) = &view.seed else {
            return Err(refused("Not possible", "This dialogue isn't about a lesson."));
        };
        let words = match say {
            LessonSay::Hint => text::hint_to_give(seed, &view.turns),
            LessonSay::NextQuestion => text::next_question(seed, &view.turns).map(|q| q.text.as_str()),
        };
        if let Some(words) = words {
            self.say_ready_made(id, words.to_owned())?;
        }
        self.dialogue_view(id)
    }

    pub(super) fn begin_lesson_essay(&mut self, at: &LessonRef, title: &str, fx: &mut Fx) -> Result<DocId, CoreError> {
        let course = self.live_lessons(at.course)?.course.clone();
        let place = text::place_of(&course, at).ok_or_else(no_such_idea)?;
        let title = text::essay_title(title).unwrap_or_else(|| cb_types::UNTITLED.to_owned());
        let made = self.made_from(at.course).into_iter().rev();
        let notes: Vec<EntryId> = made
            .filter(|(place, _)| text::now_at(&course, place).at.chapter == at.chapter)
            .filter_map(|(_, w)| if let WorkRef::Note(id) = w.what { Some(id) } else { None })
            .collect();
        let path = self.library.new_doc(None, &title)?;
        let meta = self.open_doc(&path)?.meta;
        self.library.named_by_the_app(meta.id);
        if !notes.is_empty() {
            let folio = self.folio_for_doc(meta.id, &meta.title);
            for note in &notes {
                self.add_to_collection(folio, *note, fx)?;
            }
        }
        let essay = FakeEssay { place, begun_at: Timestamp::now(), aside: notes, sheet: None };
        self.lessons.essays.insert(meta.id, essay);
        fx.emit(CoreEvent::LessonsChanged);
        Ok(meta.id)
    }

    /// Whether text from before a crash waits for an essay: words that are not only what its notes were begun with.
    pub(super) fn has_unsaved(&self, doc: DocId) -> bool {
        self.recovery.item(doc).is_some_and(|left| {
            let text = left.journal_text.trim();
            !text.is_empty() && Some(text) != self.begun_with(doc).map(str::trim)
        })
    }

    /// The text the notes on a chapter were given to begin with.
    pub(super) fn begun_with(&self, doc: DocId) -> Option<&str> {
        self.lessons.essays.get(&doc)?.sheet.as_deref()
    }

    pub(super) fn begin_lesson_notes(&mut self, at: LessonRef, fx: &mut Fx) -> Result<DocId, CoreError> {
        let course = self.live_lessons(at.course)?.course.clone();
        let at = LessonRef { idea: None, ..at };
        let place = text::place_of(&course, &at).ok_or_else(no_such_idea)?;
        let Some(chapter) = course.chapter(&at.chapter) else { return Err(no_such_idea()) };
        let mut dirs = Vec::new();
        for (place, work) in self.made_from(at.course) {
            let WorkRef::Essay(doc) = work.what else { continue };
            if self.begun_with(doc).is_none() {
                continue;
            }
            if text::now_at(&course, &place).at.chapter == at.chapter {
                return Ok(doc);
            }
            dirs.extend(self.library.folder_of(doc));
        }
        let dir = match text::most_of(&dirs) {
            Some(dir) => dir.clone(),
            None => self.library.folder_called(&cb_types::title::file_stem_for(&course.title))?,
        };
        let path = self.library.new_doc(Some(dir), &chapter.title)?;
        let meta = self.open_doc(&path)?.meta;
        self.library.named_by_the_app(meta.id);
        let sheet = text::sheet(&course, chapter);
        self.library.save(meta.id, sheet.clone(), SaveReason::Autosave)?;
        // No editor has them yet: what is written here is no change of the person's.
        self.library.start_editing(meta.id);
        let essay = FakeEssay { place, begun_at: Timestamp::now(), aside: Vec::new(), sheet: Some(sheet) };
        self.lessons.essays.insert(meta.id, essay);
        fx.emit(CoreEvent::LessonsChanged);
        fx.emit(CoreEvent::ListsChanged);
        Ok(meta.id)
    }

    pub(super) fn mark_lesson_step(
        &mut self,
        id: CourseId,
        what: LessonDone,
        done: bool,
        fx: &mut Fx,
    ) -> Result<(), CoreError> {
        let c = self.live_lessons(id)?;
        if c.course.chapter(&what.chapter).is_none() {
            return Err(refused("That chapter is gone", "The lessons were changed. Choose another chapter."));
        }
        if c.done.contains(&what) != done {
            if done {
                c.done.push(what);
            } else {
                c.done.retain(|d| *d != what);
            }
            fx.emit(CoreEvent::LessonsChanged);
        }
        Ok(())
    }

    /// Whether the person set notes aside for an essay. The ones of the chapter it was begun from came by themselves.
    pub(super) fn gathered(&self, doc: DocId) -> bool {
        let by_itself = self.lessons.essays.get(&doc).map(|e| e.aside.as_slice()).unwrap_or_default();
        self.folio(doc).notes.iter().any(|n| !by_itself.contains(&n.entry.id))
    }

    pub(super) fn lesson_of(&self, what: WorkRef) -> Option<LessonPlace> {
        let place = self.made_at(what)?;
        // Of lessons that are gone for good only the names are left.
        Some(self.lessons_at(place.at.course).map_or(place.clone(), |c| text::now_at(&c.course, &place)))
    }
}
