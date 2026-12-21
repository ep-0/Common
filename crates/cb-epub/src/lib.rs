//! Reading EPUB books, to read them beside an essay and quote them. An EPUB is a zip file: `META-INF/container.xml`
//! names the package, the package names the title, the author and the chapters in their order (the spine), and the
//! contents are in a page of their own (`nav.xhtml`, or `toc.ncx` in older books).
//!
//! Only the words are taken from the chapters: headings, paragraphs and block quotations, with italics. Nothing in a
//! book is run or fetched, and pictures are left out. Files from anywhere are met here, so every part that is read has
//! a limit on its size, and what comes of a bad file is an error, never a panic.

mod package;
mod text;
pub mod made;

use std::collections::HashMap;
use std::io::{Read, Seek};
use std::path::Path;

/// The most entries in the zip file.
const MOST_ENTRIES: usize = 20_000;
/// The most bytes of one part when it is unpacked: the package, the contents, or a chapter.
pub const MOST_PART: u64 = 16 << 20;
/// The most bytes of all the chapters together, unpacked.
const MOST_BOOK: u64 = 256 << 20;
/// The most elements in one part.
const MOST_NODES: u32 = 2_000_000;
/// The most chapters of a book: no book has more, and what comes after them is left out.
pub const MOST_CHAPTERS: usize = 5_000;
/// The most lines of the contents: no book has more, and a hostile one could have hundreds of thousands.
pub const MOST_LINES: usize = 10_000;

/// Why a book cannot be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EpubError {
    /// There is no such file.
    NotFound,
    /// Its chapters are locked (DRM), so they can't be read here.
    Locked,
    /// It is not an EPUB, or too broken or too large to be read; what went wrong, for the log.
    Damaged(String),
}

impl std::fmt::Display for EpubError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound => f.write_str("no such file"),
            Self::Locked => f.write_str("the book is locked"),
            Self::Damaged(why) => write!(f, "the EPUB cannot be read: {why}"),
        }
    }
}

impl std::error::Error for EpubError {}

fn damaged(why: impl Into<String>) -> EpubError {
    EpubError::Damaged(why.into())
}

/// A book that was read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Book {
    pub title: Option<String>,
    /// The authors, as the book names them ("Plato", or "Jane Austen").
    pub author: Option<String>,
    /// In the order they are read. Parts without words (a cover, a picture) are left out.
    pub chapters: Vec<Chapter>,
    /// The contents, in the order of the book.
    pub contents: Vec<Entry>,
    /// The line of the contents each line is in, as the book's own list has them one inside another. Empty in a book
    /// made otherwise: its lines are in the one before them that is less deep.
    pub(crate) parents: Vec<Option<usize>>,
    /// The contents as a tree, with its works: found once, when the book is read.
    pub(crate) outline: Outline,
}

/// A part of the book in a file of its own: mostly a chapter, sometimes several, sometimes a part of one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chapter {
    /// What the contents call it, or else its first heading.
    pub name: Option<String>,
    pub blocks: Vec<Block>,
    /// Where in the zip file it is.
    pub(crate) path: String,
    /// The places that can be linked to: the block they are in or before.
    pub(crate) anchors: HashMap<String, usize>,
}

/// A line of the contents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// 0 for the outermost.
    pub depth: u8,
    pub name: String,
    pub chapter: usize,
    /// The block of the chapter it goes to.
    pub block: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// 1 to 6.
    Heading(u8),
    Paragraph,
    /// A paragraph of a block quotation.
    Quote,
}

/// A heading, a paragraph, or a paragraph of a quotation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub kind: Kind,
    /// Its words, each run of them in italics or not. Spaces are single, and none are at either end.
    pub spans: Vec<Span>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub italic: bool,
}

impl Block {
    /// Its words, without italics.
    #[must_use]
    pub fn text(&self) -> String {
        self.spans.iter().map(|s| s.text.as_str()).collect()
    }
}

/// Reads the book in this file.
pub fn open(path: &Path) -> Result<Book, EpubError> {
    let file = std::fs::File::open(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => EpubError::NotFound,
        _ => damaged(e.to_string()),
    })?;
    read(file)
}

/// Reads a book that is in memory.
pub fn from_bytes(bytes: &[u8]) -> Result<Book, EpubError> {
    read(std::io::Cursor::new(bytes))
}

fn read<R: Read + Seek>(from: R) -> Result<Book, EpubError> {
    let zip = zip::ZipArchive::new(from).map_err(|e| damaged(format!("not a zip file: {e}")))?;
    if zip.len() > MOST_ENTRIES {
        return Err(damaged("too many files in it"));
    }
    // Some books name their files with other capitals than their links do: the names in small letters, made once, so
    // that a link to no file is not a search through all of them.
    let mut lower = HashMap::new();
    for ix in 0..zip.len() {
        if let Some(name) = zip.name_for_index(ix) {
            lower.entry(name.to_lowercase()).or_insert(ix);
        }
    }
    package::read(&mut Parts { zip, read: 0, lower })
}

