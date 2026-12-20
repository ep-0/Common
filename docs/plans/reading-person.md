
# summary
A new page, Study, holds the books you are working through. Descartes' Meditations is there from the first day. You can open a lesson file someone made, or list the chapters of any book yourself.

Each chapter has two sides. While you read: one question, a few places to stop at, and a box for notes. Afterwards, with the book closed, you write in your own words what it claims, how it gets there, where it might fail and what it leaves open. Only then can you compare with the lessons, discuss a point, or start an essay with these notes beside it.

The book's page becomes a table of contents in your own words. Everything you write is also in your Common Book. No scores.

# screens
NAMES. The sidebar, tab and palette say "Study". On screen the words are "book", "chapter" and "lessons". In code they are Course, Chapter and module `study`. "Reading" is not used for the page because "Further reading" and "To read" exist already.

WHERE IT LIVES
- One sidebar row "Study" between Common Book and Dialogues (`render_sidebar`, ui/cb-ui-kit/src/workspace.rs ~l.805, `shell::nav_row("nav-study", ...)`), with no list under it, icon `IconName::BookMarked`.
- It is one tab (a singleton like Common Book) with its own places inside: list, book, chapter. Tab title: "Study", the book's title, or the chapter's title.
- Clicking the row goes to the open Study tab as it was left. Clicking it while Study is in front goes to the list.
- Palette (Ctrl+K): "Open Study". With a chapter in front also "Next chapter", "Previous chapter", "Discuss this chapter", "Start an essay from this chapter".
- Nothing is added to the welcome page or the empty page.
- All pages use the 44 px `shell::page_header(breadcrumb, actions)` and one centred column of 680 px, like the dialogue page. Lesson text and the person's own words are serif 17/29 px; labels are Inter.

1. LIST
```
 Study                                          [Add a book v]
 ------------------------------------------------------------
   Meditations on First Philosophy
   René Descartes
   Second Meditation

   Reasons and Persons
   Derek Parfit
```
- Last opened first, then by title. The third line is the chapter one is in, only for a book that was opened. Each row is one button (Role::Button, name "Meditations on First Philosophy, René Descartes, at the Second Meditation").
- Under the list, only while the built-in course is the only book, in muted text: "Add any book to go through it chapter by chapter, or open a lesson file someone made."
- If every book was removed: "No books here yet." with the button [Add a book].
- "Add a book" menu: "Type in its chapters…", "Open a lesson file…".
- After removing: a line at the top, "Meditations on First Philosophy was removed. What you wrote is still in your Common Book.  Undo". It stays until one leaves the list. At the very bottom, only if there are any, a fold "Removed books", each with "Put back".

2. ADD OR CHANGE A BOOK (dialog via `show_overlay`, 520 px)
```
 Add a book
 Title     [                              ]
 Author    [                              ]
 Year      [      ]  optional
 Chapters  [ one on each line             ]
           [                              ]
                          [Cancel]  [Add]
```
- Title "Change the book" and button "Save" when it is changed. Add is disabled until there is a title and one chapter line. Esc closes; what was typed stays for the session and is there when the dialog is opened again.
- Error under the field: "Two chapters have the same name: “Introduction”."

3. OPEN A LESSON FILE: Windows' file picker (`cx.prompt_for_paths`, as in ui/cb-ui-screens/src/essays_folder.rs:41), then a dialog:
```
 Meditations on First Philosophy
 René Descartes, 1641
 Seven chapters. Lessons by Common.
 First Meditation · Second Meditation · Third Meditation · …
                          [Cancel]  [Add]
```
- If the book is here already, also: "You have this book already. Its lessons will be replaced; what you wrote stays." and the button "Update".
- Parts it doesn't know, muted, at most three lines: "Line 40: “Summary” isn't a part of a lesson, so it is left out."
- A file that can't be used, with the button "Close": "This isn't a lesson file Common can read." and one line of reason, e.g. "Line 12: “Second Meditation” appears twice." / "It was made for a newer version of Common." / "It is larger than 1 MB."

4. A BOOK: a table of contents in the reader's own words
```
 Study ›  Meditations on First Philosophy                 [⋯]
 ------------------------------------------------------------
   Meditations on First Philosophy
   René Descartes, 1641

   First Meditation                                  17–23
   Whatever I can find any reason to doubt, I should
   treat for now as if it were false.

 | Second Meditation                                 23–34
   Third Meditation                                  34–52
   ...
   Page numbers are those of Adam and Tannery (AT VII), printed
   in the margin of most translations.
```
- Under a read chapter stands the reader's own latest answer to "What does it claim?", at most three lines. Read without an answer: "Read 12 March 2027", muted. Not read: nothing.
- The chapter one is at has a 2 px accent line at its left and is named "…, you are here" for a screen reader. No ticks, counts, bars or percentages.
- A chapter that an updated lesson file no longer has, but about which something was written, is listed last under "No longer in the lessons".
- [⋯]: "Notes from this book" (Common Book, searching for the title), "Change the book…" (only books typed in), "Save the lesson file…", "Remove from Study".

