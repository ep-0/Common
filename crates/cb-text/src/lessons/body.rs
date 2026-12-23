//! The part of a lesson file below its top: chapters, the ideas in them, and what is said about each. Headings and
//! labels at the beginning of a line give the order; what stands between two of them belongs to the first.

use cb_types::{Chapter, Connection, Course, Idea, LessonCheck, LessonDocument, LessonQuestion, LessonVideo, Objection, Term};

use super::link::{self, Link};
use super::passage::{passage, place};
use super::tidy::{Block, Left, blocks, escape, plain, tidy};
use super::{Line, Problems, checked_id, slug};

const MOST_CHAPTERS: usize = 200;
const MOST_IDEAS: usize = 40;
const MOST_QUESTIONS: usize = 12;
const MOST_POINTS: usize = 8;
const MOST_TERMS: usize = 60;
const MOST_VIDEOS: usize = 20;
const MOST_DOCUMENTS: usize = 12;
const MOST_TOPICS: usize = 20;
const MOST_CHECKS: usize = 12;

const TITLE: usize = 200;
const TEXT: usize = 2_500;
const QUESTION: usize = 400;
const POINT: usize = 240;
const HINT: usize = 300;
const AGAINST: usize = 600;
const PASSAGE: usize = 400;
const GOAL: usize = 300;
const ANSWER: usize = 1_200;

/// What the lines being read belong to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    About,
    Part,
    Place,
    Goal,
    Watch,
    Read,
    Topics,
    Argument,
    Text,
    Passage,
    Question,
    Covers,
    Hint,
    Misreading,
    Objection,
    Reply,
    Terms,
    Connects,
    Essays,
    /// Under "Check yourself", before its first question.
    Check,
    CheckQuestion,
    CheckAnswer,
    CheckHint,
    /// After a label in the wrong place. That was said; its lines would only make more to say.
    Misplaced,
    /// Under a heading Common doesn't know, where labels mean nothing either.
    Unknown,
}

impl Field {
    /// The label as it is written in the file.
    fn label(self) -> &'static str {
        match self {
            Field::Part => "Part:",
            Field::Place => "Place:",
            Field::Goal => "Goal:",
            Field::Watch => "Watch:",
            Field::Read => "Read:",
            Field::Topics => "Topics:",
            Field::Text => "Text:",
            Field::Passage => "Passage:",
            Field::Question | Field::CheckQuestion => "Question:",
            Field::CheckAnswer => "Answer:",
            Field::Covers => "A good answer covers:",
            Field::Hint | Field::CheckHint => "Hint:",
            Field::Misreading => "Misreading:",
            Field::Objection => "Objection:",
            Field::Reply => "Reply:",
            _ => "",
        }
    }

    /// `at` is where the label stands: under "Check yourself" some mean something else, and those that came later mean
    /// nothing in an idea, where an older file may have a sentence that begins like one.
    fn named(label: &str, at: Within) -> Option<Field> {
        Some(match label {
            "question" | "questions" if at == Within::Check => Field::CheckQuestion,
            "answer" | "answers" if at == Within::Check => Field::CheckAnswer,
            "hint" | "hints" if at == Within::Check => Field::CheckHint,
            "part" if at != Within::Idea => Field::Part,
            "goal" if at != Within::Idea => Field::Goal,
            "watch" | "to watch" if at != Within::Idea => Field::Watch,
            "topics" if at != Within::Idea => Field::Topics,
            "place" => Field::Place,
            "read" | "to read" => Field::Read,
            "text" => Field::Text,
            "passage" | "passages" => Field::Passage,
            "question" | "questions" => Field::Question,
            "a good answer covers" | "good answer covers" | "a good answer" | "good answer" => Field::Covers,
            "hint" | "hints" => Field::Hint,
            "misreading" | "misreadings" => Field::Misreading,
            "objection" | "objections" => Field::Objection,
            "reply" | "replies" => Field::Reply,
            _ => return None,
        })
    }
}

/// What the lines being read stand in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Within {
    Chapter,
    Idea,
    Check,
}

/// Labels that are often written instead of ours. What follows them would otherwise quietly end up in the wrong place.
const NOT_OURS: [&str; 14] = [
    "answer", "answers", "points", "key points", "key point", "key idea", "summary", "quote", "quotation", "explanation",
    "example", "discussion", "response", "context",
];

/// What a heading under a chapter begins.
enum Part<'a> {
    Argument,
    Idea(&'a str),
    Terms,
    Connects,
    Essays,
    Check,
}