/// The files in the zip, read with limits.
pub(crate) struct Parts<R> {
    zip: zip::ZipArchive<R>,
    /// Bytes of chapters read so far.
    read: u64,
    /// The files by their names in small letters.
    lower: HashMap<String, usize>,
}

impl<R: Read + Seek> Parts<R> {
    /// The file at `name`, as text, if it is there.
    pub(crate) fn text(&mut self, name: &str) -> Result<Option<String>, EpubError> {
        let found = self.zip.index_for_name(name).or_else(|| self.lower.get(&name.to_lowercase()).copied());
        let Some(ix) = found else { return Ok(None) };
        let mut file = self.zip.by_index(ix).map_err(|e| damaged(format!("{name}: {e}")))?;
        if file.encrypted() {
            return Err(EpubError::Locked);
        }
        // What the zip says of the size may be untrue: no more than the limit is unpacked in any case.
        if file.size() > MOST_PART {
            return Err(damaged(format!("{name} is too large")));
        }
        let mut bytes = Vec::with_capacity(file.size().min(MOST_PART) as usize);
        (&mut file).take(MOST_PART + 1).read_to_end(&mut bytes).map_err(|e| damaged(format!("{name}: {e}")))?;
        if bytes.len() as u64 > MOST_PART {
            return Err(damaged(format!("{name} is too large")));
        }
        self.read += bytes.len() as u64;
        if self.read > MOST_BOOK {
            return Err(damaged("the book is too large"));
        }
        Ok(Some(text::decoded(&bytes)))
    }
}

/// A part of the book as XML, once `text::readable` has made it ready: without its document type, and with HTML's names
/// for letters (`&nbsp;`), which XML does not know, put as numbers. A document type that is still there is an error, so
/// that names declared in it (which can make a few bytes into gigabytes of text) are never unpacked.
pub(crate) fn xml(text: &str) -> Result<roxmltree::Document<'_>, String> {
    let options = roxmltree::ParsingOptions { allow_dtd: false, nodes_limit: MOST_NODES, ..roxmltree::ParsingOptions::default() };
    roxmltree::Document::parse_with_options(text, options).map_err(|e| e.to_string())
}

impl Book {
    /// Where a place in the book is, as a footnote says it: "bk. VII", "ch. 3", "Preface", "Republic, bk. VII". In a
    /// book of several works the work comes first. Then the line of the contents that the place is under, with the
    /// numbered parts it is in, when that is short; else the heading nearest before it in its chapter; else the line
    /// around it; else the line or the heading made shorter ("Preface to the Second and Third…"). Only a place that the
    /// book gives no name at all is given the number of its file.
    #[must_use]
    pub fn place_name(&self, chapter: usize, block: usize) -> String {
        let made;
        let outline = if self.outline.parent.len() == self.contents.len() {
            &self.outline
        } else {
            made = self.outline_of();
            &made
        };
        // The last line at or before the place: the lines are in the order of the book.
        let under = self.contents.partition_point(|e| (e.chapter, e.block) <= (chapter, block)).checked_sub(1);
        let work = under.and_then(|ix| outline.work_of(ix));
        // "The Republic" is cited as "Republic", as footnotes do.
        let work_name = work.and_then(|w| shortened(&self.contents[w].name)).map(|name| match name.strip_prefix("The ") {
            Some(rest) if !rest.is_empty() => rest.to_owned(),
            _ => name,
        });
        // Headings before the beginning of the work are of another work. It begins where the first line in it goes,
        // which can be before its own line goes ("Introduction and Analysis" before "The Republic").
        let from = work.map(|w| outline.begins[w]).filter(|(c, _)| *c == chapter).map_or(0, |(_, b)| b.min(block));
        let local = match under {
            Some(ix) if Some(ix) == work => None,
            _ => under
                .and_then(|ix| self.with_parts(ix, &outline))
                .or_else(|| self.heading(chapter, from, block))
                .or_else(|| self.line_around(under?, &outline))
                .or_else(|| shortened(&self.contents[under?].name))
                .or_else(|| self.nearest_heading(chapter, from, block)),
        };
        match (work_name, local) {
            (Some(work), Some(local)) if bare(&work) == bare(&local) => work,
            (Some(work), Some(local)) => format!("{work}, {local}"),
            (Some(name), None) | (None, Some(name)) => name,
            (None, None) => format!("ch. {}", chapter + 1),
        }
    }

