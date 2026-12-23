//! Lessons: a book read chapter by chapter, idea by idea. They are made beforehand, outside the app, as one text file
//! (`assets/lessons/how-to-write-lessons.md` says how); `cb_text::lessons` reads it.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::{CourseId, DialogueId, DocId, EntryId, Timestamp};

/// A chapter, or an idea in it, by the ids they have in the lesson file.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LessonRef {
    pub course: CourseId,
    pub chapter: String,
    pub idea: Option<String>,
}

/// The same with the names they had, so that a note can still say where it is from when its chapter is gone.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LessonPlace {
    pub at: LessonRef,
    pub course_title: String,
    pub chapter_title: String,
    pub idea_title: Option<String>,
}

/// One lesson file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Course {
    /// The file's own id; how newer lessons for the same book are recognised.
    pub key: String,
    pub title: String,
    pub work: String,
    pub author: String,
    /// As written: "1739", "c. 350 BC".
    pub year: Option<String>,
    pub edition: Option<String>,
    pub link: Option<String>,
    pub lessons_by: Option<String>,
    /// Markdown.
    pub about: String,
    pub chapters: Vec<Chapter>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chapter {
    pub id: String,
    pub title: String,
    /// The part of the course it belongs to, such as a week. Chapters of the same part stand together.
    pub part: Option<String>,
    /// Where it is in the book.
    pub place: Option<String>,
    /// What one can do after it, in a sentence.
    pub goal: Option<String>,
    /// What to look out for in the videos. Markdown.
    pub watch: String,
    pub videos: Vec<LessonVideo>,
    /// What to read, and what to look out for. Markdown.
    pub read: String,
    pub documents: Vec<LessonDocument>,
    /// What the notes are given as headings, if not the names of the videos.
    pub topics: Vec<String>,
    /// Questions with an answer to compare one's own with.
    pub checks: Vec<LessonCheck>,
    /// The steps of the chapter.
    pub argument: Vec<String>,
    pub ideas: Vec<Idea>,
    pub terms: Vec<Term>,
    pub connections: Vec<Connection>,
    pub essay_questions: Vec<String>,
}

/// A video that a chapter goes with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LessonVideo {
    pub title: String,
    /// Its id on YouTube.
    pub youtube: String,
    /// Where to begin.
    pub from_secs: u32,
    pub minutes: Option<u32>,
}

impl LessonVideo {
    /// Its page on YouTube.
    #[must_use]
    pub fn address(&self) -> String {
        match self.from_secs {
            0 => format!("https://www.youtube.com/watch?v={}", self.youtube),
            at => format!("https://www.youtube.com/watch?v={}&t={at}s", self.youtube),
        }
    }
}

/// A web page or a PDF on the web that a chapter goes with.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LessonDocument {
    pub title: String,
    /// Always "https://".
    pub address: String,
}

impl LessonDocument {
    #[must_use]
    pub fn is_pdf(&self) -> bool {
        let path = self.address.split(['?', '#']).next().unwrap_or_default();
        path.to_ascii_lowercase().ends_with(".pdf")
    }
}

/// A question to see for oneself whether one has understood.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LessonCheck {
    pub question: String,
    /// Shown only when it is asked for. Markdown.
    pub answer: String,
    pub hint: Option<String>,
}

/// What there is to do in a chapter with videos, documents or questions of this kind, in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LessonStep {
    Watch,
    Read,
    Check,
}

/// A step the person has marked as done.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LessonDone {
    pub chapter: String,
    pub step: LessonStep,
}

impl Chapter {
    /// The steps there are. None in a chapter of a book that is only read and talked over.
    #[must_use]
    pub fn steps(&self) -> Vec<LessonStep> {
        let there = [
            (LessonStep::Watch, !self.videos.is_empty()),
            (LessonStep::Read, !self.documents.is_empty()),
            (LessonStep::Check, !self.checks.is_empty()),
        ];
        there.into_iter().filter(|(_, is)| *is).map(|(step, _)| step).collect()
    }

