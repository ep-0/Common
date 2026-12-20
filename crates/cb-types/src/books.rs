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