    /// A line of the contents with the numbered parts it is in, up to the work it is in: "bk. I, ch. 2". None when its
    /// name is too long to cite.
    fn with_parts(&self, ix: usize, outline: &Outline) -> Option<String> {
        let mut names = vec![cited(&self.contents[ix].name)?];
        let mut outer = outline.parent[ix];
        while let Some(at) = outer.filter(|at| !outline.work[*at]) {
            let part = cited(&self.contents[at].name).filter(|n| ["bk. ", "pt. ", "vol. "].iter().any(|p| n.starts_with(p)));
            if let Some(part) = part {
                names.insert(0, part);
            }
            outer = outline.parent[at];
        }
        Some(names.join(", "))
    }

    /// For a line too long to cite, the nearest line around it that can be, below the work it is in.
    fn line_around(&self, ix: usize, outline: &Outline) -> Option<String> {
        let mut outer = outline.parent[ix];
        while let Some(at) = outer.filter(|at| !outline.work[*at]) {
            if let Some(name) = self.with_parts(at, outline) {
                return Some(name);
            }
            outer = outline.parent[at];
        }
        None
    }

    /// The heading nearest before a place in its chapter, from block `from` on, as a footnote names it. A file can hold
    /// several sections, so it is the one nearest before the place, not the file's first, which can be of an earlier
    /// section or come after the words. When that one is too long to cite, it is the nearest of a section around it (a
    /// heading of a higher level); one of an earlier section is passed over. A heading straight after the heading of a
    /// numbered part is that part's title, and the part is cited: "ch. III", not "A Caucus-Race and a Long Tale".
    fn heading(&self, chapter: usize, from: usize, block: usize) -> Option<String> {
        let blocks = &self.chapters.get(chapter)?.blocks;
        let end = block.min(blocks.len().checked_sub(1)?);
        let mut level = u8::MAX;
        for ix in (from.min(end)..=end).rev() {
            let Kind::Heading(of) = blocks[ix].kind else { continue };
            if of >= level {
                continue;
            }
            level = of;
            let text = blocks[ix].text();
            let Some(name) = cited(&text) else { continue };
            if division(&text).is_none() {
                for before in blocks[..ix].iter().rev() {
                    match before.kind {
                        Kind::Heading(higher) if higher < of => {
                            if let Some(part) = division(&before.text()) {
                                return Some(part);
                            }
                        }
                        Kind::Heading(_) => {}
                        _ => break,
                    }
                }
            }
            return Some(name);
        }
        None
    }

    /// The heading nearest before a place in its chapter, from block `from` on, made short enough to cite.
    fn nearest_heading(&self, chapter: usize, from: usize, block: usize) -> Option<String> {
        let blocks = self.chapters.get(chapter)?.blocks.iter().take(block.saturating_add(1)).skip(from);
        blocks.rev().find(|b| matches!(b.kind, Kind::Heading(_))).and_then(|b| shortened(&b.text()))
    }

    /// The contents as a tree, with its works. From the top down, a line that is not the book's own title, front or back
    /// matter ("Contents", "Imprint", "Preface") or a numbered part, and that has lines in it, is a work; unless works
    /// with parts of their own are in it, two or more, as in "Complete Works", "Middle Dialogues" or "Old Testament":
    /// then it is looked into for them, as are the title, an appendix, a volume and a part. A line of the same name in
    /// a work ("Laws" in "Laws") and an introduction are of the work, not works of their own. A work without lines in it
    /// is named by its own line. A book with fewer than two works, an introduction aside, has none: a book of one work
    /// never names it, whatever its title.
    pub(crate) fn outline_of(&self) -> Outline {
        let count = self.contents.len();
        let mut parent = vec![None; count];
        if self.parents.len() == count {
            parent.clone_from(&self.parents);
        } else {
            // The lines that later lines can be in: each deeper than the one before.
            let mut open: Vec<usize> = Vec::new();
            for (ix, e) in self.contents.iter().enumerate() {
                while open.last().is_some_and(|o| self.contents[*o].depth >= e.depth) {
                    open.pop();
                }
                parent[ix] = open.last().copied();
                open.push(ix);
            }
        }
        let (mut children, mut top) = (vec![Vec::new(); count], Vec::new());
        for (ix, p) in parent.iter().enumerate() {
            match p {
                Some(p) if *p < count && *p != ix => children[*p].push(ix),
                _ => top.push(ix),
            }
        }
        let role: Vec<Role> = (0..count).map(|ix| self.role(ix)).collect();
        let names: Vec<String> = self.contents.iter().map(|e| bare(&e.name)).collect();
        let introduction = |ix: usize| names[ix].starts_with("introduction");
        let of_its_work = |line: usize, inner: usize| names[inner] == names[line] || introduction(inner);
        let holds_works = |ix: usize| {
            let works = children[ix].iter().filter(|c| role[**c] == Role::Work && !children[**c].is_empty() && !of_its_work(ix, **c));
            works.count() > 1
        };
        let mut work = vec![false; count];
        let mut works = 0;
        let mut levels = vec![top];
        // Each line is looked at once at most: a tree has no line in two others.
        while let Some(level) = levels.pop() {
            for ix in level {
                match role[ix] {
                    Role::Other => {}
                    Role::Around => levels.push(children[ix].clone()),
                    Role::Work if holds_works(ix) => levels.push(children[ix].clone()),
                    Role::Work => {
                        work[ix] = !children[ix].is_empty();
                        works += usize::from(work[ix] || !introduction(ix));
                    }
                }
            }
        }
        if works < 2 {
            work.fill(false);
        }
        // Where each line's part of the book begins: where it goes, or where a line in it goes, if that is before.
        let mut begins: Vec<(usize, usize)> = self.contents.iter().map(|e| (e.chapter, e.block)).collect();
        for ix in 0..count {
            let (mut up, mut steps) = (parent[ix], 0);
            while let Some(p) = up.filter(|p| *p < count && steps < count) {
                begins[p] = begins[p].min(begins[ix]);
                up = parent[p];
                steps += 1;
            }
        }
        Outline { parent, work, begins }
    }