impl<'a> Part<'a> {
    fn of(heading: &'a str) -> Option<Part<'a>> {
        let name = heading.trim_end_matches([':', '.', ' ']).to_lowercase();
        match name.as_str() {
            "argument" | "the argument" | "arguments" => return Some(Part::Argument),
            "terms" | "term" => return Some(Part::Terms),
            "connects with" | "connects to" | "connections" => return Some(Part::Connects),
            "essay questions" | "essay question" => return Some(Part::Essays),
            "check yourself" | "check" | "checks" | "self-check" => return Some(Part::Check),
            "idea" => return Some(Part::Idea("")),
            _ => {}
        }
        // "Idea: A title", also "Idea 2: A title" and "Idea - A title".
        let rest = heading.get(..4).filter(|i| i.eq_ignore_ascii_case("idea")).map(|_| &heading[4..])?;
        let rest = rest.trim_start().trim_start_matches(|c: char| c.is_ascii_digit()).trim_start();
        let title = rest.strip_prefix([':', '\u{FF1A}', '-', '\u{2013}', '\u{2014}', '.'])?;
        Some(Part::Idea(title.trim()))
    }
}

struct Body<'p> {
    problems: &'p mut Problems,
    title: Option<String>,
    about: String,
    /// Each with its line, and whether the file gives its id.
    chapters: Vec<(Chapter, u32, bool)>,
    /// The line of each idea of the last chapter, and whether the file gives its id.
    ideas: Vec<(u32, bool)>,
    /// The connections that name a chapter: which one of which chapter, and its line.
    links: Vec<(usize, usize, u32)>,
    /// Under "Check yourself", and the line of its last question that has no answer yet.
    checking: bool,
    asked: Option<u32>,
    /// "Read:" stood before "Watch:" in this chapter.
    read_first: bool,
    field: Field,
    /// The lines of the field so far.
    raw: String,
    /// The line the field begins in; 0 when it has been taken over.
    at: u32,
}

