//! The words of pages that are only pictures: a book that was scanned without its words. Windows reads them on this PC
//! (cb-ocr). A page near sight that has no text is drawn again, large enough to be read well, and read on a background
//! thread, one page at a time; from then on its words can be selected, quoted, marked and found as on any other page.
//! What was read is kept: with the book while it is open, and in the cache folder, so that a book opened again is quick.

use std::collections::HashSet;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use cb_pdf::{Book, GivenWord, PageText};
use gpui_kit::{Context, Window};

use super::ReaderScreen;
use crate::set_status;

/// Pixels to a point for reading: 300 to the inch, as books are scanned.
const SHARP: f32 = 300. / 72.;
/// No side of the picture is longer than this, in pixels: the reader takes no more.
const LONGEST: f32 = 8000.;

/// Where what was read is kept between one opening of a book and the next.
static KEPT_IN: OnceLock<PathBuf> = OnceLock::new();

/// Keeps the words read in pictures of pages in this folder (the app's cache folder). Without it they are kept only
/// while the book is open.
pub fn keep_read_pages_in(folder: PathBuf) {
    let _ = KEPT_IN.set(folder);
}

/// The reading of a book's pictures.
#[derive(Default)]
pub(super) struct Reading {
    /// The pages read, or found to need no reading. The book holds the words read.
    read: HashSet<usize>,
    /// Something is being read, or what was kept is being looked out.
    busy: bool,
    /// What was kept was looked out.
    looked: bool,
    /// Where this book's pages are kept; None when they can't be.
    kept: Option<PathBuf>,
    /// This PC can't read the words of pictures.
    cannot: bool,
    /// Some page of the book is only a picture.
    pictures: bool,
}

/// What was seen of a page.
enum Seen {
    /// Its words, read in its picture.
    Read(Arc<PageText>),
    /// It has words of its own.
    Own,
}

/// Why the page cannot be read.
enum Unread {
    NoReader,
    Other,
}

impl ReaderScreen {
    /// Whether a page has words that can be selected (its own, or read in its picture).
    pub fn has_words(&self, page: usize) -> bool {
        self.texts.get(&page).is_some_and(|t| !t.chars.is_empty())
    }

    /// Whether the words sought in the book were found on a page.
    pub fn found_on(&self, page: usize) -> bool {
        self.finding.as_ref().is_some_and(|f| !f.on_page(page).is_empty())
    }