    /// What a line of the contents is, when the works of the book are looked for.
    fn role(&self, ix: usize) -> Role {
        let name = tidied(&self.contents[ix].name);
        let lower = name.to_lowercase();
        let first = lower.split(' ').next().unwrap_or_default();
        if self.is_title(&name) || ["appendix", "appendices"].contains(&first) {
            return Role::Around;
        }
        match division(&name) {
            Some(part) if part.starts_with("vol. ") || part.starts_with("pt. ") => Role::Around,
            Some(_) => Role::Other,
            None if is_matter(&lower) => Role::Other,
            None => Role::Work,
        }
    }

    /// A line names the book itself: its title, or its title with more words ("The Brothers Karamazov: A Novel"), as
    /// the line writes it ("Pride and Prejudice" for "Pride & Prejudice").
    fn is_title(&self, name: &str) -> bool {
        const MORE: [&str; 12] = [":", ",", ";", ".", " (", " by ", " of ", " or ", " -", " \u{2013}", " \u{2014}", "\u{2014}"];
        let Some(title) = self.title.as_deref().map(bare) else { return false };
        let line = bare(name);
        let begins = |long: &str, short: &str, more: &[&str]| {
            !short.is_empty() && long.strip_prefix(short).is_some_and(|rest| rest.is_empty() || more.iter().any(|m| rest.starts_with(m)))
        };
        // A title that goes on after a comma or a semicolon names more than the line: "Gorgias, Menexenus, Protagoras"
        // is not the work "Gorgias".
        let fewer: Vec<&str> = MORE.iter().copied().filter(|m| ![",", ";"].contains(m)).collect();
        begins(&title, &line, &fewer) || begins(&line, &title, &MORE)
    }
}

/// The contents as a tree: the line each line is in, which lines are works of a book of several, and where each line's
/// part of the book begins.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Outline {
    parent: Vec<Option<usize>>,
    work: Vec<bool>,
    begins: Vec<(usize, usize)>,
}

impl Outline {
    /// The work a line is in, or is.
    fn work_of(&self, ix: usize) -> Option<usize> {
        let (mut at, mut steps) = (Some(ix), 0);
        while let Some(line) = at.filter(|l| *l < self.work.len() && steps <= self.work.len()) {
            if self.work[line] {
                return Some(line);
            }
            at = self.parent[line];
            steps += 1;
        }
        None
    }
}

/// What a line of the contents is, when the works of a book are looked for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    /// Perhaps a work: not the book's title, front or back matter, or a numbered part.
    Work,
    /// Looked into for works: the book's title, an appendix, a volume, a part.
    Around,
    /// Neither: front or back matter, a book, a chapter.
    Other,
}

/// Front and back matter, which is not a work of the book: "Contents", "Title page", "Imprint", "Colophon", "Preface to
/// the Second Edition", "Endnotes 1–500". In small letters, as `tidied` leaves it.
fn is_matter(lower: &str) -> bool {
    const WHOLE: &[&str] = &[
        "cover", "front cover", "back cover", "title", "title page", "titlepage", "half title", "half-title", "half title page",
        "halftitle", "halftitlepage", "contents", "table of contents", "toc", "epigraph", "note", "notes", "footnotes", "index",
        "bibliography", "glossary", "acknowledgements", "acknowledgments", "landmarks", "illustrations", "errata",
    ];
    const FIRST: &[&str] = &["preface", "prefaces", "foreword", "endnotes", "imprint", "colophon", "uncopyright", "copyright", "dedication"];
    const BEGINS: &[&str] = &[
        "about the author", "also by ", "a note on ", "translator's note", "translator\u{2019}s note", "editor's note",
        "editor\u{2019}s note", "list of ",
    ];
    let first = lower.split(' ').next().unwrap_or_default();
    WHOLE.contains(&lower) || FIRST.contains(&first) || BEGINS.iter().any(|b| lower.starts_with(b))
}