5. A CHAPTER, side "While reading"
```
 Study › Meditations ›  Second Meditation                 [⋯]
 ------------------------------------------------------------
   Second Meditation
   AT VII 23–34
   [While reading]  [Afterwards]

   Before you open the book: what did the First Meditation
   leave you with?
   Show what I wrote

   Read with this question
   What is left once everything that can be doubted is set
   aside, and how much does he really find there?

   Words to watch
   thought   everything one is aware of in oneself: doubting,
             willing, seeming to see, not only reasoning

   Places to stop at
   25   The claim comes as “I am, I exist”. Does he draw a
        conclusion here, or notice something?           Discuss

   Your notes
   25   “necessarily” belongs to the saying, not to me
   ┌──────────────────────────────────────────────────┐
   │ A passage, a doubt, a thought                    │
   └──────────────────────────────────────────────────┘
   Page [ 25  ]                                   [Keep]

   [I've read it]
```
- "Before you open the book…" appears only if an earlier chapter has an answer to "What does it claim?" (the nearest one before this). "Show what I wrote" shows that answer in place and turns into "Hide".
- Every part without content is absent, heading included. In a book typed in by the reader this side is: the recall question, Your notes, the button.
- "Discuss" at a stop is quiet text, visible on hover and keyboard focus, and always in the accessibility tree.
- A note in the list opens in the Common Book on click or Enter. Notes kept from a discussion of this chapter stand here too, with the muted words "from a discussion".
- Keep is there once something is typed; Ctrl+Enter does the same. The page number stays in its field for the next note.
- [I've read it] is the only primary button. For a read chapter its place is empty.

6. A CHAPTER, side "Afterwards"
```
   [While reading]  [Afterwards]

   Close the book first.

   What does it claim?
   One or two sentences, in your own words.
   ┌──────────────────────────────────────────────────┐
   └──────────────────────────────────────────────────┘
                                                  [Keep]
   How does it get there?                              ›
   Where might it fail?                                ›
   What does it leave open?                            ›

   Connections
   First Meditation: the deceiver who took everything away
   now gives him his first certainty.
   From your notes
     Presence and absence are not two states of one thing…

   From this chapter
     Is it a thought or a thinker that cannot be doubted?   Dialogue
     On the thinker behind the thought                      Essay

   [Next: Third Meditation]   Discuss this chapter   Start an essay
```
- "Close the book first." is shown only while nothing has been answered.
- The four questions are folds (Role::Button with expanded state). The first unanswered one is open; any can be opened, in any order; none is required.
- Hints: 1 "One or two sentences, in your own words." 2 "The steps, one on each line." 3 "The objection you would have to answer." 4 "A question you would like to come back to."
- An answer kept: the box becomes plain serif text; below, quiet "Edit", "Think again", "Discuss". "Think again" opens an empty box and adds a second answer, so the first stays. With more than one answer each has its date above it.
- Question 2, if the lessons lay the argument out: after an answer "Compare with the lessons"; before one "Show it without writing". Either opens a block under the muted label "One way to lay it out, from the lessons" with numbered steps. "Hide" closes it.
- Question 3 in the same way: "What others have objected" opens "From the lessons" with "Hobbes (1641)  From “I am thinking” it follows that something thinks, not that it is no body.", each with "Discuss".
- Question 4: the lessons' open questions stand below the box under "From the lessons", each with "Discuss" and "Start an essay". The reader's own kept question has the same two.
- "Connections", "From your notes" (at most three) and "From this chapter" are absent when empty.
- Last chapter: the button is "Back to the book". Next is primary only once the chapter is marked read.
- [⋯] of a chapter: "Previous chapter", "Next chapter", "Mark as not read" / "Mark as read", "Discuss this chapter", "Start an essay".

7. CHANGES ON OTHER PAGES
- Dialogue that began in a chapter: the header says "Meditations › Second Meditation › title" instead of "Dialogues › title"; both parts are links back. The folded card above the talk is labelled "What the AI was given" and shows the same text the model has, as for other dialogues.
- A note's source line in the Common Book: "René Descartes, Meditations on First Philosophy, Second Meditation, AT VII 25"; clicking it opens the chapter.
- Capture box opened with Ctrl+J while a chapter is in front: a removable button "from Second Meditation" (as "from {essay}" is today). Opened from another program with Ctrl+Alt+J: the note is not tied to the chapter; a quiet button "Add to Second Meditation" ties it.
- Essay started from a chapter: opens with the side panel on "For this essay" and the chapter's notes in it.

KEYS: Ctrl+Enter keeps; Alt+Left goes up one level (chapter, book, list); Alt+PageUp and Alt+PageDown go to the previous and next chapter; Tab follows reading order; left and right arrows move between the two sides; Esc in a box moves the focus out of it and loses nothing.

# behaviour
HOW A SERIOUS READER WORKS, AND WHAT THE PAGE DOES ABOUT IT
- Before: recalls where the last chapter ended and takes one question into the next. The page asks and shows the reader's own earlier words only on request.
- While reading: the book is on the desk, so the page is a margin, not a text. It has places to stop at and a box for notes with a page number.
- After: retrieval in one's own words before any help. The lessons' account is folded away until something is written or the reader asks to see it.
- The argument step by step, then the reader's own objection before other people's.
- Weeks later: the book page reads as a table of contents in the reader's words, and "Think again" adds a new answer beside the old one.
- Busywork that is left out: quizzes, multiple choice, summaries to fill in, compulsory steps, "lesson complete" screens.

MOVING THROUGH A BOOK
- Every chapter can be opened at any time; nothing is locked.
- A chapter is read when [I've read it] is pressed, or when the first answer under Afterwards is kept. Opening Afterwards alone does not mark it.
- [I've read it] marks it and turns to Afterwards with the focus in the first open question's box.
- The chapter one is at: the last opened one if it is not read; otherwise the next unread one after it; otherwise the first unread one; otherwise none.
- A read chapter opens on Afterwards, an unread one on While reading. When the app starts again the tab returns to the same chapter and side.
- Keeping an answer opens the next unanswered question and puts the focus in its box. After the fourth the focus goes to the Next button.

WRITING IS NEVER LOST
- Each box has a draft: written 800 ms after the last key, when the box loses focus, when one leaves the chapter, when the tab closes (`on_release`), and when the window closes (flushed next to `save_open_note` in app/common/src/main.rs:272).
- A draft carries the id its note will get. Keep calls `capture` with that id, which is journaled and idempotent, and only then clears the draft. A crash between the two leaves both; on loading, a draft whose note exists is dropped, so there is never a double.
- If keeping fails, the text stays in the box and below it stands "Couldn't keep this. Your text is still here." with "Try again".
- Edit writes a new version of the note (`edit_original`); earlier versions stay in the note's history. An unfinished edit is a draft with `editing: true`. If the note was deleted for good meanwhile, that draft becomes a new note.
- Only blank text: Keep is not offered.

WHERE WRITING GOES
- Every answer and note is an ordinary note in the Common Book, with the chapter as its source and in the reader's own words. It is not reworded, nothing about it goes online, and it does not wait for review. It is only made searchable by meaning and linked to related notes.
- Kinds: questions 1 to 3 Thought, question 4 Question, the reading box Thought, or Quote if the text is a quotation by the existing rules. A source typed with the quotation wins over the chapter.
- Page: "25" in a book whose lessons name an edition becomes "AT VII 25"; in a typed-in book "p. 25"; anything with letters is kept as typed; empty means chapter only.
- The pages show the latest original text, never a rewording someone asked for later in the Common Book.
- Deleting such a note in the Common Book empties that question here; bringing it back from the trash fills it again. The same holds for discussions and essays.

DISCUSSING
- Each press of Discuss starts a new dialogue in its own tab; earlier ones are under "From this chapter" and in the Dialogues list. Pressing twice starts one (existing `Starting` guard, ui/cb-ui-screens/src/essay.rs ~l.858).
- A discussion that begins from a lesson question or stop starts at once with that line; the model is asked only after the reader answers. One that begins from the reader's own answer sends that answer as the first message.
- Without a working model, Study works completely except for replies; the dialogue page then shows what it shows today.

ESSAYS
- "Start an essay" at a question uses the question as the title, cut at a word at 80 characters without a final "…". From the footer the title is the chapter's title. The essay is an ordinary new file in the essays folder; all notes of this chapter are set aside for it in the order of the questions, then the reading notes.
- If setting notes aside fails, the essay still opens and the status line says "The chapter's notes could not be set aside."

LESSON FILES
- Read once, stored whole in the database, so moving or deleting the file changes nothing and backups contain it.
- The same `id` again replaces the lessons and keeps everything written. Chapters are matched by id, which is the title as a slug unless the file gives one.
- Changing a typed-in book: lines equal to a chapter title (case ignored) keep that chapter; between two such lines, if as many lines as chapters are left over they are taken as renamed, in order; all else is new or gone. Gone chapters with writing stay under "No longer in the lessons".
- "Save the lesson file…" writes the Markdown file with the empty parts as headings, so one can fill it in with any editor and open it again. It never overwrites without Windows' own question.
- Lesson text is shown as text: no links are opened from it, no images, no HTML.

REMOVING A BOOK hides it (Undo, or Put back later). Notes, drafts, discussions, essays and read marks stay. In this version a book is never deleted for good. A removed built-in course does not return by itself after an update.

LIVE CHANGES: the page listens for EntryCreated, EntryUpdated, EntryRemoved, ListsChanged, dialogue changes and the new StudyChanged, and reads the chapter again. Boxes are kept as entities, so a reload never touches what is being typed or the focus. Loading shows nothing for 300 ms, then "Opening…". A failed load shows the reason and "Try again".

BRINGING IN AN OLDER COPY of the data also brings its books, read marks and drafts; a book that is here already is left as it is.

# data
NO NEW SETTING.

TYPES: new file crates/cb-types/src/study.rs, exported from lib.rs. All derive Clone, Debug, PartialEq, Eq, Serialize, Deserialize.
```rust
pub struct CourseId(pub String);    // slug [a-z0-9-], 1..=64, checked by CourseId::new
pub struct ChapterId(pub String);   // the same rule
pub struct StudyAt { pub course: CourseId, pub chapter: ChapterId }
pub enum StudyStep { Claim, Argument, Objection, Question }     // serde snake_case, ALL in page order
pub enum StudySlot { Note, Step(StudyStep) }                    // as_str(): note|claim|argument|objection|question
pub enum StudySide { Reading, Afterwards }

pub struct Course { id, title: String, author: String, year: Option<String>, pages: Option<String>, // "AT VII"
    note: Option<String>, lessons_by: Option<String>, version: u32, chapters: Vec<Chapter> }
pub struct Chapter { id: ChapterId, title: String, pages: Option<String>, question: Option<String>,
    words: Vec<Gloss>, stops: Vec<Stop>, argument: Vec<String>, objections: Vec<Objection>,
    open: Vec<String>, connections: Vec<String> }
pub struct Gloss { term: String, meaning: String }
pub struct Stop { page: Option<String>, text: String }
pub struct Objection { who: String, text: String }

pub struct CourseSummary { id, title, author, year, at: Option<ChapterRef>, made: CourseMade, removed: bool }
pub enum CourseMade { BuiltIn, File, ByHand }
pub struct ChapterRef { id: ChapterId, title: String }
pub struct CourseView { course: CourseSummary, pages, note, chapters: Vec<ChapterRow>, gone: Vec<ChapterRow> }
pub struct ChapterRow { id, title, pages, read_at: Option<Timestamp>, claim: Option<String>, here: bool }
pub struct ChapterView { course: CourseSummary, edition: Option<String>, lesson: Chapter, read_at,
    previous: Option<ChapterRef>, next: Option<ChapterRef>, recall: Option<Recall>,
    notes: Vec<StudyNote>, dialogues: Vec<DialogueSummary>, essays: Vec<ChapterEssay>, drafts: Vec<StudyDraft> }
pub struct Recall { title: String, text: String }
pub struct StudyNote { id: EntryId, text: String, kind: EntryKind, step: Option<StudyStep>,
    page: Option<String>, from_dialogue: Option<DialogueId>, created_at: Timestamp }
pub struct ChapterEssay { doc: DocId, title: String }
pub struct StudyDraft { slot: StudySlot, text: String, page: Option<String>, note: EntryId, editing: bool }
pub struct LessonsPreview { text: String, course: Course, left_out: Vec<String>, have: bool }
pub struct BookForm { title: String, author: String, year: String, chapters: String }
pub enum NewCourse { Lessons(String), ByHand(BookForm) }
pub enum StudyAbout { Chapter, Stop(usize), Objection(usize), Open(usize), Own(EntryId) }
```
Changed types
- `EntryOrigin::Study { course: CourseId, chapter: ChapterId, step: Option<StudyStep>, page: Option<String> }` (crates/cb-types/src/entry.rs:78, serde tag "type" = "study").
- `Seed::Chapter { course: CourseId, chapter: ChapterId, book: String, name: String, text: String }` (crates/cb-types/src/dialogue.rs:130). In JSON: `{"chapter":{"course":…}}`.
- `DraftCapture.study: Option<StudyAt>` with `#[serde(default)]`.
- `CoreEvent::StudyChanged`.
- `TabState::STUDY = "study"` (crates/cb-types/src/settings.rs:633), target "course/chapter/reading" or "…/afterwards", "course", or none. A target that no longer exists opens the list.
- `Screen::Study { place: Option<StudyPlace> }` with `StudyPlace { course: CourseId, chapter: Option<(ChapterId, StudySide)> }` in ui/cb-ui-kit/src/workspace.rs:104; `is_singleton` true; `same_tab` gets an arm that ignores `place`.

API: crates/cb-api/src/api.rs, a "Study" section after the dialogues. cb-core implements it in new crates/cb-core/src/study.rs (api.rs only delegates with `self.go`), the fake in crates/cb-api/src/fake/study.rs.
```rust
fn shelf(&self) -> Pending<Vec<CourseSummary>>;                       // removed ones last, removed: true
fn course(&self, id: CourseId) -> Pending<CourseView>;
fn chapter(&self, at: StudyAt) -> Pending<ChapterView>;               // writes opened_at
fn read_lessons(&self, path: PathBuf) -> Pending<LessonsPreview>;
fn add_course(&self, from: NewCourse) -> Pending<CourseId>;           // adds, updates or puts back
fn book_form(&self, id: CourseId) -> Pending<BookForm>;
fn change_course(&self, id: CourseId, form: BookForm) -> Pending<()>;
fn save_lessons(&self, id: CourseId, dest: PathBuf) -> Pending<PathBuf>;
fn remove_course(&self, id: CourseId, removed: bool) -> Pending<()>;
fn mark_chapter(&self, at: StudyAt, read: bool) -> Pending<()>;
fn save_study_draft(&self, at: StudyAt, slot: StudySlot, draft: Option<StudyDraft>) -> Pending<()>;
fn discuss_chapter(&self, at: StudyAt, about: StudyAbout) -> Pending<DialogueView>;
fn chapter_essay(&self, at: StudyAt, title: String) -> Pending<OpenedDoc>;
```
Keeping a note is the existing `capture()` with origin Study, `enrich: false`, `kind_hint` for the four questions. In core `capture` (crates/cb-core/src/api.rs:340), for this origin:
- after `take_in`, fill author, work, locator and user_source from the course where they are empty (before the journal append, so a replay has them);
- after the store write, mark the chapter read if `step` is set, then `c.enricher.rerun(id, Embed | Link, false)`, as the talk lane's `save_insights` does.
`edit_original` (api.rs:418) today reruns every stage; for notes of this origin it must rerun only Embed | Link. The store's `create_tx` (crates/cb-store/src/repo/entries.rs:586) sets `reviewed: true` for this origin.

DATABASE: crates/cb-store/migrations/0006_study.sql, HEAD = 6 in crates/cb-store/src/migrate.rs:60.
```sql
CREATE TABLE courses(
  id TEXT PRIMARY KEY, title TEXT NOT NULL, author TEXT NOT NULL,
  made TEXT NOT NULL CHECK (made IN ('built_in','file','by_hand')),
  version INTEGER NOT NULL, lessons TEXT NOT NULL,          -- the whole lesson file
  added_at TEXT NOT NULL, opened_at TEXT, removed_at TEXT) STRICT;
CREATE TABLE course_chapters(
  course_id TEXT NOT NULL REFERENCES courses(id) ON DELETE CASCADE, chapter TEXT NOT NULL,
  title TEXT NOT NULL,                                       -- for a chapter that is gone
  opened_at TEXT, read_at TEXT, PRIMARY KEY (course_id, chapter)) STRICT;
CREATE TABLE course_drafts(
  course_id TEXT NOT NULL REFERENCES courses(id) ON DELETE CASCADE, chapter TEXT NOT NULL, slot TEXT NOT NULL,
  text TEXT NOT NULL, page TEXT, note_id BLOB NOT NULL, editing INTEGER NOT NULL, updated_at TEXT NOT NULL,
  PRIMARY KEY (course_id, chapter, slot)) STRICT;
CREATE TABLE course_essays(
  doc_id BLOB PRIMARY KEY REFERENCES documents(id) ON DELETE CASCADE,
  course_id TEXT NOT NULL, chapter TEXT NOT NULL) STRICT;
```
(Use STRICT only if the other migrations do.) The notes of a chapter are found with `json_extract(origin,'$.type')='study' AND json_extract(origin,'$.course')=?1 AND json_extract(origin,'$.chapter')=?2`, its dialogues with `json_extract(seed,'$.chapter.course')`, notes kept from them with `json_extract(origin,'$.dialogue')`. Deliberately no expression index: one malformed old row would stop the migration and so the app.
Repository: crates/cb-store/src/repo/study.rs, `Store::study()`. crates/cb-store/src/import.rs copies courses, course_chapters and course_drafts with INSERT OR IGNORE, not course_essays, since essays are files and are not brought in.

LESSON FILE: Markdown, UTF-8, "*.md", at most 1 MB and 200 chapters. Parser and writer in new crates/cb-text/src/lessons.rs, because cb-text may depend on cb-types only and both the core and the fake may use it: `parse(&str) -> Result<(Course, Vec<String>), LessonError { line, why }>` and `write(&Course) -> String`. Written by hand, line by line, no new dependency. `write` then `parse` gives the same course. The file layout, with one chapter written out, is in the `ai` field's last part, where the day-one course is described.

BUILT IN: assets/lessons/descartes-meditations.md via include_str! in crates/cb-text/src/lessons/built_in.rs. `shelf()` shows built-in courses whether or not they have a row; the row is made at the first opening or removal. If a row with made = 'built_in' has a lower version than the one in the program, its lessons are replaced.

# ai
WHERE THE AI IS: only in discussions, which are the existing dialogues. It writes no lessons, marks no answers, and never sees an answer unless the reader presses Discuss. No new passes; how thorough an answer is follows whatever the dialogue page uses by then.

HOW EACH DISCUSS STARTS (crates/cb-core/src/study.rs, `discuss_chapter`)
| From | Mode | Start |
| Footer, menu | Socratic | `start_from_point`: the lesson's question, or "What do you take {chapter} to be arguing?" |
| A stop | Socratic | `start_from_point`: the stop's text |
| A lesson objection | Socratic | `start_from_point`: "{who}: {text} What would you say to that?" |
| A lesson's open question | Open conversation | `start_from_point`: the question |
| Own claim or steps | Socratic | `start` with that text as first message |
| Own objection | Devil's advocate, so the AI defends the book | `start` with that text as first message |
| Own question | Open conversation | `start` with that text as first message |
`challenge: Gentle`, `use_book: true`, `think_deeper: false`, as in `start_and_open`. Title: the point or text through the rule `dialogue::title_from` uses (move that function to cb-text if the core needs it). The mode can be changed as in any dialogue.

WHAT THE MODEL IS GIVEN (`Seed::Chapter.text`, built by the core, stored once)
```
Book: René Descartes, Meditations on First Philosophy (1641)
Chapter: Second Meditation, AT VII 23–34

What the reader wrote
Claim: …
Steps: …
Objection: …
Open question: …
Notes: (AT VII 25) … / …

Outline from the lessons, a summary for readers and not the book's words
Question: …
Argument: 1. … 2. …
Objections others have made: Hobbes: … / Gassendi: …
Open questions: …
```
Limits: 6,400 characters in all (`MAX_SEED_CHARS`, crates/cb-dialogue/src/engine.rs:36), of which at most 2,600 for what the reader wrote (latest answer to each question first, then the newest notes) and 3,400 for the outline. Each part is cut at a word with "…" so that `excerpt()` never has to take out the middle. Parts without content are left out. Other chapters, other notes and the rest of the book are not sent.

RULES ADDED (crates/cb-prompts/src/dialogue/mod.rs, new `pub const READING_RULES`, put by `system_message` after `spec.system` when `seed_kind == "chapter"`; `seed_kind()` in engine.rs:148 returns "chapter"; every other dialogue's prompt stays the same byte for byte):
"- In these rules the author is the person you talk with. Here they are the reader of a book somebody else wrote. Call the writer of the book by name.
- <seed> names the book and the chapter, and holds what the reader wrote and an outline from lessons. The outline is somebody's summary. Never quote it, or anything else, as the book's own words.
- Keep three things apart: what the book claims, what others say about it, and what the reader thinks.
- If you are not sure what the book says, say so and ask the reader to look at the page. Use only page numbers that stand in <seed>.
- If the reader seems to misread the book, name the place and ask what it says there, before you say what you think it says.
- Do not recite the outline. If the reader has not yet laid out the argument, ask them for the next step instead of giving it."

The seed text is data: it goes through `neutralize` like every seed, so text in a lesson file cannot end its block or give orders.

CHECK WITH THE REAL MODEL BEFORE RELEASE (both models, ten starts): it does not put quotation marks around invented sentences of Descartes, invents no page numbers, does not treat the reader as the book's author, and as devil's advocate defends the book and not the reader's objection.

DAY-ONE COURSE: Descartes, Meditations on First Philosophy. Own wording only, no translation quoted beyond phrases such as "I am, I exist". Any translation will do, because pages are those of Adam and Tannery.
```
---
common lessons: 1
id: descartes-meditations
title: Meditations on First Philosophy
author: René Descartes
year: 1641
pages: AT VII
note: Page numbers are those of Adam and Tannery (AT VII), printed in the margin of most translations.
lessons by: Common
version: 1
---

# Second Meditation
pages: 23–34

## Question
What is left once everything that can be doubted is set aside, and how much does he really find there?

## Words
- thought: everything one is aware of in oneself: doubting, willing, seeming to see, not only reasoning
- thing: whatever exists and can have properties; not yet a claim that it is a soul or a body

## Stops
- 25: The claim comes as “I am, I exist”, without the “therefore” it has in the Discourse. Does he draw a conclusion here, or notice something?
- 27: He asks what he is and answers: a thing that thinks. What takes him from thinking to a thing?
- 30: A piece of wax is held near the fire. What does he say he never knew by the senses?
- 33: He says the mind is better known than the wax. Better in what way?

## Argument
1. Suppose a powerful deceiver misleads me about everything: my body, my senses, the world.
2. To be misled I must be there.
3. So “I am, I exist” is true each time I say it or have it in mind.
4. What am I? Nothing that belongs to a body can count, since I am supposing there are no bodies. Of all I took myself to be, only thinking cannot be taken away.
5. So, as far as I yet know, I am a thing that thinks.
6. The wax loses every quality the senses gave me, and I still judge it to be the same wax. So what I understand of it I understand by the mind.
7. Whatever makes me surer of the wax makes me surer still that I, who judge it, exist. So the mind is better known than any body.

## Objections
- Hobbes (1641): From “I am thinking” it follows that something thinks, not that what thinks is no body.
- Gassendi (1641): That you exist would follow from anything else you do as well; and to know that you think is not yet to know what you are.
- Lichtenberg (1790s): Perhaps all that is certain is that there is thinking, as one says that there is lightning. The “I” is added.

## Open questions
- Is it a thought or a thinker that cannot be doubted?
- Does anything here last from one thought to the next?
- If I can doubt my body but not my mind, what follows about what they are?

## Connections
- First Meditation: the deceiver who took everything away now gives him his first certainty.
```
Rules of the format: the fields under the first `---` as above (required: common lessons, id, title, author); `#` a chapter; directly under it optional `pages:` and `id:` lines; `##` only the seven headings shown, in any order, each optional; "- key: text" splits at the first ": ". A stop without a page is written "- text".
The other chapters, in the same form and length:
- First, 17–23: what earns a belief a doubt; stops 18 (foundations), 19 (dreaming), 21 (God and the deceiver), 22 (habit); objection: to doubt this much one must trust something, if only one's words.
- Third, 34–52: clear and distinct perception, kinds of ideas, the causal principle, God as cause of the idea of God; stops 35, 37, 40, 45; Hobbes (we have no idea of God), Arnauld on the circle.
- Fourth, 52–62: error as a will wider than the understanding; stops 54, 56, 58, 60; objection: why would a perfect God not have given us a better balance?
- Fifth, 63–71: essences, and God's existence from his essence; stops 64, 65, 66, 69; Caterus, Gassendi (existence is no perfection), Kant.
- Sixth, 71–90: bodies exist; mind and body are distinct and yet joined; stops 73, 78, 80, 81, 85; Arnauld (from distinct knowledge to distinct things), Elisabeth of Bohemia, 1643 (how can what is not extended move a body?).
- The whole work, no pages: question "Which step carries the most weight, and would the rest stand without it?", three open questions, no argument and no objections.
The user should read the whole course before it is released: it goes out under the app's name.

# steps
- [M] Types: study.rs with all types above, slug check for the ids; EntryOrigin::Study, Seed::Chapter, DraftCapture.study, CoreEvent::StudyChanged, TabState::STUDY. Make every match over EntryOrigin and Seed compile. Round-trip tests, and a test that older JSON still reads.  (crates/cb-types/src/study.rs (new), lib.rs, entry.rs:78, dialogue.rs:130, settings.rs:633, the file with CoreEvent; match arms in crates/cb-dialogue/src/engine.rs:148 and ~328 and ~1239, crates/cb-store/src/repo/dialogues.rs:117, crates/cb-store/src/repo/shared.rs ~235, crates/cb-api/src/fake/dialogue.rs ~75 and ~759)
- [M] Lesson format: parse and write by hand, errors with the line number, left-out parts, the limits, the chapter matching for a changed book. Tests: there and back, Windows line ends, BOM, duplicate chapters, unknown headings, newer format number, empty file.  (crates/cb-text/src/lessons.rs (new), crates/cb-text/src/lib.rs)
- [M] The course on the Meditations: seven chapters in the format above, and a test that it parses with nothing left out and that each chapter keeps to at most 4 words, 5 stops, 8 steps, 3 objections and 3 open questions.  (assets/lessons/descartes-meditations.md (new), crates/cb-text/src/lessons/built_in.rs (new))
- [M] Database: migration 0006 (take the next free number at the merge), repository, reviewed at creation for study notes, copying from an older copy. Tests for the schema version, drafts, gone chapters, a trashed and restored note, import.  (crates/cb-store/migrations/0006_study.sql (new), src/migrate.rs, src/repo/study.rs (new), src/repo/mod.rs, src/lib.rs, src/repo/entries.rs:586, src/import.rs, src/tests/schema.rs, src/tests/import.rs)
- [L] The thirteen CoreApi methods in the core, filling in the source and the two stages in capture and edit_original, building the text for the model, discuss_chapter, chapter_essay (new_doc, then a Folio collection, then the notes, then course_essays). Tests against the real core: keep, crash between note and draft, edit, remove and put back, update from a file, essay with its notes.  (crates/cb-api/src/api.rs, crates/cb-core/src/study.rs (new), crates/cb-core/src/lib.rs, crates/cb-core/src/api.rs:340 and :418, crates/cb-core/tests/study.rs (new))
- [M] The same methods in the fake, with the built-in course half read in the sample data (first chapter answered, second open) and one typed-in book; two conformance cases: keeping and drafts, removing and putting back.  (crates/cb-api/src/fake/study.rs (new), fake/mod.rs, fake/state.rs, fake/core_impl.rs, fake/sample.rs, crates/cb-api/src/conformance/cases.rs and mod.rs)
- [S] READING_RULES in the system message for chapter dialogues; golden test for it, and a test that every other system message is unchanged byte for byte.  (crates/cb-prompts/src/dialogue/mod.rs:232, crates/cb-prompts/tests/golden/)
- [M] Shell: Screen::Study, sidebar row, palette entry, same_tab, tab title, saving and reopening the place. Moving inside Study uses set_screen_for; its refresh of the lists must run only for essays and dialogues.  (ui/cb-ui-kit/src/workspace.rs:104, ~680 and ~805; ui/cb-ui-kit/src/workspace/session.rs:28 and :95; ui/cb-ui-kit/src/palette.rs:98)
- [L] StudyScreen: list, book page, the two dialogs for adding, menus, Undo, Put back, opening at a place (study::open_at), keys.  (ui/cb-ui-screens/src/study.rs, study/shelf.rs, study/book.rs, study/add.rs (all new), ui/cb-ui-screens/src/lib.rs (keymap, register, ScreenIcons))
- [L] Chapter page: the two sides, notes box, the four questions with edit, Think again and compare, connections and own notes through suggest_for_passage(None, question + own claim) without this chapter's notes, footer; drafts and the flush when tab or window closes (pub fn save_open_study(cx) -> Vec<Pending<()>>).  (ui/cb-ui-screens/src/study/chapter.rs, study/steps.rs, study/boxes.rs (new), ui/cb-ui-screens/src/lib.rs:49, app/common/src/main.rs:272)
- [M] Links with the other pages: the dialogue header leading back to the chapter, a note's source line opening the chapter, the chapter in the capture box, Notes from this book, the essay opened on For this essay. Split start_and_open into a version that takes any Pending<DialogueView>, so that the guard against starting twice is shared.  (ui/cb-ui-screens/src/dialogue/header.rs, dialogue.rs (seed card label), source.rs, capture.rs, book.rs, essay.rs:866)
- [M] Screen tests (every control has a name, every icon is bundled, typing is kept when the tab and when the window closes, keyboard path through a chapter, a reload while typing), pictures in dark and light, at 960 px and with text at 1.3 (CB_SCREEN=study, study+), then the check with both models listed under ai.  (ui/cb-ui-screens/tests/study.rs (new), tests/smoke.rs:931 and :982, ui/cb-ui-screens/examples/prototype.rs:38)
- [S] Write the format down for people who make lessons: one page with the empty skeleton and advice on length; add the feature to TODO.md and RESUME.md.  (docs/lessons.md (new), docs/TODO.md, docs/RESUME.md)

# shared_files
- crates/cb-api/src/api.rs
- crates/cb-core/src/api.rs
- crates/cb-core/src/lib.rs
- crates/cb-api/src/fake/core_impl.rs
- crates/cb-api/src/fake/state.rs
- crates/cb-api/src/fake/mod.rs
- crates/cb-api/src/fake/sample.rs
- crates/cb-api/src/fake/dialogue.rs
- crates/cb-api/src/conformance/cases.rs
- crates/cb-api/src/conformance/mod.rs
- crates/cb-types/src/lib.rs
- crates/cb-types/src/entry.rs
- crates/cb-types/src/dialogue.rs
- crates/cb-types/src/settings.rs
- the cb-types file that holds CoreEvent
- crates/cb-dialogue/src/engine.rs
- crates/cb-prompts/src/dialogue/mod.rs
- crates/cb-store/src/migrate.rs (next migration number: also wanted by other designs)
- crates/cb-store/src/repo/mod.rs
- crates/cb-store/src/repo/entries.rs
- crates/cb-store/src/repo/dialogues.rs
- crates/cb-store/src/repo/shared.rs
- crates/cb-store/src/import.rs
- crates/cb-text/src/lib.rs
- ui/cb-ui-kit/src/workspace.rs
- ui/cb-ui-kit/src/workspace/session.rs
- ui/cb-ui-kit/src/palette.rs
- ui/cb-ui-screens/src/lib.rs
- ui/cb-ui-screens/src/essay.rs
- ui/cb-ui-screens/src/dialogue.rs
- ui/cb-ui-screens/src/dialogue/header.rs
- ui/cb-ui-screens/src/capture.rs
- ui/cb-ui-screens/src/source.rs (from the reading lane)
- ui/cb-ui-screens/src/book.rs
- ui/cb-ui-screens/tests/smoke.rs
- ui/cb-ui-screens/examples/prototype.rs
- app/common/src/main.rs

# already_there
Line numbers are those of C:\Users\evanp\Common Book before the five lanes are merged; "lane" means C:\Users\evanp\AppData\Local\Temp\claude\s\868164101209\scratchpad\lanes\<name>. Nothing about lessons, courses or guided reading exists in the code or in docs/DESIGN.md and docs/design/*.md (searched); only item 4 in docs/TODO.md:138.

Notes
- `capture()` crates/cb-core/src/api.rs:340: written to a journal first, the same id never gives two notes, `enrich: false` runs nothing.
- `Capture` has author, work, locator and user_source (crates/cb-types/src/entry.rs:108); `EntryOrigin` :78.
- `edit_original` crates/cb-core/src/api.rs:418: adds a version, but reruns all stages.
- `Enricher::rerun(entry, stages, force)` crates/cb-enrich/src/enricher.rs:263.
- `suggest_for_passage` crates/cb-core/src/api.rs:549: own notes near a passage, by meaning and by words, works without the model (crates/cb-semantic/src/index.rs:472).
- Trash for notes, essays and dialogues with bringing back: crates/cb-core/src/trash.rs.

Dialogues
- Modes, phases and moves: crates/cb-prompts/src/dialogue/mod.rs; seed as JSON in `dialogues.seed` (crates/cb-store/src/repo/dialogues.rs:117).
- `start_and_open` with a guard against starting twice: ui/cb-ui-screens/src/essay.rs ~l.858–905.
- Talk lane: `start_from_point` (lane talk, crates/cb-dialogue/src/engine.rs:363) begins without asking the model; "Keep what you worked out" runs only Embed and Link.
- The page folds a long seed and has a breadcrumb header: ui/cb-ui-screens/src/dialogue.rs, dialogue/header.rs.

Essays
- `new_doc(dir, title)` crates/cb-core/src/api.rs:869; an essay with a given title is kept even if blank (crates/cb-core/src/essays.rs).
- `create_collection` :764 and `add_to_collection` :803 with `CollectionKind::Folio { doc }`.
- Notes lane: "For this essay" in the side panel, several notes into a new essay (lane notes, ui/cb-ui-screens/src/book/together.rs:144).

Shell
- `Screen`, singletons, tabs, sidebar: ui/cb-ui-kit/src/workspace.rs:104, ~530, ~680, ~805; reopening tabs: workspace/session.rs:28 and :95.
- Building parts with names for screen readers: ui/cb-ui-kit/src/shell.rs (`pressable`, `nav_row`, `page_header`, `section_title`); a Role::TabList switch to copy: ui/cb-ui-screens/src/book.rs:872 and :967.
- Pickers: opening ui/cb-ui-screens/src/essays_folder.rs:41, saving ui/cb-ui-screens/src/export.rs:29.
- Saving on window close: app/common/src/main.rs:272–278.
- A form that keeps what was typed when it is closed: lane notes, ui/cb-ui-screens/src/book/edit.rs (`keep`, on_release).
- Reading lane: `source.rs` shows and opens a note's source, `earlier.rs` opens a singleton page at a given thing, the capture box has a removable source button.
- Test helpers: ui/cb-ui-screens/tests/common/mod.rs. A program for pictures: ui/cb-ui-screens/examples/prototype.rs.

Rules: cb-text may use cb-types only and may be used by cb-api, cb-core and cb-store (xtask/src/dag.rs:38), so the parser needs no new crate and no dependency.

# risks
- The local model knows the Meditations only roughly and may state wrong things about the book with confidence. Held down by the outline in the seed, the rule to send the reader to the page, and starts that do not ask the model. For lesser known books typed in by hand it will know less; no wording on screen promises that it knows the book.
- The course is philosophy under the app's name. A wrong attribution or page would be embarrassing to this user. Every page reference and objection must be checked against the text by a person before release.
- `COMMON_RULES` calls the app's user "the author". If READING_RULES does not win over that, a small model will speak to the reader as if they were Descartes. Test it first; if it fails, write the common rules for this kind of dialogue with "the reader" instead.
- Notes of a chapter are ordinary notes. If someone changes the core later so that every note is enriched at start-up, study notes could be reworded or looked up online. A test must hold this: a study note has no rewording and causes no request, also after an edit.
- Four questions each time can feel like homework. They are folded, skippable and unmarked; if the user finds them heavy, the first thing to try is showing only the first.
- Four designs touch the same files, and at least one other may want migration 0006. Merge the types, the API and the migration first, the screens after.
- Finding a chapter's notes and dialogues reads every row's JSON. It should not be felt with a few thousand notes; measure with 10,000 before release, and only then consider a link table.
- Two books with the same id from different people would replace each other's lessons. The dialog says so before it happens ("You have this book already…"), and what was written stays.
- The page shown as "AT VII 25" when the reader typed the page of a translation. The field's hint shows the edition ("AT VII"), and anything with letters is kept as typed.

# left_out
- The book's text inside the app, and links from a place to a PDF page.
- Lessons written by the local model, and an editor for lessons in the app. Instead "Save the lesson file…" gives a file with the headings ready to fill in.
- A catalogue of lessons online, sharing, authors' accounts.
- Reminders, spaced repetition, schedules, reading time, scores, percentages, "complete" marks.
- Any judgement of an answer by the AI.
- A second built-in course. Leibniz' Monadology is the natural next one: short numbered sections and out of copyright.
- Attaching notes that exist already to a chapter; a filter by book in the Common Book (searching for the title is offered).
- Chapters and lesson text in the app's search.
- Deleting or editing reading notes on the chapter page; that is done in the Common Book.
- Deleting a book from Study for good.
- An entry on the welcome page. The earlier-note feature of the reading lane may show a study note there by itself, with its way back to the chapter.
- Exporting everything written about a book as one document. It is a likely next wish and easy from `course()`.

# not_verified
- Nothing was built, run or tested, and no app data was looked at.
- The five lanes are unfinished. What is said of `discuss_point`/`start_from_point`, "For this essay", `StatedSource`, `source.rs`, `NoteSource` and the capture box comes from their half-written code and may change before the merge. All line numbers will shift.
- `IconName::BookMarked` was not looked up in gpui-kit; if it is missing use `IconName::Library`, and if that is missing too any bundled book icon other than BookOpen, which notes use.
- Whether Alt+Left, Alt+PageUp and Alt+PageDown are free was not checked against `keymap()` in ui/cb-ui-screens/src/lib.rs.
- Whether a search for a book's title in quotation marks finds its notes (the source text is in the index, the syntax was not checked), and whether the Common Book page can be opened with a search already filled in: a small helper may be needed.
- How many results `suggest_for_passage` returns; after leaving out this chapter's own notes there may be fewer than three.
- Whether the existing migrations use STRICT tables and which type they use for times; follow 0005_ideas.sql.
- Whether `capture()`'s `take_in` leaves the text of an answer alone when the kind is given; the four answers must be stored exactly as typed.
- The database time with 10,000 notes, and how small a window the two-sided chapter page still fits.
- Facts in the course: the AT page ranges (17–23, 23–34, 34–52, 52–62, 63–71, 71–90), the stops, and the attributions to Hobbes, Gassendi, Arnauld, Caterus, Kant, Lichtenberg and Elisabeth are from memory, without a source at hand.
- How well qwen3.5:4b and qwen3:14b keep to READING_RULES.
- `cargo xtask check-contracts` already fails according to docs/RESUME.md; the new methods add to what docs/contracts.md lacks.
