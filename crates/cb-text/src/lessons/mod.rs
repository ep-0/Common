//! Lesson files: one Markdown text file for one book, made outside the app (`assets/lessons/how-to-write-lessons.md`
//! says how). [`read`] turns one into a [`Course`] and says what has to be changed in it, in whole sentences, because
//! that list is the only help its author gets. It is lenient where nothing can be misunderstood: people and small AIs
//! write these files.

mod body;
mod header;
mod link;
mod pair;
mod passage;
mod seed;
mod sheet;
mod tidy;

use std::borrow::Cow;

use cb_types::{Course, LessonProblem};

pub use pair::{compare, follow, now_at, place_of, same_book};
pub use seed::{
    HINT_ASKED, NEXT_ASKED, answer, current_question, hint_to_give, last_question, next_question, now, said_to_it, seed,
};

pub use sheet::{most_of, sheet};

/// The page to give to whoever writes lessons.
pub const HOW_TO: &str = include_str!("../../../../assets/lessons/how-to-write-lessons.md");

/// Lessons that come with the app.
#[derive(Clone, Copy, Debug)]
pub struct Included {
    /// As it stands in the file.
    pub title: &'static str,
    pub text: &'static str,
}

/// All of them, in the order they are offered.
pub const INCLUDED: &[Included] = &[
    Included {
        title: "Descartes, Meditations on First Philosophy",
        text: include_str!("../../../../assets/lessons/descartes-meditations.md"),
    },
    Included {
        title: "Hofstadter, Gödel, Escher, Bach",
        text: include_str!("../../../../assets/lessons/godel-escher-bach.md"),
    },
    Included {
        title: "Hegel, The Phenomenology of Spirit",
        text: include_str!("../../../../assets/lessons/hegel-phenomenology.md"),
    },
    Included {
        title: "Steinbeck, East of Eden",
        text: include_str!("../../../../assets/lessons/steinbeck-east-of-eden.md"),
    },
    Included {
        title: "Liu Cixin, The Three-Body Problem",
        text: include_str!("../../../../assets/lessons/cixin-three-body-problem.md"),
    },
    Included {
        title: "Getting ready for physics",
        text: include_str!("../../../../assets/lessons/getting-ready-for-physics.md"),
    },
    Included {
        title: "Mechanics, along MIT 8.01SC",
        text: include_str!("../../../../assets/lessons/mechanics-mit-801sc.md"),
    },
];

/// The newest form of the file this version reads (`common-lessons: 1`).
const FORMAT: u32 = 1;
/// The largest lesson file.
pub const MOST_BYTES: usize = 2 * 1024 * 1024;
const MOST_PROBLEMS: usize = 30;

/// What reading a lesson file came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LessonsRead {
    /// `None` if something in `problems` stops.
    pub course: Option<Course>,
    /// In the order of the file.
    pub problems: Vec<LessonProblem>,
    /// What the part at the top says, also when there is no course.
    pub work: String,
    pub author: String,
    pub chapters: u32,
}

/// The text of a lesson file, or why it can't be one.
pub fn decode(bytes: &[u8]) -> Result<String, LessonProblem> {
    if bytes.len() > MOST_BYTES {
        return Err(too_large());
    }
    // Notepad's "Unicode" is UTF-16.
    let wide = |of: fn([u8; 2]) -> u16| {
        let units = bytes[2..].chunks_exact(2).map(|b| of([b[0], b[1]]));
        char::decode_utf16(units).collect::<Result<String, _>>().map_err(|_| not_text())
    };
    let text = match bytes {
        [0xFF, 0xFE, ..] => wide(u16::from_le_bytes)?,
        [0xFE, 0xFF, ..] => wide(u16::from_be_bytes)?,
        _ => std::str::from_utf8(bytes).map_err(|_| not_text())?.to_owned(),
    };
    if text.contains('\0') { Err(not_text()) } else { Ok(text) }
}

fn not_text() -> LessonProblem {
    LessonProblem {
        line: None,
        text: "This file isn't plain text. Save it as a text file (UTF-8) and try again.".into(),
        stops: true,
    }
}

fn too_large() -> LessonProblem {
    LessonProblem { line: None, text: "This file is too large. Lessons can have up to 2 MB.".into(), stops: true }
}

/// Reads and checks a lesson file.
#[must_use]
pub fn read(text: &str) -> LessonsRead {
    let refused = if text.len() > MOST_BYTES {
        Some(too_large())
    } else if text.contains('\0') {
        Some(not_text())
    } else {
        None
    };
    if let Some(problem) = refused {
        return LessonsRead {
            course: None,
            problems: vec![problem],
            work: String::new(),
            author: String::new(),
            chapters: 0,
        };
    }
    let (course, problems) = parse(text);
    let problems = problems.sorted();
    LessonsRead {
        work: course.work.clone(),
        author: course.author.clone(),
        chapters: u32::try_from(course.chapters.len()).unwrap_or(u32::MAX),
        course: (!problems.iter().any(|p| p.stops)).then_some(course),
        problems,
    }
}

/// Lessons that were added once, read again. They are shown as well as they can be, whatever a later version of the
/// checks says about them.
#[must_use]
pub fn stored(text: &str) -> Course {
    parse(text).0
}