/// A name as two names of the same thing have it in common: in small letters, without "The" before it or stops after
/// it, with "and" for "&" and one kind of apostrophe.
fn bare(name: &str) -> String {
    let name = tidied(&name.replace('&', " and ")).to_lowercase().replace('\u{2019}', "'");
    name.strip_prefix("the ").map_or(name.clone(), str::to_owned)
}

/// The most letters of a name in a footnote.
const LONGEST: usize = 32;

/// A name from the contents as a footnote gives it: "BOOK VII." becomes "bk. VII", "Chapter 3" "ch. 3". A name that is
/// too long for a footnote is not used.
#[must_use]
pub fn cited(name: &str) -> Option<String> {
    if let Some(division) = division(name) {
        return Some(division);
    }
    let name = tidied(name);
    if name.is_empty() || name.chars().count() > LONGEST {
        return None;
    }
    Some(if is_shouting(&name) { quieter(&name) } else { name })
}

/// A name as a footnote can give it: as `cited` gives it, or, when it is too long, made shorter: up to a colon or a
/// dash, or else its first words and "…" ("Preface to the Second and Third…"). Never a number the book does not give.
fn shortened(name: &str) -> Option<String> {
    const SMALL: &[&str] = &["a", "an", "and", "at", "by", "for", "from", "in", "of", "on", "or", "the", "to", "with"];
    if let Some(name) = cited(name) {
        return Some(name);
    }
    let name = tidied(name);
    if name.is_empty() {
        return None;
    }
    let name = if is_shouting(&name) { quieter(&name) } else { name };
    // Up to a colon or a dash.
    let cut = [": ", "; ", " \u{2014} ", "\u{2014}", " \u{2013} ", " - "].iter().filter_map(|m| name.find(m)).min();
    let head = cut.map(|at| tidied(&name[..at])).filter(|h| (3..=LONGEST).contains(&h.chars().count()));
    if let Some(head) = head {
        return Some(head);
    }
    // Its first words, with room for the "…", and not ending on a small word.
    let mut words: Vec<&str> = Vec::new();
    for word in name.split(' ') {
        let long = words.iter().map(|w| w.chars().count() + 1).sum::<usize>() + word.chars().count();
        if long >= LONGEST {
            break;
        }
        words.push(word);
    }
    while words.len() > 1 && words.last().is_some_and(|w| SMALL.contains(&w.to_lowercase().as_str())) {
        words.pop();
    }
    let head: String = if words.is_empty() { name.chars().take(LONGEST - 1).collect() } else { words.join(" ") };
    Some(format!("{}\u{2026}", head.trim_end_matches([',', ';', ':', '.'])))
}

/// A name with single spaces, and no stops at its end.
fn tidied(name: &str) -> String {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    name.trim_end_matches(['.', ':', ',', ';', '\u{2014}', '-']).trim().to_owned()
}

/// A numbered part of a book, as a footnote gives it: "BOOK VII." is "bk. VII", "Chapter 3" "ch. 3".
fn division(name: &str) -> Option<String> {
    let name = tidied(name);
    let mut words = name.split(' ');
    let first = words.next()?.to_lowercase();
    let short = match first.as_str() {
        "book" => Some("bk."),
        "chapter" | "chap." | "ch." => Some("ch."),
        "part" => Some("pt."),
        "section" | "sect." => Some("sec."),
        "volume" | "vol." => Some("vol."),
        "letter" => Some("letter"),
        "act" => Some("act"),
        "scene" => Some("sc."),
        "canto" => Some("canto"),
        "lecture" => Some("lecture"),
        "essay" => Some("essay"),
        _ => None,
    }?;
    let number = words.next()?.trim_end_matches(['.', ':', ',', ';']);
    is_number(number).then(|| format!("{short} {}", number_as_written(number)))
}

/// "3", "VII", "iv", "One", "first".
fn is_number(word: &str) -> bool {
    const WORDS: [&str; 28] = [
        "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "thirteen",
        "fourteen", "fifteen", "first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth",
        "tenth", "eleventh", "twelfth", "last",
    ];
    let digits = !word.is_empty() && word.chars().all(|c| c.is_ascii_digit());
    let roman = !word.is_empty() && word.chars().all(|c| "IVXLCDMivxlcdm".contains(c));
    digits || roman || WORDS.contains(&word.to_lowercase().as_str())
}