    /// The headings its notes begin with.
    #[must_use]
    pub fn note_topics(&self) -> Vec<&str> {
        let own: Vec<&str> = self.topics.iter().map(String::as_str).collect();
        if own.is_empty() { self.videos.iter().map(|v| v.title.as_str()).collect() } else { own }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Idea {
    pub id: String,
    pub title: String,
    /// What the book holds and why. Markdown.
    pub text: String,
    pub passages: Vec<LessonPassage>,
    pub questions: Vec<LessonQuestion>,
    pub misreadings: Vec<String>,
    pub objections: Vec<Objection>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LessonQuestion {
    pub text: String,
    /// What a good answer has. The reader sees it only when asking for it.
    pub covers: Vec<String>,
    pub hint: Option<String>,
}

/// Words from the book.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LessonPassage {
    /// Without quotation marks.
    pub quote: String,
    pub place: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Objection {
    pub text: String,
    pub reply: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Term {
    pub word: String,
    pub meaning: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Connection {
    /// The id of another chapter of the same book.
    pub to: Option<String>,
    pub text: String,
}

impl Course {
    /// Whether it is a course to go through step by step, and not a book.
    #[must_use]
    pub fn is_in_steps(&self) -> bool {
        self.chapters.iter().any(|c| !c.steps().is_empty())
    }

    #[must_use]
    pub fn chapter(&self, id: &str) -> Option<&Chapter> {
        self.chapters.iter().find(|c| c.id == id)
    }

    /// The chapter and the idea, if they are there.
    #[must_use]
    pub fn find(&self, at: &LessonRef) -> Option<(&Chapter, Option<&Idea>)> {
        let chapter = self.chapter(&at.chapter)?;
        match &at.idea {
            None => Some((chapter, None)),
            Some(id) => Some((chapter, Some(chapter.ideas.iter().find(|i| i.id == *id)?))),
        }
    }
}

/// Something in a lesson file that isn't as it should be.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LessonProblem {
    pub line: Option<u32>,
    /// A whole sentence, with the line.
    pub text: String,
    /// The lessons can't be added as long as it is there.
    pub stops: bool,
}

/// Where lessons are read from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LessonsFrom {
    File(PathBuf),
    Text(String),
}

/// What reading a lesson file came to. Nothing has been added.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LessonsCheck {
    /// For `CoreApi::add_lessons`.
    pub text: String,
    pub work: String,
    pub author: String,
    pub chapters: u32,
    pub problems: Vec<LessonProblem>,
    /// There are lessons for this book already.
    pub known: Option<KnownLessons>,
}

impl LessonsCheck {
    #[must_use]
    pub fn can_be_added(&self) -> bool {
        !self.problems.iter().any(|p| p.stops)
    }
}

/// The lessons there are, and how many chapters the newer ones change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownLessons {
    pub id: CourseId,
    pub changed: u32,
    pub added: u32,
    pub gone: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CourseSummary {
    pub id: CourseId,
    pub title: String,
    pub work: String,
    pub author: String,
    pub year: Option<String>,
    /// Where the person was, and the title of that chapter.
    pub at: Option<(LessonRef, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CourseView {
    pub id: CourseId,
    pub course: Course,
    pub at: Option<LessonRef>,
    /// The person's own notes, dialogues and essays, the last made first.
    pub yours: Vec<LessonWork>,
    /// The steps they have marked as done.
    pub done: Vec<LessonDone>,
    /// There are lessons from before the last update.
    pub can_go_back: bool,
    /// They are in the trash.
    pub deleted: bool,
}

impl CourseView {
    #[must_use]
    pub fn is_done(&self, chapter: &str, step: LessonStep) -> bool {
        self.done.iter().any(|d| d.chapter == chapter && d.step == step)
    }

    /// Whether everything there is to do in this chapter is done.
    #[must_use]
    pub fn is_finished(&self, chapter: &Chapter) -> bool {
        let steps = chapter.steps();
        !steps.is_empty() && steps.into_iter().all(|step| self.is_done(&chapter.id, step))
    }
}

/// Something the person made from a chapter.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LessonWork {
    pub at: LessonRef,
    pub chapter_title: String,
    pub idea_title: Option<String>,
    pub what: WorkRef,
    pub title: String,
    pub created_at: Timestamp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkRef {
    Note(EntryId),
    Dialogue(DialogueId),
    Essay(DocId),
}

/// What a dialogue about an idea goes by: the idea as it was when the dialogue began.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LessonSeed {
    pub place: LessonPlace,
    /// What the AI is given of the lesson, and what the card in the dialogue shows.
    pub text: String,
    pub questions: Vec<LessonQuestion>,
    /// The idea after this one, and its title.
    pub next: Option<(LessonRef, String)>,
}

/// What the lesson offers at this point of a dialogue.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LessonNow {
    pub place: LessonPlace,
    /// "Give me a hint" would show one.
    pub hint: bool,
    /// "What am I missing?" can be asked.
    pub missing: bool,
    /// The lesson has another question about this idea.
    pub next_question: bool,
    /// It has none, and there is another idea.
    pub next_idea: Option<(LessonRef, String)>,
}

/// What the lesson itself says in a dialogue. The AI is not asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LessonSay {
    Hint,
    NextQuestion,
}