    /// What to say when words are sought on a page that has none.
    pub(super) fn why_no_words(&self, page: usize) -> &'static str {
        if self.reading.cannot {
            "The words of this book can't be read on this PC."
        } else if !self.reading.read.contains(&page) {
            "The words of this page are being read."
        } else {
            "This page is a picture; its words can't be selected."
        }
    }

    /// Reads the next page near sight that is only a picture, unless something is being read.
    pub(super) fn read_pictures(&mut self, in_sight: Range<usize>, near: Range<usize>, window: &Window, cx: &mut Context<Self>) {
        let Some(open) = self.open.as_ref() else { return };
        // Words read a moment ago stay, even when the page's own (empty) text came after them.
        for page in near.clone() {
            if self.reading.read.contains(&page)
                && self.texts.get(&page).is_some_and(|t| t.chars.is_empty())
                && let Some(read) = open.book.given(page).filter(|t| !t.chars.is_empty())
            {
                self.texts.insert(page, read);
            }
        }
        if self.reading.busy || self.reading.cannot {
            return;
        }
        if !self.reading.looked {
            let book = open.book.clone();
            return self.look_out_kept(book, cx);
        }
        let wanted = |page: &usize| {
            !self.reading.read.contains(page) && self.texts.get(page).is_some_and(|t| t.chars.is_empty())
        };
        // While words are sought in the book, the rest of its pictures are read too, one after another, so that the words
        // are found on them.
        let rest = || {
            let sought = self.finding.is_some() && self.reading.pictures;
            sought.then(|| (0..open.sizes.len()).find(|p| !self.reading.read.contains(p) && !self.has_words(*p))).flatten()
        };
        let Some(page) = in_sight.chain(near).find(wanted).or_else(rest) else { return };
        let (book, size, kept) = (open.book.clone(), open.sizes[page], self.reading.kept.clone());
        self.reading.busy = true;
        let reading = cx.background_executor().spawn(async move { read_page(&book, page, size, kept.as_deref()) });
        cx.spawn_in(window, async move |this, cx| {
            let read = reading.await;
            this.update_in(cx, |this, window, cx| {
                this.reading.busy = false;
                match read {
                    Ok(Seen::Read(text)) => {
                        this.reading.pictures |= !text.chars.is_empty();
                        this.texts.insert(page, text);
                        this.reading.read.insert(page);
                        this.search_page(page, cx);
                    }
                    Ok(Seen::Own) => {
                        this.reading.read.insert(page);
                    }
                    Err(Unread::NoReader) => {
                        this.reading.cannot = true;
                        this.said_picture = true;
                        set_status(window, cx, "The words of this book can't be read on this PC.");
                    }
                    // It is not tried again while the book is open.
                    Err(Unread::Other) => {
                        this.reading.read.insert(page);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Gives the book what was read in its pictures before, the first time.
    fn look_out_kept(&mut self, book: Book, cx: &mut Context<Self>) {
        let Some(path) = self.row.as_ref().map(|r| r.path.clone()) else { return };
        self.reading.busy = true;
        let looking = cx.background_executor().spawn(async move {
            let kept = KEPT_IN.get().and_then(|folder| folder_of(folder, &path));
            let pages = kept.as_deref().map(|kept| kept_pages(kept, &book)).unwrap_or_default();
            (kept, pages)
        });
        cx.spawn(async move |this, cx| {
            let (kept, pages) = looking.await;
            this.update(cx, |this, cx| {
                (this.reading.busy, this.reading.looked, this.reading.kept) = (false, true, kept);
                this.reading.pictures |= !pages.is_empty();
                for (page, text) in pages {
                    this.texts.insert(page, text);
                    this.reading.read.insert(page);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

/// Reads a page's picture, gives the book its words and keeps them. On a background thread.
fn read_page(book: &Book, page: usize, (wide, high): (f32, f32), kept: Option<&Path>) -> Result<Seen, Unread> {
    if !book.text(page).chars.is_empty() {
        return Ok(Seen::Own);
    }
    let scale = SHARP.min(LONGEST / wide.max(high).max(1.));
    let drawn = book.draw(page, scale);
    let lines = match cb_ocr::read(&drawn.bgra, drawn.width, drawn.height) {
        Ok(lines) => lines,
        Err(cb_ocr::Unread::NoReader) => return Err(Unread::NoReader),
        Err(_) => return Err(Unread::Other),
    };
    // The picture may have been drawn smaller than asked.
    let (kx, ky) = (wide / drawn.width as f32, high / drawn.height as f32);
    let lines: Vec<Vec<GivenWord>> = lines
        .into_iter()
        .map(|line| line.words.into_iter().map(|w| (w.text, [w.x0 * kx, w.y0 * ky, w.x1 * kx, w.y1 * ky])).collect())
        .collect();
    if let Some(kept) = kept {
        keep(kept, page, &lines);
    }
    let text = Arc::new(PageText::of_lines(&lines));
    book.give_text(page, text.clone());
    Ok(Seen::Read(text))
}

/// The folder for a book's pages: named for the file's size and the time it was last changed, so a file that is
/// changed is read again.
fn folder_of(folder: &Path, book: &Path) -> Option<PathBuf> {
    let about = std::fs::metadata(book).ok()?;
    let changed = about.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
    Some(folder.join(format!("{}-{changed}", about.len())))
}

/// Writes a page's words: a line for each word (left, top, right, bottom, the word, between tabs), an empty line
/// between the lines of the page. Written beside and then put in place, so a half written page is never read.
fn keep(folder: &Path, page: usize, lines: &[Vec<GivenWord>]) {
    let mut out = String::from("words\n");
    for line in lines {
        for (word, [x0, y0, x1, y1]) in line {
            out.push_str(&format!("{x0}\t{y0}\t{x1}\t{y1}\t{}\n", word.replace(['\t', '\n', '\r'], " ")));
        }
        out.push('\n');
    }
    let (part, whole) = (folder.join(format!("{page}.part")), folder.join(format!("{page}.txt")));
    let written = std::fs::create_dir_all(folder).and_then(|()| std::fs::write(&part, out)).and_then(|()| std::fs::rename(&part, &whole));
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
}

/// A page's words as `keep` wrote them.
fn kept_page(file: &Path) -> Option<Vec<Vec<GivenWord>>> {
    let text = std::fs::read_to_string(file).ok()?;
    let mut rows = text.lines();
    (rows.next()? == "words").then_some(())?;
    let mut lines = vec![Vec::new()];
    for row in rows {
        if row.is_empty() {
            lines.push(Vec::new());
            continue;
        }
        let mut parts = row.splitn(5, '\t');
        let mut number = || parts.next()?.parse::<f32>().ok();
        let place = [number()?, number()?, number()?, number()?];
        lines.last_mut()?.push((parts.next()?.to_owned(), place));
    }
    lines.retain(|l| !l.is_empty());
    Some(lines)
}

/// Every page of the book that was read before, given to the book.
fn kept_pages(folder: &Path, book: &Book) -> Vec<(usize, Arc<PageText>)> {
    let Ok(files) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut pages = Vec::new();
    for file in files.flatten() {
        let path = file.path();
        let page = path.file_name().and_then(|n| n.to_str()?.strip_suffix(".txt")?.parse::<usize>().ok());
        let Some(page) = page.filter(|p| *p < book.pages()) else { continue };
        let Some(lines) = kept_page(&path) else { continue };
        let text = Arc::new(PageText::of_lines(&lines));
        book.give_text(page, text.clone());
        pages.push((page, text));
    }
    pages
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_kept_is_read_back_as_it_was() {
        let folder = std::env::temp_dir().join(format!("cb-read-pages-{}", std::process::id()));
        let lines = vec![
            vec![("All".to_owned(), [50., 62., 68., 70.]), ("men".to_owned(), [74., 62., 92., 70.5])],
            vec![("know.".to_owned(), [50., 80., 80., 88.])],
        ];
        keep(&folder, 2, &lines);
        keep(&folder, 0, &[]);
        assert_eq!(kept_page(&folder.join("2.txt")), Some(lines));
        assert_eq!(kept_page(&folder.join("0.txt")), Some(Vec::new()));
        assert!(!folder.join("2.part").exists());
        let _ = std::fs::remove_dir_all(&folder);
    }
}