/// Roman numbers stay as they are; a number in words loses its capitals ("ONE" becomes "One").
fn number_as_written(word: &str) -> String {
    if word.chars().all(|c| "IVXLCDMivxlcdm".contains(c)) || word.chars().all(|c| c.is_ascii_digit()) {
        word.to_owned()
    } else {
        quieter(word)
    }
}

/// All in capitals, like many headings.
fn is_shouting(name: &str) -> bool {
    name.chars().any(char::is_alphabetic) && !name.chars().any(char::is_lowercase)
}

/// "THE ALLEGORY" becomes "The Allegory"; a Roman number stays as it is ("§ III", not "§ Iii").
fn quieter(name: &str) -> String {
    let word = |w: &str| {
        if w.chars().count() > 1 && is_roman(w) {
            return Some(w.to_owned());
        }
        let mut chars = w.chars();
        chars.next().map(|first| first.to_uppercase().chain(chars.flat_map(char::to_lowercase)).collect::<String>())
    };
    name.split(' ').filter_map(word).collect::<Vec<_>>().join(" ")
}

/// A Roman number in capitals as it is written: "VII", "XIV", "MCM"; not "IIII", nor a word such as "CIVIL".
fn is_roman(word: &str) -> bool {
    const PARTS: [(u32, &str); 13] = [
        (1000, "M"), (900, "CM"), (500, "D"), (400, "CD"), (100, "C"), (90, "XC"), (50, "L"), (40, "XL"), (10, "X"),
        (9, "IX"), (5, "V"), (4, "IV"), (1, "I"),
    ];
    let value = |c: char| PARTS.iter().find(|(_, p)| p.len() == 1 && p.starts_with(c)).map(|(v, _)| *v);
    let Some(values) = word.chars().map(value).collect::<Option<Vec<u32>>>() else { return false };
    // Each letter adds its value, or takes it away when a greater one follows.
    let mut number = 0i64;
    for (ix, v) in values.iter().enumerate() {
        match values.get(ix + 1) {
            Some(next) if next > v => number -= i64::from(*v),
            _ => number += i64::from(*v),
        }
    }
    // Written again the usual way, it is the same.
    let mut written = String::new();
    for (v, p) in PARTS {
        while number >= i64::from(v) && written.len() <= word.len() {
            written.push_str(p);
            number -= i64::from(v);
        }
    }
    !word.is_empty() && written == word
}

#[cfg(test)]
mod tests {
    use super::{Block, Book, Chapter, Entry, Kind, Span, cited, shortened};

    fn block(kind: Kind, text: &str) -> Block {
        Block { kind, spans: vec![Span { text: text.to_owned(), italic: false }] }
    }

    fn chapter(blocks: Vec<Block>) -> Chapter {
        Chapter { blocks, ..Chapter::default() }
    }

    fn entry(depth: u8, name: &str, chapter: usize) -> Entry {
        Entry { depth, name: name.to_owned(), chapter, block: 0 }
    }

    #[test]
    fn a_place_is_named_by_the_heading_nearest_before_it() {
        let (h2, h3, p) = (Kind::Heading(2), Kind::Heading(3), Kind::Paragraph);
        let long = "Of the Different Kinds of Government and Their Corruptions";
        let book = Book {
            chapters: vec![
                // Several sections in one file.
                chapter(vec![block(h2, "Preface"), block(p, "a"), block(h2, "Second Thoughts"), block(p, "b"), block(h2, "Third")]),
                // Words before the heading.
                chapter(vec![block(p, "An epigraph."), block(h2, "Letter VII"), block(p, "c")]),
                // A section too long to cite, in a book.
                chapter(vec![block(h2, "BOOK III"), block(p, "d"), block(h3, "Of Laws"), block(p, "e"), block(h3, long), block(p, "f")]),
            ],
            // Lines of the contents too long to cite.
            contents: vec![entry(0, long, 0), entry(0, long, 1), entry(0, long, 2)],
            ..Book::default()
        };
        assert_eq!(book.place_name(0, 3), "Second Thoughts");
        assert_eq!(book.place_name(0, 1), "Preface");
        // The heading after the words is not theirs; the line of the contents they are under is, made shorter, and
        // not the number of the file ("ch. 2"), which is not a chapter of the book.
        assert_eq!(book.place_name(1, 0), "Of the Different Kinds\u{2026}");
        assert_eq!(book.place_name(1, 2), "letter VII");
        assert_eq!(book.place_name(2, 5), "bk. III", "not the section of laws before it");
        assert_eq!(book.place_name(2, 3), "Of Laws");
    }