fn parse(text: &str) -> (Course, Problems) {
    let mut problems = Problems::default();
    let text = text.trim_start_matches('\u{FEFF}');
    // Every kind of line ending is one line.
    let text: Cow<'_, str> =
        if text.contains('\r') { text.replace("\r\n", "\n").replace('\r', "\n").into() } else { text.into() };
    let lines: Vec<Line<'_>> = (1..).zip(text.split('\n')).map(|(n, text)| Line { n, text }).collect();
    let mut course = Course {
        key: String::new(),
        title: String::new(),
        work: String::new(),
        author: String::new(),
        year: None,
        edition: None,
        link: None,
        lessons_by: None,
        about: String::new(),
        chapters: Vec::new(),
    };
    if let Some(lines) = header::read(&lines, &mut course, &mut problems) {
        body::read(lines, &mut course, &mut problems);
    }
    (course, problems)
}

/// One line of the file, with its number there.
#[derive(Clone, Copy, Debug)]
struct Line<'a> {
    n: u32,
    text: &'a str,
}

impl Line<'_> {
    fn is_blank(&self) -> bool {
        self.text.trim().is_empty()
    }

    /// "---", as Word or a chat window may have changed it too.
    fn is_rule(&self) -> bool {
        let t = self.text.trim();
        (t.len() >= 3 && t.bytes().all(|b| b == b'-')) || matches!(t, "\u{2014}" | "\u{2014}-" | "\u{2013}-")
    }

    /// The character and the number of them, if the line opens or closes a code block.
    fn fence(&self) -> Option<(char, usize)> {
        let t = self.text.trim_start();
        let c = t.chars().next().filter(|c| matches!(c, '`' | '~'))?;
        let n = t.chars().take_while(|x| *x == c).count();
        (n >= 3 && !t[n..].contains('`')).then_some((c, n))
    }

    /// Whether the line closes a block that `open` began.
    fn closes(&self, open: (char, usize)) -> bool {
        self.fence().is_some_and(|(c, n)| c == open.0 && n >= open.1 && self.text.trim().len() == n)
    }
}

#[derive(Debug, Default)]
struct Problems(Vec<LessonProblem>);

impl Problems {
    /// Something without which the lessons can't be added. `says` goes on after "Line N: ".
    fn stop(&mut self, line: u32, says: impl AsRef<str>) {
        self.0.push(LessonProblem { line: Some(line), text: format!("Line {line}: {}", says.as_ref()), stops: true });
    }

    fn remark(&mut self, line: u32, says: impl AsRef<str>) {
        self.0.push(LessonProblem { line: Some(line), text: format!("Line {line}: {}", says.as_ref()), stops: false });
    }

    /// Something that is missing in the whole file.
    fn missing(&mut self, says: &str) {
        self.0.push(LessonProblem { line: None, text: says.into(), stops: true });
    }

    /// In the order of the file, and no more of them than one can read. What stops goes before what doesn't.
    fn sorted(self) -> Vec<LessonProblem> {
        let mut all = self.0;
        all.sort_by_key(|p| !p.stops);
        all.dedup();
        all.truncate(MOST_PROBLEMS);
        all.sort_by_key(|p| (p.line, !p.stops));
        all
    }

    /// Says so if `text` has more than `most` characters.
    fn length(&mut self, line: u32, what: &str, text: &str, most: usize) {
        if text.chars().count() > most {
            let most = if most >= 1_000 { format!("{},{:03}", most / 1_000, most % 1_000) } else { most.to_string() };
            self.stop(line, format!("{what} is longer than {most} characters. Make it shorter."));
        }
    }
}

/// The longest title an essay takes from a question.
const MOST_ESSAY_TITLE: usize = 80;

/// A title for an essay on `question`, cut at a word. `None` if there is no word in it.
#[must_use]
pub fn essay_title(question: &str) -> Option<String> {
    let words: Vec<&str> = question.split_whitespace().collect();
    let mut title = words.join(" ");
    if let Some((cut, _)) = title.char_indices().nth(MOST_ESSAY_TITLE) {
        // The word the cut falls into goes too, unless it is all there is.
        let word = if title[cut..].starts_with(' ') { cut } else { title[..cut].rfind(' ').unwrap_or(cut) };
        title.truncate(word);
        title.truncate(title.trim_end_matches([',', ';', ':', '.', '-', '\u{2013}', '\u{2014}', ' ']).len());
    }
    title.contains(char::is_alphanumeric).then_some(title)
}

const MOST_ID: usize = 60;

/// An id made from a title: its letters and digits in lower case, and one hyphen for everything between them.
fn slug(title: &str) -> String {
    let mut out = String::new();
    for c in title.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let cut: String = out.chars().take(MOST_ID).collect();
    cut.trim_matches('-').to_owned()
}

/// `id` as it may stand in a file; says what is wrong with it and makes the best of it otherwise.
fn checked_id(id: &str, line: u32, problems: &mut Problems) -> String {
    let fine = |c: char| c == '-' || (c.is_alphanumeric() && !c.is_uppercase());
    if id.is_empty() || !id.chars().all(fine) {
        problems.stop(line, "an id can have only small letters, digits and hyphens.");
        return slug(id);
    }
    problems.length(line, "this id", id, MOST_ID);
    id.to_owned()
}
