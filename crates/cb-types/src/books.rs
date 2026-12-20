//! Books that are read beside an essay: PDF files, which stay where they are and are never changed, and the passages
//! marked in them.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::ids::{BookId, BookMarkId, Timestamp};

/// What is kept about a PDF file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BookFile {
    pub id: BookId,
    pub path: PathBuf,
    /// As the person wrote them, or else as the file says. Many files say nothing.
    pub title: Option<String>,
    pub author: Option<String>,
    /// The page it was left at, counted from 0, and how much of that page was scrolled away (0 to 1).
    pub page: u32,
    pub place: f32,
    /// Times the size it is printed in; 0 = as wide as the window allows.
    pub zoom: f32,
    pub opened_at: Timestamp,
}

impl BookFile {
    /// Its title, or the name of the file.
    #[must_use]
    pub fn name(&self) -> String {
        let file = || self.path.file_stem().map(|s| s.to_string_lossy().into_owned());
        self.title.clone().filter(|t| !t.trim().is_empty()).or_else(file).unwrap_or_else(|| "Book".into())
    }

    /// The book as a work that footnotes cite, as a reading is one. Its address is the book itself, so that two files
    /// with one title stay two works, and a footnote can lead back to the file.
    #[must_use]
    pub fn as_source(&self) -> crate::Resource {
        crate::Resource {
            id: crate::ResourceId::new(),
            kind: crate::ResourceKind::Book,
            title: self.name(),
            authors: self.author.iter().filter(|a| !a.trim().is_empty()).cloned().collect(),
            year: None,
            venue: None,
            doi: None,
            url: format!("{BOOK_ADDRESS}{}", self.id),
            oa_url: None,
            snippet: None,
            citations: None,
            hits: Vec::new(),
        }
    }
}

/// How the address of a book that is cited begins.
const BOOK_ADDRESS: &str = "common-book:";

/// The book a cited work stands for, when it is one read beside an essay.
#[must_use]
pub fn book_of(source: &crate::Resource) -> Option<BookId> {
    source.url.strip_prefix(BOOK_ADDRESS)?.parse().ok()
}

/// A passage marked in a book. One that goes on on the next page is marked on both.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BookMark {
    pub id: BookMarkId,
    pub book: BookId,
    /// Counted from 0.
    pub page: u32,
    /// Where it is in the text of the page, in bytes.
    pub start: u32,
    pub end: u32,
    pub words: String,
    /// The page number as printed.
    pub label: String,
    pub created_at: Timestamp,
}