    #[test]
    fn a_heading_straight_after_a_numbered_part_is_its_title() {
        let (h2, h3, h4, p) = (Kind::Heading(2), Kind::Heading(3), Kind::Heading(4), Kind::Paragraph);
        let book = Book {
            chapters: vec![
                chapter(vec![
                    block(h2, "CHAPTER III"),
                    block(h3, "A Caucus-Race and a Long Tale"),
                    block(p, "They were indeed a queer-looking party."),
                    block(h4, "The Prize"),
                    block(p, "But who is to give the prizes?"),
                ]),
                // A heading too long to cite, with nothing around it.
                chapter(vec![block(h2, "Preface to the Second and Third Editions"), block(p, "a")]),
                chapter(vec![block(p, "No heading.")]),
            ],
            ..Book::default()
        };
        assert_eq!(book.place_name(0, 2), "ch. III", "not the chapter's title");
        assert_eq!(book.place_name(0, 4), "The Prize", "a section of the chapter, after words");
        assert_eq!(book.place_name(1, 1), "Preface to the Second and Third\u{2026}");
        // Only a place the book gives no name has the number of its file.
        assert_eq!(book.place_name(2, 0), "ch. 3");
    }

    #[test]
    fn a_work_is_named_only_in_a_book_of_several() {
        let book = |title: &str, contents: Vec<Entry>| Book {
            title: Some(title.to_owned()),
            chapters: (0..4).map(|_| chapter(vec![block(Kind::Paragraph, "a")])).collect(),
            contents,
            ..Book::default()
        };
        // The work is the book itself.
        let republic = book("The Republic", vec![entry(0, "Notes", 0), entry(0, "THE REPUBLIC", 0), entry(1, "Book VII", 1)]);
        assert_eq!(republic.place_name(1, 0), "bk. VII");
        // The book itself, with more words.
        let novel = book("The Brothers Karamazov: A Novel", vec![entry(0, "Cover", 0), entry(0, "THE BROTHERS KARAMAZOV", 0), entry(1, "Book I", 1)]);
        assert_eq!(novel.place_name(1, 0), "bk. I");
        // The book itself, written otherwise.
        let austen = book("Pride & Prejudice", vec![entry(0, "Title Page", 0), entry(0, "Pride and Prejudice", 1), entry(1, "Chapter 1", 1)]);
        assert_eq!(austen.place_name(1, 0), "ch. 1");
        // Only one line beside front matter, whatever it is called.
        let alone = book("Critique of Pure Reason", vec![entry(0, "Preface", 0), entry(0, "Introduction", 1), entry(1, "Section II", 1)]);
        assert_eq!(alone.place_name(1, 0), "sec. II");
        // Parts of the book without a number, several of them.
        let kant = book(
            "Critique of Pure Reason",
            vec![entry(0, "Preface", 0), entry(0, "Introduction", 1), entry(1, "Section II", 1), entry(0, "Of Method", 2), entry(1, "Section II", 2)],
        );
        assert_eq!(kant.place_name(1, 0), "Introduction, sec. II");
        assert_eq!(kant.place_name(2, 0), "Of Method, sec. II");
        // Only one line at the top.
        let wrapped = book("Plato", vec![entry(0, "The Republic", 0), entry(1, "Book VII", 1)]);
        assert_eq!(wrapped.place_name(1, 0), "bk. VII");
        // Only the contents.
        let contents = book("Plato", vec![entry(0, "Cover", 0), entry(0, "Contents", 0), entry(1, "Chapter 2", 1)]);
        assert_eq!(contents.place_name(1, 0), "ch. 2");
        // A section that is not numbered, in a book of several works, has its work too.
        let several = book("Dialogues", vec![entry(0, "Euthyphro", 0), entry(0, "The Laws", 1), entry(1, "Prelude", 1)]);
        assert_eq!(several.place_name(1, 0), "Laws, Prelude");
        assert_eq!(several.place_name(0, 0), "Euthyphro");
        // The works are under a line that holds them all, beside front matter.
        let complete = book(
            "Plato",
            vec![
                entry(0, "Imprint", 0),
                entry(0, "Complete Works", 0),
                entry(1, "The Republic", 1),
                entry(2, "Introduction and Analysis", 1),
                entry(2, "Book VII", 2),
                entry(1, "Laws", 3),
                entry(2, "Book VII", 3),
            ],
        );
        assert_eq!(complete.place_name(1, 0), "Republic, Introduction and Analysis");
        assert_eq!(complete.place_name(2, 0), "Republic, bk. VII");
        assert_eq!(complete.place_name(3, 0), "Laws, bk. VII");
    }