pub(super) fn read(lines: &[Line<'_>], course: &mut Course, problems: &mut Problems) {
    let mut b = Body {
        problems,
        title: None,
        about: String::new(),
        chapters: Vec::new(),
        ideas: Vec::new(),
        links: Vec::new(),
        checking: false,
        asked: None,
        read_first: false,
        field: Field::About,
        raw: String::new(),
        at: 0,
    };
    let shift = indent(lines.iter().map(|l| l.text));
    for (line, code) in lines.iter().zip(code(lines)) {
        let text = line.text.get(shift..).unwrap_or_else(|| line.text.trim_start());
        match code {
            Code::Dropped => b.add(line.n, ""),
            Code::Inside => b.add(line.n, text),
            Code::No => b.line(line.n, text),
        }
    }
    b.flush();
    b.end_chapter();
    let Body { mut chapters, about, title, links, problems, .. } = b;
    if chapters.is_empty() {
        problems.missing("There are no chapters. A chapter begins with \"## \" and its title.");
    }
    if let Some((_, line, _)) = chapters.get(MOST_CHAPTERS) {
        problems.stop(*line, format!("more than {MOST_CHAPTERS} chapters for one book. Leave some out."));
    }
    unique(chapters.iter().map(|(c, line, given)| (&c.id, &c.title, *line, *given)), "chapters", problems);
    let ids: Vec<String> = chapters.iter().map(|(c, ..)| c.id.clone()).collect();
    for (chapter, n, line) in links {
        let Some(c) = chapters.get_mut(chapter).and_then(|(c, ..)| c.connections.get_mut(n)) else { continue };
        let Some(id) = c.to.take_if(|id| !ids.contains(id)) else { continue };
        problems.remark(line, format!("\"Connects with\" names #{id}, and there is no such chapter."));
        c.text = if c.text.is_empty() { id } else { format!("{id}: {}", c.text) };
    }
    course.title = title.filter(|t| !t.is_empty()).unwrap_or_else(|| course.work.clone());
    course.about = about;
    course.chapters = chapters.into_iter().map(|(c, ..)| c).collect();
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Code {
    No,
    Inside,
    Dropped,
}

/// Which lines stand in a code block, where nothing is a label. A block around headings is one an AI has put around a
/// part of the lessons, and one that never ends is a mistake; of those only the "```" itself is left out.
fn code(lines: &[Line<'_>]) -> Vec<Code> {
    let mut out = vec![Code::No; lines.len()];
    let mut i = 0;
    while i < lines.len() {
        if let Some(open) = lines[i].fence() {
            out[i] = Code::Dropped;
            let ends = |l: &Line<'_>| l.closes(open) || heading(l.text).is_some();
            let end = lines[i + 1..].iter().position(ends).map(|n| i + 1 + n);
            if let Some(end) = end.filter(|e| lines[*e].closes(open)) {
                out[i..=end].fill(Code::Inside);
                i = end;
            }
        }
        i += 1;
    }
    out
}

/// How far all of these lines are set in.
fn indent<'a>(lines: impl Iterator<Item = &'a str>) -> usize {
    let set_in = |l: &str| l.len() - l.trim_start_matches([' ', '\t']).len();
    lines.filter(|l| !l.trim().is_empty()).map(set_in).min().unwrap_or(0)
}

/// The level of a heading and its text.
fn heading(line: &str) -> Option<(usize, &str)> {
    let set_in = line.bytes().take_while(|b| *b == b' ').count();
    let line = &line[set_in..];
    let level = line.bytes().take_while(|b| *b == b'#').count();
    let text = &line[level..];
    // "##Title" is a mistake people make; "#word" is how a chapter is named.
    let spaced = text.is_empty() || text.starts_with([' ', '\t']);
    if set_in > 3 || !(1..=6).contains(&level) || !(spaced || level > 1) {
        return None;
    }
    let text = text.trim();
    let open = text.trim_end_matches('#');
    Some((level, if open.is_empty() || open.ends_with([' ', '\t']) { open.trim_end() } else { text }))
}

/// A label at the beginning of a line in lower case, and what follows it there.
fn label(line: &str) -> Option<(String, String)> {
    let line = line.trim();
    let bullet = ["- ", "* ", "+ "].iter().find_map(|b| line.strip_prefix(b));
    let line = bullet.map_or(line, str::trim_start);
    let mark = ["**", "__", "*", "_"].into_iter().find(|m| line.starts_with(m));
    // A point of a list may have a colon in it; only a bold word in front of one is a label.
    if bullet.is_some() && mark.is_none() {
        return None;
    }
    let (name, rest) = line[mark.map_or(0, str::len)..].split_once([':', '\u{FF1A}'])?;
    if name.chars().count() > 40 {
        return None;
    }
    let name = name.trim_end();
    let bare = name.trim_end_matches(['*', '_']);
    let mut open = mark.filter(|_| bare.len() == name.len());
    let numbered = bare.trim().to_lowercase();
    let name = numbered.trim_end_matches(|c: char| c.is_ascii_digit()).trim();
    // "Part 2: The return" speaks of the book.
    let name = if name == "part" { numbered.clone() } else { name.to_owned() };
    let mut rest = rest.trim();
    if let Some(r) = open.and_then(|m| rest.strip_prefix(m)) {
        (rest, open) = (r.trim_start(), None);
    }
    // "**Question: What is it?**" is bold as a whole.
    Some((name, format!("{}{rest}", open.unwrap_or(""))))
}

/// The label a line begins with, if it is one of ours.
fn our_label(line: &str, at: Within) -> Option<(Field, String)> {
    let (name, rest) = label(line)?;
    Some((Field::named(&name, at)?, rest))
}

/// A title and the id after it: "A title {#id}".
fn title_and_id(heading: &str, line: u32, problems: &mut Problems) -> (String, Option<String>) {
    let h = heading.trim();
    let bare = |id: &str| !id.is_empty() && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    let (title, id) = match h.strip_suffix('}').and_then(|h| h.rsplit_once('{')) {
        Some((title, id)) if id.trim().starts_with('#') => {
            (title, Some(checked_id(id.trim().trim_start_matches('#').trim(), line, problems)))
        }
        // "{id}" without the "#".
        Some((title, id)) if bare(id) => (title, Some(id.to_owned())),
        _ => (h, None),
    };
    let title = plain(title.trim_matches(['*', '_', ' ']), &mut Vec::new()).replace('\n', " ");
    (title, id.filter(|id| !id.is_empty()))
}

impl Body<'_> {
    fn line(&mut self, n: u32, text: &str) {
        if let Some((level, h)) = heading(text) {
            self.heading(n, level, h);
            return;
        }
        // Lines between the parts say nothing, and under a paragraph they would make a heading of it.
        let t = text.trim().replace([' ', '\t'], "");
        if t.len() >= 3 && ['-', '*', '_', '='].iter().any(|r| t.chars().all(|c| c == *r)) {
            self.add(n, "");
            return;
        }
        if self.field != Field::About
            && self.in_labels()
            && let Some((name, rest)) = label(text)
        {
            if let Some(field) = Field::named(&name, self.within()) {
                self.labelled(n, field, &rest);
                return;
            }
            let of_chapter = Field::named(&name, Within::Chapter).filter(|_| self.within() == Within::Idea);
            if let Some(field) = of_chapter {
                let label = field.label();
                self.problems.remark(
                    n,
                    format!("\"{label}\" belongs under the title of the chapter, so it was read as part of the idea it stands in."),
                );
                self.add(n, text);
                return;
            }
            let start = text.trim_start().trim_start_matches(['-', '+', ' ']);
            let bold = start.starts_with("**") && !name.is_empty() && name.split_whitespace().count() <= 4;
            if NOT_OURS.contains(&name.as_str()) || (bold && !self.raw.trim().is_empty()) {
                let shown = start.trim_start_matches(['*', '_', ' ']).split([':', '*', '_', '\u{FF1A}']).next().unwrap_or("");
                let shown = shown.trim();
                self.problems.remark(
                    n,
                    format!(
                        "\"{shown}:\" isn't a label {} knows, so it was read as part of what stands before it.",
                        cb_types::APP_NAME
                    ),
                );
            }
        }
        self.add(n, text);
    }

    fn within(&self) -> Within {
        match (self.checking, self.ideas.is_empty()) {
            (true, _) => Within::Check,
            (false, true) => Within::Chapter,
            (false, false) => Within::Idea,
        }
    }

    /// Whether labels mean something here: under a chapter's title and under an idea.
    fn in_labels(&self) -> bool {
        use Field::{About, Argument, Connects, Essays, Terms, Unknown};
        !matches!(self.field, About | Argument | Terms | Connects | Essays | Unknown)
    }

    fn heading(&mut self, n: u32, level: usize, text: &str) {
        let part = if level >= 2 { Part::of(text.trim_matches(['*', '_'])) } else { None };
        let in_chapter = !self.chapters.is_empty();
        if let Some(part) = part {
            if in_chapter {
                return self.part(n, part);
            }
            if matches!(part, Part::Idea(_)) {
                self.begin(n, Field::Unknown);
                self.problems.stop(n, "this idea stands before the first chapter. A chapter begins with \"## \" and its title.");
                return;
            }
        }
        match level {
            1 if self.title.is_some() || in_chapter => {
                self.begin(n, Field::Unknown);
                self.problems.stop(n, "there is a second title that begins with \"# \". A chapter begins with \"## \".");
                return;
            }
            1 => {
                self.begin(n, Field::About);
                let title = plain(text, &mut Vec::new()).replace('\n', " ");
                self.problems.length(n, "this title", &title, TITLE);
                self.title = Some(title);
                return;
            }
            2 => return self.chapter(n, text),
            _ => {}
        }
        // "#### Question 1" is a label too.
        let within = self.within();
        if self.in_labels()
            && let Some((field, rest)) = our_label(text, within).or_else(|| our_label(&format!("{text}:"), within))
        {
            return self.labelled(n, field, &rest);
        }
        if level == 3 && in_chapter {
            self.begin(n, Field::Unknown);
            let name: String = plain(text, &mut Vec::new()).chars().take(60).collect();
            self.problems.stop(
                n,
                format!(
                    "\"### {name}\" isn't a part {} knows. The parts are Argument, Idea, Check yourself, Terms, Connects with and Essay questions.",
                    cb_types::APP_NAME
                ),
            );
            return;
        }
        // A smaller heading is a paragraph of what it stands in.
        for text in ["", text, ""] {
            self.add(n, text);
        }
    }

    fn chapter(&mut self, n: u32, text: &str) {
        self.flush();
        self.end_chapter();
        let (title, id) = title_and_id(text, n, self.problems);
        if title.is_empty() {
            self.problems.stop(n, "this chapter has no title. Write it after \"## \".");
        }
        self.problems.length(n, "this title", &title, TITLE);
        let given = id.is_some();
        let id = id.unwrap_or_else(|| slug(&title));
        let chapter = Chapter {
            id: if id.is_empty() { format!("chapter-{}", self.chapters.len() + 1) } else { id },
            title,
            part: None,
            place: None,
            goal: None,
            watch: String::new(),
            videos: Vec::new(),
            read: String::new(),
            documents: Vec::new(),
            topics: Vec::new(),
            checks: Vec::new(),
            argument: Vec::new(),
            ideas: Vec::new(),
            terms: Vec::new(),
            connections: Vec::new(),
            essay_questions: Vec::new(),
        };
        self.chapters.push((chapter, n, given));
        self.begin(n, Field::Read);
    }

    fn part(&mut self, n: u32, part: Part<'_>) {
        self.flush();
        self.checking = matches!(part, Part::Check);
        let heading = match part {
            Part::Check => return self.begin(n, Field::Check),
            Part::Argument => return self.begin(n, Field::Argument),
            Part::Terms => return self.begin(n, Field::Terms),
            Part::Connects => return self.begin(n, Field::Connects),
            Part::Essays => return self.begin(n, Field::Essays),
            Part::Idea(heading) => heading,
        };
        self.begin(n, Field::Text);
        self.end_idea();
        let (title, id) = title_and_id(heading, n, self.problems);
        if title.is_empty() {
            self.problems.stop(n, "this idea has no title. Write \"### Idea: \" and a title.");
        }
        self.problems.length(n, "this title", &title, TITLE);
        let Some((chapter, ..)) = self.chapters.last_mut() else { return };
        self.ideas.push((n, id.is_some()));
        let id = id.unwrap_or_else(|| slug(&title));
        chapter.ideas.push(Idea {
            id: if id.is_empty() { format!("idea-{}", chapter.ideas.len() + 1) } else { id },
            title,
            text: String::new(),
            passages: Vec::new(),
            questions: Vec::new(),
            misreadings: Vec::new(),
            objections: Vec::new(),
        });
        if chapter.ideas.len() == MOST_IDEAS + 1 {
            self.problems.stop(n, format!("more than {MOST_IDEAS} ideas for one chapter. Leave some out."));
        }
    }

    fn end_idea(&mut self) {
        let idea = self.chapters.last().and_then(|(c, ..)| c.ideas.last());
        let (Some(idea), Some((line, _))) = (idea, self.ideas.last()) else { return };
        if idea.questions.is_empty() {
            self.problems.stop(*line, "this idea has no question. Add a line that begins with \"Question:\".");
        }
        self.problems.length(*line, "the text of this idea", &idea.text, TEXT);
    }

    /// The last question of "Check yourself" is over.
    fn end_check(&mut self) {
        if let Some(line) = self.asked.take() {
            self.problems.stop(line, "this question has no answer. Add a line that begins with \"Answer:\" below it.");
        }
    }

    fn end_chapter(&mut self) {
        self.end_check();
        self.checking = false;
        self.end_idea();
        let Some((chapter, line, _)) = self.chapters.last_mut() else { return };
        if chapter.ideas.is_empty() && chapter.steps().is_empty() {
            self.problems.stop(*line, "this chapter has no idea. Add \"### Idea: \" and a title.");
        }
        // What is said of videos that aren't there, as an older file may have it, belongs to what is to be read.
        if chapter.videos.is_empty() && !chapter.watch.is_empty() {
            let watch = std::mem::take(&mut chapter.watch);
            // The first mark of a list or of a quotation has to begin its line.
            let marked = watch.starts_with(['-', '>']) || watch.trim_start_matches(|c: char| c.is_ascii_digit()).starts_with(". ");
            let watch = format!("Watch:{}{watch}", if marked { "\n\n" } else { " " });
            let all = if self.read_first { [std::mem::take(&mut chapter.read), watch] } else { [watch, std::mem::take(&mut chapter.read)] };
            chapter.read = all.into_iter().filter(|text| !text.is_empty()).collect::<Vec<_>>().join("\n\n");
        }
        // And topics are only the headings of the notes on a video or a text.
        if chapter.videos.is_empty() && chapter.documents.is_empty() && !chapter.topics.is_empty() {
            if !chapter.read.is_empty() {
                chapter.read.push_str("\n\n");
            }
            chapter.read.push_str("Topics: ");
            escape(&std::mem::take(&mut chapter.topics).join(", "), &mut chapter.read);
        }
        self.read_first = false;
        let ideas = chapter.ideas.iter().zip(&self.ideas).map(|(i, (line, given))| (&i.id, &i.title, *line, *given));
        unique(ideas, "ideas", self.problems);
        self.ideas.clear();
    }

    /// A label: what follows belongs to `field`.
    fn labelled(&mut self, n: u32, field: Field, rest: &str) {
        self.begin(n, field);
        if field == Field::CheckQuestion {
            self.end_check();
        }
        let (label, checking) = (field.label(), self.checking);
        let of_chapter = matches!(field, Field::Part | Field::Place | Field::Goal | Field::Watch | Field::Read | Field::Topics);
        let of_check = matches!(field, Field::CheckQuestion | Field::CheckAnswer | Field::CheckHint);
        let idea = if self.ideas.is_empty() { None } else { self.chapters.last().and_then(|(c, ..)| c.ideas.last()) };
        let asked = self.chapters.last().is_some_and(|(c, ..)| !c.checks.is_empty());
        let wrong = match (field, idea) {
            (Field::CheckAnswer | Field::CheckHint, _) if !asked => {
                Some(format!("\"{label}\" has no question before it. Put it below one."))
            }
            _ if of_check => None,
            _ if of_chapter && checking => {
                Some(format!("\"{label}\" belongs to a chapter. Put it under the title of the chapter."))
            }
            _ if checking => Some(format!("\"{label}\" belongs to an idea. Add \"### Idea: \" and a title above it.")),
            (_, None) if !of_chapter => {
                Some(format!("\"{label}\" stands outside an idea. Add \"### Idea: \" and a title above it."))
            }
            (_, Some(_)) if of_chapter => {
                Some(format!("\"{label}\" belongs to a chapter, not to an idea. Put it under the title of the chapter."))
            }
            (Field::Covers | Field::Hint, Some(i)) if i.questions.is_empty() => {
                Some(format!("\"{label}\" has no question before it. Put it below one."))
            }
            (Field::Reply, Some(i)) if i.objections.is_empty() => Some(format!("\"{label}\" has no objection before it. Put it below one.")),
            _ => None,
        };
        match wrong {
            Some(wrong) => {
                self.field = Field::Misplaced;
                self.problems.stop(n, wrong);
            }
            None => self.add(n, rest),
        }
    }

    fn begin(&mut self, n: u32, field: Field) {
        self.flush();
        (self.field, self.at) = (field, n);
    }

    fn add(&mut self, n: u32, text: &str) {
        let blank = text.trim().is_empty();
        if self.raw.is_empty() {
            if blank {
                return;
            }
            self.at = n;
        }
        // A place is one paragraph; what comes after it is about the reading, and after a passage about the idea.
        let next = text.trim_start();
        if !blank && self.raw.ends_with("\n\n") {
            const GOES_ON: [char; 12] =
                ['"', '\'', '\u{201C}', '\u{201E}', '\u{AB}', '\u{2018}', '>', '(', '-', '*', '+', '\u{2014}'];
            match self.field {
                Field::Place | Field::Part | Field::Goal => self.begin(n, Field::Read),
                Field::Passage if !next.starts_with(GOES_ON) => self.begin(n, Field::Text),
                _ => {}
            }
        }
        // A list copied from another program.
        let bullets = ['\u{2022}', '\u{25E6}', '\u{25AA}', '\u{25CF}', '\u{B7}'];
        match next.strip_prefix(bullets) {
            Some(rest) => self.raw.push_str(&format!("- {}", rest.trim_start())),
            None => self.raw.push_str(text),
        }
        self.raw.push('\n');
    }

    /// Takes over the lines that were read for the field.
    fn flush(&mut self) {
        let (raw, at, field) = (std::mem::take(&mut self.raw), std::mem::take(&mut self.at), self.field);
        let empty = raw.trim().is_empty();
        if empty && matches!(field, Field::Question | Field::CheckQuestion) && at > 0 {
            self.problems.stop(at, "there is no question after \"Question:\". Write one, or take the line out.");
        }
        if empty || matches!(field, Field::Unknown | Field::Misplaced) {
            return;
        }
        let raw = if matches!(field, Field::Watch | Field::Read) { self.take_links(field, at, &raw) } else { raw };
        if raw.trim().is_empty() {
            return;
        }
        // The lines after the label may be set in as a whole.
        let (first, others) = raw.split_once('\n').unwrap_or((&raw, ""));
        let shift = indent(others.lines());
        let others = others.lines().map(|l| l.get(shift..).unwrap_or(""));
        let raw = std::iter::once(first.trim_start()).chain(others).collect::<Vec<_>>().join("\n");

        let mut left = Vec::new();
        match field {
            Field::About | Field::Watch | Field::Read | Field::Text | Field::CheckAnswer => {
                let text = tidy(&raw, &mut left);
                if field == Field::CheckAnswer {
                    self.problems.length(at, "this answer", &text, ANSWER);
                    self.asked = None;
                }
                let last = self.chapters.last_mut().map(|(c, ..)| c);
                let into = match field {
                    Field::About => Some(&mut self.about),
                    Field::Watch => last.map(|c| {
                        self.read_first |= !c.read.is_empty();
                        &mut c.watch
                    }),
                    Field::Read => last.map(|c| &mut c.read),
                    Field::CheckAnswer => last.and_then(|c| c.checks.last_mut()).map(|c| &mut c.answer),
                    _ => last.and_then(|c| c.ideas.last_mut()).map(|i| &mut i.text),
                };
                if let Some(into) = into.filter(|_| !text.is_empty()) {
                    if !into.is_empty() {
                        into.push_str("\n\n");
                    }
                    into.push_str(&text);
                }
            }
            Field::Part | Field::Place | Field::Goal | Field::Hint | Field::Reply | Field::CheckQuestion | Field::CheckHint => {
                let text = plain(&raw, &mut left);
                self.one(field, at, text);
            }
            _ => {
                let all = blocks(&raw, &mut left);
                self.listed(field, at, all);
            }
        }
        for l in left {
            match l {
                Left::Picture(line) => self.problems.remark(at + line, "pictures can't be shown. This one is left out."),
                Left::Html(line) => self.problems.remark(at + line, "HTML is shown as plain text."),
            }
        }
    }

    /// Takes the videos or documents out of `raw`, the lines of "Watch:" or "Read:", and gives back what is left.
    fn take_links(&mut self, field: Field, at: u32, raw: &str) -> String {
        let Some((chapter, ..)) = self.chapters.last_mut() else { return raw.to_owned() };
        let mut rest = String::new();
        for (line, text) in (at..).zip(raw.lines()) {
            let Some(Link { title, address, after }) = link::in_a_list(text) else {
                if link::is_meant(text, field == Field::Watch) {
                    self.problems.remark(
                        line,
                        "only the words of this link are shown. To open it from the lesson, give it a line of its own: \"- [Title](https://...) (4 min)\".",
                    );
                }
                rest.push_str(text);
                rest.push('\n');
                continue;
            };
            self.problems.length(line, "this title", &title, TITLE);
            if field == Field::Read {
                match link::to_open(&address) {
                    Some(address) => chapter.documents.push(LessonDocument { title, address }),
                    None => {
                        self.problems.remark(
                            line,
                            "only the words of this link are shown. To be opened from the lesson, its address has to begin with \"https://\".",
                        );
                        rest.push_str(text);
                        rest.push('\n');
                    }
                }
            } else {
                match link::youtube(&address) {
                    Some((youtube, from_secs)) => {
                        chapter.videos.push(LessonVideo { title, youtube, from_secs, minutes: link::minutes(&after) });
                    }
                    None => {
                        self.problems.stop(line, "this isn't the link of a video on YouTube. Only those can be watched here.");
                        rest.push_str(text);
                        rest.push('\n');
                    }
                }
            }
            if chapter.videos.len() == MOST_VIDEOS + 1 {
                self.problems.stop(line, format!("more than {MOST_VIDEOS} videos for one chapter. Leave some out."));
            }
            if chapter.documents.len() == MOST_DOCUMENTS + 1 {
                self.problems.stop(line, format!("more than {MOST_DOCUMENTS} documents for one chapter. Leave some out."));
            }
        }
        rest
    }

    /// The fields there is one of.
    fn one(&mut self, field: Field, at: u32, text: String) {
        let Some((chapter, ..)) = self.chapters.last_mut().filter(|_| !text.is_empty()) else { return };
        match field {
            Field::Part => {
                let part = text.replace('\n', " ");
                self.problems.length(at, "this part", &part, TITLE);
                chapter.part = Some(part);
            }
            Field::Goal => {
                let goal = text.replace('\n', " ");
                self.problems.length(at, "this goal", &goal, GOAL);
                chapter.goal = Some(goal);
            }
            Field::CheckQuestion => {
                self.problems.length(at, "this question", &text, QUESTION);
                chapter.checks.push(LessonCheck { question: text, answer: String::new(), hint: None });
                self.asked = Some(at);
                if chapter.checks.len() == MOST_CHECKS + 1 {
                    self.problems.stop(at, format!("more than {MOST_CHECKS} questions under \"Check yourself\". Leave some out."));
                }
            }
            Field::CheckHint => {
                let Some(check) = chapter.checks.last_mut() else { return };
                let hint = match check.hint.take() {
                    Some(before) => format!("{before}\n\n{text}"),
                    None => text,
                };
                self.problems.length(at, "this hint", &hint, HINT);
                check.hint = Some(hint);
            }
            Field::Place => {
                let place = text.replace('\n', " ");
                self.problems.length(at, "this place", &place, TITLE);
                chapter.place = Some(place);
            }
            Field::Hint => {
                let Some(q) = chapter.ideas.last_mut().and_then(|i| i.questions.last_mut()) else { return };
                let hint = match q.hint.take() {
                    Some(before) => format!("{before}\n{text}"),
                    None => text,
                };
                self.problems.length(at, "this hint", &hint, HINT);
                q.hint = Some(hint);
            }
            _ => {
                let Some(o) = chapter.ideas.last_mut().and_then(|i| i.objections.last_mut()) else { return };
                let reply = match o.reply.take() {
                    Some(before) => format!("{before}\n{text}"),
                    None => text,
                };
                self.problems.length(at, "this reply", &reply, AGAINST);
                o.reply = Some(reply);
            }
        }
    }

    /// The fields that can have several things in them.
    fn listed(&mut self, field: Field, at: u32, mut all: Vec<Block>) {
        // One question may take several paragraphs, but a list of them is several questions.
        let several = all.len() > 1 && all.iter().all(|b| b.item);
        if matches!(field, Field::Question | Field::Misreading | Field::Objection) && !several {
            let text = all.iter().map(|b| b.text.as_str()).collect::<Vec<_>>().join("\n");
            all.truncate(1);
            if let Some(b) = all.first_mut() {
                b.text = text;
            }
        }
        if field == Field::Passage {
            return self.passages(at, all);
        }
        let problems = &mut *self.problems;
        let number = self.chapters.len().saturating_sub(1);
        let Some((chapter, ..)) = self.chapters.last_mut() else { return };
        let mut idea = chapter.ideas.last_mut();
        for Block { text, line, .. } in all {
            let line = at + line;
            match (field, &mut idea) {
                (Field::Argument, _) => chapter.argument.push(text),
                (Field::Essays, _) => chapter.essay_questions.push(text),
                (Field::Topics, _) => {
                    problems.length(line, "this topic", &text, TITLE);
                    chapter.topics.push(text.replace('\n', " "));
                    if chapter.topics.len() == MOST_TOPICS + 1 {
                        problems.stop(line, format!("more than {MOST_TOPICS} topics for one chapter. Leave some out."));
                    }
                }
                (Field::Connects, _) => {
                    let named = text.trim_start_matches(['{', '[', '(']).strip_prefix('#').map(|named| {
                        let id: String = named.chars().take_while(|c| c.is_alphanumeric() || *c == '-').collect();
                        let after = |c: char| c.is_whitespace() || "}]):-\u{2013}\u{2014}".contains(c);
                        let rest = named[id.len()..].trim_start_matches(after).to_owned();
                        (id, rest)
                    });
                    let connection = match named {
                        Some((id, rest)) if !id.is_empty() => {
                            self.links.push((number, chapter.connections.len(), line));
                            Connection { to: Some(id), text: rest }
                        }
                        _ => Connection { to: None, text },
                    };
                    chapter.connections.push(connection);
                }
                (Field::Check, _) => problems.stop(
                    line,
                    "under \"Check yourself\" every question begins with \"Question:\", and below it stands its \"Answer:\".",
                ),
                (Field::Terms, _) => {
                    let marks = [": ", ":\n", " \u{2013} ", " \u{2014} ", " - ", " = "];
                    let split = marks.iter().filter_map(|m| text.split_once(m)).min_by_key(|(word, _)| word.len());
                    let Some((word, meaning)) = split else {
                        problems.stop(
                            line,
                            "a term needs a colon between the word and what it means, as in \"- **word**: meaning\".",
                        );
                        continue;
                    };
                    chapter.terms.push(Term { word: word.trim().to_owned(), meaning: meaning.trim().to_owned() });
                    if chapter.terms.len() == MOST_TERMS + 1 {
                        problems.stop(line, format!("more than {MOST_TERMS} terms for one chapter. Leave some out."));
                    }
                }
                (Field::Question, Some(idea)) => {
                    problems.length(line, "this question", &text, QUESTION);
                    idea.questions.push(LessonQuestion { text, covers: Vec::new(), hint: None });
                    if idea.questions.len() == MOST_QUESTIONS + 1 {
                        problems.stop(line, format!("more than {MOST_QUESTIONS} questions for one idea. Leave some out."));
                    }
                }
                (Field::Covers, Some(idea)) => {
                    let Some(q) = idea.questions.last_mut() else { continue };
                    problems.length(line, "this point", &text, POINT);
                    q.covers.push(text);
                    if q.covers.len() == MOST_POINTS + 1 {
                        problems.stop(line, format!("more than {MOST_POINTS} points for one question. Leave some out."));
                    }
                }
                (Field::Misreading, Some(idea)) => {
                    problems.length(line, "this misreading", &text, AGAINST);
                    idea.misreadings.push(text);
                }
                (Field::Objection, Some(idea)) => {
                    problems.length(line, "this objection", &text, AGAINST);
                    idea.objections.push(Objection { text, reply: None });
                }
                _ => {}
            }
        }
    }

    fn passages(&mut self, at: u32, all: Vec<Block>) {
        let Some(idea) = self.chapters.last_mut().and_then(|(c, ..)| c.ideas.last_mut()) else { return };
        for b in all {
            let line = at + b.line;
            if let Some(p) = passage(&b.text, b.quoted) {
                self.problems.length(line, "this passage", &p.quote, PASSAGE);
                idea.passages.push(p);
                continue;
            }
            // Where the passage is, on a line of its own.
            let only_place = b.text.starts_with(['(', '\u{2014}', '\u{2013}']);
            match idea.passages.last_mut().filter(|p| p.place.is_none()) {
                Some(p) if only_place => p.place = place(&b.text),
                _ => self.problems.stop(
                    line,
                    "this passage doesn't begin with a quotation mark. Put the book's own words in quotation marks, \
                     or describe the passage under \"Text:\".",
                ),
            }
        }
    }
}

/// Says which of these have the same id.
fn unique<'a>(all: impl Iterator<Item = (&'a String, &'a String, u32, bool)>, what: &str, problems: &mut Problems) {
    let mut seen: Vec<(&String, bool)> = Vec::new();
    for (id, title, line, given) in all {
        match seen.iter().find(|(other, _)| *other == id) {
            Some((_, other)) if given || *other => {
                problems.stop(line, format!("two {what} have the id #{id}. Give one of them another id."));
            }
            Some(_) => problems.stop(
                line,
                format!("two {what} are called \"{title}\". Give one of them an id of its own, as in \"{title} {{#{id}-2}}\"."),
            ),
            None => seen.push((id, given)),
        }
    }
}
