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
    package::read(&mut Parts { zip, read: 0 })
}

/// The files in the zip, read with limits.
pub(crate) struct Parts<R> {
    zip: zip::ZipArchive<R>,
    /// Bytes of chapters read so far.
    read: u64,
}

impl<R: Read + Seek> Parts<R> {
    /// The file at `name`, as text, if it is there.
    pub(crate) fn text(&mut self, name: &str) -> Result<Option<String>, EpubError> {
        // Some books name their files with other capitals than their links do.
        let wanted = name.to_lowercase();
        let found = self.zip.index_for_name(name).or_else(|| {
            (0..self.zip.len()).find(|ix| self.zip.name_for_index(*ix).is_some_and(|n| n.to_lowercase() == wanted))
        });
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

/// A part of the book as XML. The XHTML of books often uses HTML's names for letters (`&nbsp;`), which XML does not
/// know: they are put as numbers first.
pub(crate) fn xml(text: &str) -> Result<roxmltree::Document<'_>, String> {
    let options = roxmltree::ParsingOptions { allow_dtd: true, nodes_limit: MOST_NODES, ..roxmltree::ParsingOptions::default() };
    roxmltree::Document::parse_with_options(text, options).map_err(|e| e.to_string())
}

impl Book {
    /// Where a place in the book is, as a footnote says it: "bk. VII", "ch. 3", "Preface". It is the line of the
    /// contents that the place is under, when that is short; else the chapter's own heading; else its number.
    #[must_use]
    pub fn place_name(&self, chapter: usize, block: usize) -> String {
        let under = self.contents.iter().enumerate().filter(|(_, e)| (e.chapter, e.block) <= (chapter, block));
        let under = under.max_by_key(|(ix, e)| (e.chapter, e.block, *ix)).map(|(ix, _)| ix);
        let heading = self.chapters.get(chapter).and_then(|c| {
            c.blocks.iter().find(|b| matches!(b.kind, Kind::Heading(_))).map(Block::text)
        });
        under
            .and_then(|ix| self.cited_with_parts(ix))
            .or_else(|| heading.as_deref().and_then(cited))
            .unwrap_or_else(|| format!("ch. {}", chapter + 1))
    }

    /// A line of the contents with the book or the part it is in, when the contents say so: "bk. I, ch. 2".
    fn cited_with_parts(&self, ix: usize) -> Option<String> {
        let entry = &self.contents[ix];
        let mut names = vec![cited(&entry.name)?];
        let mut depth = entry.depth;
        for outer in self.contents[..ix].iter().rev() {
            if outer.depth >= depth {
                continue;
            }
            depth = outer.depth;
            match cited(&outer.name) {
                Some(name) if ["bk. ", "pt. ", "vol. "].iter().any(|p| name.starts_with(p)) => names.insert(0, name),
                _ => break,
            }
        }
        Some(names.join(", "))
    }
}

/// A name from the contents as a footnote gives it: "BOOK VII." becomes "bk. VII", "Chapter 3" "ch. 3". A name that is
/// too long for a footnote is not used.
#[must_use]
pub fn cited(name: &str) -> Option<String> {
    const LONGEST: usize = 32;
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let name = name.trim_end_matches(['.', ':', ',', ';', '\u{2014}', '-']).trim();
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
    };
    if let (Some(short), Some(number)) = (short, words.next()) {
        let number = number.trim_end_matches(['.', ':', ',', ';']);
        if is_number(number) {
            return Some(format!("{short} {}", number_as_written(number)));
        }
    }
    if name.is_empty() || name.chars().count() > LONGEST {
        return None;
    }
    Some(if is_shouting(name) { quieter(name) } else { name.to_owned() })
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

/// "THE ALLEGORY" becomes "The Allegory".
fn quieter(name: &str) -> String {
    let word = |w: &str| {
        let mut chars = w.chars();
        chars.next().map(|first| first.to_uppercase().chain(chars.flat_map(char::to_lowercase)).collect::<String>())
    };
    name.split(' ').filter_map(word).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::cited;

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
    }
}