    #[test]
    fn works_are_found_in_groups_and_a_book_of_one_never_names_it() {
        let book = |title: &str, contents: Vec<Entry>| Book {
            title: Some(title.to_owned()),
            chapters: (0..8).map(|_| chapter(vec![block(Kind::Paragraph, "a")])).collect(),
            contents,
            ..Book::default()
        };
        // Works in groups of works.
        let grouped = book(
            "Plato",
            vec![
                entry(0, "Early Dialogues", 0),
                entry(1, "Euthyphro", 0),
                entry(2, "Introduction", 0),
                entry(2, "Euthyphro", 1),
                entry(1, "Apology", 2),
                entry(2, "Introduction", 2),
                entry(0, "Middle Dialogues", 3),
                entry(1, "The Republic", 3),
                entry(2, "Introduction", 3),
                entry(2, "Book VII", 4),
                entry(1, "Phaedrus", 5),
                entry(2, "Introduction", 5),
            ],
        );
        assert_eq!(grouped.place_name(0, 0), "Euthyphro, Introduction");
        assert_eq!(grouped.place_name(1, 0), "Euthyphro");
        assert_eq!(grouped.place_name(3, 0), "Republic, Introduction");
        assert_eq!(grouped.place_name(4, 0), "Republic, bk. VII");
        assert_eq!(grouped.place_name(5, 0), "Phaedrus, Introduction");
        // Works beside an introduction to them all, and a work alone in an appendix.
        let beside = book(
            "Plato",
            vec![
                entry(0, "Introduction", 0),
                entry(1, "The Author", 0),
                entry(0, "Complete Works", 1),
                entry(1, "The Republic", 1),
                entry(2, "Book VII", 1),
                entry(1, "Laws", 2),
                entry(2, "Book VII", 2),
                entry(0, "Appendix II", 3),
                entry(1, "Eryxias", 3),
                entry(2, "Introduction", 3),
                entry(2, "Eryxias", 4),
            ],
        );
        assert_eq!(beside.place_name(1, 0), "Republic, bk. VII");
        assert_eq!(beside.place_name(2, 0), "Laws, bk. VII");
        assert_eq!(beside.place_name(3, 0), "Eryxias, Introduction");
        assert_eq!(beside.place_name(4, 0), "Eryxias");
        // A book of one work, whatever its title says; and a title that names several works.
        let odyssey = book("Homer's Odyssey", vec![entry(0, "Introduction", 0), entry(0, "The Odyssey", 1), entry(1, "Book IX", 2)]);
        assert_eq!(odyssey.place_name(2, 0), "bk. IX");
        let three = book(
            "Gorgias, Menexenus, Protagoras",
            vec![
                entry(0, "Gorgias", 0),
                entry(1, "Introduction", 0),
                entry(0, "Menexenus", 1),
                entry(1, "Introduction", 1),
                entry(0, "Protagoras", 2),
                entry(1, "Introduction", 2),
            ],
        );
        assert_eq!(three.place_name(0, 0), "Gorgias, Introduction");
        assert_eq!(three.place_name(2, 0), "Protagoras, Introduction");
    }

    #[test]
    fn names_are_cited_short() {
        assert_eq!(cited("BOOK VII.").as_deref(), Some("bk. VII"));
        assert_eq!(cited("Chapter 3").as_deref(), Some("ch. 3"));
        assert_eq!(cited("CHAPTER ONE").as_deref(), Some("ch. One"));
        assert_eq!(cited("Book I: The Allegory of the Cave and the Divided Line").as_deref(), Some("bk. I"));
        assert_eq!(cited("INTRODUCTION").as_deref(), Some("Introduction"));
        assert_eq!(cited("Preface").as_deref(), Some("Preface"));
        assert_eq!(cited("Of the Different Kinds of Government and Their Corruptions"), None);
        assert_eq!(cited("   "), None);
        // A Roman number stays as it is.
        assert_eq!(cited("\u{a7} III").as_deref(), Some("\u{a7} III"));
        assert_eq!(cited("APPENDIX XIV").as_deref(), Some("Appendix XIV"));
        assert_eq!(cited("THE CIVIL LIST").as_deref(), Some("The Civil List"));
        assert_eq!(cited("IIII MIND").as_deref(), Some("Iiii Mind"));
        // Made shorter when too long: up to a colon or a dash, else the first words.
        assert_eq!(shortened("Preface to the Second and Third Editions").as_deref(), Some("Preface to the Second and Third\u{2026}"));
        assert_eq!(shortened("Excursus on the Relation of the Laws of Plato to the Institutions of Crete").as_deref(), Some("Excursus on the Relation\u{2026}"));
        assert_eq!(shortened("The Transcendental Aesthetic: Of Space and of Time").as_deref(), Some("The Transcendental Aesthetic"));
        assert_eq!(shortened("Prolegomena \u{2014} to any future metaphysics that will be able to come forward").as_deref(), Some("Prolegomena"));
        assert_eq!(shortened(&"a".repeat(50)).map(|s| s.chars().count()), Some(32));
        assert_eq!(shortened("Preface").as_deref(), Some("Preface"));
        assert_eq!(shortened(" "), None);
    }
}
