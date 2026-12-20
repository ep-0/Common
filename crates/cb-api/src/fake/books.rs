//! The books read beside an essay. The files themselves are read by the screen.

use std::path::PathBuf;

use cb_types::{BookFile, BookId, BookMark, BookMarkId, Timestamp};

use super::state::not_found;
use crate::CoreError;

#[derive(Default)]
pub(super) struct Books {
    /// The one opened last at the end.
    files: Vec<BookFile>,
    /// With whether it was deleted.
    marks: Vec<(BookMark, bool)>,
}

/// Windows compares names without case, and `/` is `\`.
fn key(path: &std::path::Path) -> String {
    path.to_string_lossy().to_lowercase().replace('/', "\\")
}

impl Books {
    pub(super) fn open(&mut self, path: PathBuf) -> BookFile {
        let mut book = match self.files.iter().position(|b| key(&b.path) == key(&path)) {
            Some(ix) => self.files.remove(ix),
            None => BookFile {
                id: BookId::new(),
                path: PathBuf::new(),
                title: None,
                author: None,
                page: 0,
                place: 0.,
                zoom: 0.,
                opened_at: Timestamp::now(),
            },
        };
        (book.path, book.opened_at) = (path, Timestamp::now());
        self.files.push(book.clone());
        book
    }

    pub(super) fn all(&self) -> Vec<BookFile> {
        self.files.iter().rev().cloned().collect()
    }

    pub(super) fn one(&mut self, id: BookId) -> Result<&mut BookFile, CoreError> {
        self.files.iter_mut().find(|b| b.id == id).ok_or_else(|| not_found("book"))
    }

    pub(super) fn found(&mut self, id: BookId, path: PathBuf) -> Result<BookFile, CoreError> {
        if let Some(there) = self.files.iter().find(|b| key(&b.path) == key(&path)) {
            return Ok(there.clone());
        }
        let book = self.one(id)?;
        book.path = path;
        Ok(book.clone())
    }

    pub(super) fn name(&mut self, id: BookId, title: Option<String>, author: Option<String>) -> Result<(), CoreError> {
        let there = |s: Option<String>| s.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
        let book = self.one(id)?;
        (book.title, book.author) = (there(title), there(author));
        Ok(())
    }

    pub(super) fn leave(&mut self, id: BookId, page: u32, place: f32, zoom: f32) -> Result<(), CoreError> {
        let book = self.one(id)?;
        (book.page, book.place, book.zoom) = (page, place, zoom);
        Ok(())
    }

    pub(super) fn marks(&self, book: BookId) -> Vec<BookMark> {
        let mut there: Vec<BookMark> =
            self.marks.iter().filter(|(m, deleted)| m.book == book && !deleted).map(|(m, _)| m.clone()).collect();
        there.sort_by_key(|m| (m.page, m.start));
        there
    }

    pub(super) fn keep_mark(&mut self, mark: BookMark) -> Result<(), CoreError> {
        self.one(mark.book)?;
        if !self.marks.iter().any(|(m, _)| m.id == mark.id) {
            self.marks.push((mark, false));
        }
        Ok(())
    }

    pub(super) fn delete_mark(&mut self, id: BookMarkId, deleted: bool) -> Result<(), CoreError> {
        let found = self.marks.iter_mut().find(|(m, _)| m.id == id).ok_or_else(|| not_found("mark"))?;
        found.1 = deleted;
        Ok(())
    }
}
