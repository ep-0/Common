//! The words of pages that are only pictures: a book that was scanned without its words. Windows reads them on this PC
//! (cb-ocr). A page near sight that has no text is drawn again, large enough to be read well, and read on a background
//! thread, one page at a time; from then on its words can be selected, quoted, marked and found as on any other page.
//! What was read is kept: with the book while it is open, and in the cache folder, so that a book opened again is quick.
//! What was kept is read back a page at a time, as the pages come near sight.

use std::collections::HashSet;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Once, OnceLock};
use std::time::{Duration, SystemTime};

use cb_pdf::{Book, GivenWord, PageText};
use gpui_kit::{Context, Window};

use super::ReaderScreen;
use crate::set_status;

/// Pixels to a point for reading: 300 to the inch, as books are scanned.
const SHARP: f32 = 300. / 72.;
/// No side of the picture is longer than this, in pixels: the reader takes no more.
const LONGEST: f32 = 8000.;
/// Pixels to a point for a first look at a page, as on the screen.
const GLANCE: f32 = 1.;
/// How many pages at each end of a book may be its covers, outside and in. A dark page anywhere else may be a plate: a
/// picture with its words under it.
const COVERS: usize = 2;

/// The folder of a book not opened for this long is taken away, and so are all but this many of the newest.
const UNUSED: Duration = Duration::from_secs(90 * 24 * 60 * 60);
const FOLDERS: usize = 200;
/// How much of the beginning and of the end of a file tells it from another of the same size and time.
const ENDS: u64 = 64 << 10;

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
            return self.look_out_kept(cx);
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

    /// Looks out where what was read in the book's pictures before is kept, the first time. The pages are read from
    /// there one by one as they are wanted (`read_page`).
    fn look_out_kept(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.row.as_ref().map(|r| r.path.clone()) else { return };
        self.reading.busy = true;
        let looking = cx.background_executor().spawn(async move {
            let folder = KEPT_IN.get()?;
            prune_once(folder);
            let kept = folder_of(folder, &path)?;
            // It is used now: it is not taken away for a while.
            if kept.is_dir() {
                used_now(&kept);
            }
            // A page with words was kept: some page of the book is a picture. (A page read with none is kept as "words"
            // alone.)
            let words = |f: std::fs::DirEntry| {
                f.path().extension().is_some_and(|e| e == "txt") && f.metadata().is_ok_and(|m| m.len() > "words\n".len() as u64)
            };
            let any = std::fs::read_dir(&kept).is_ok_and(|mut files| files.any(|f| f.is_ok_and(words)));
            Some((kept, any))
        });
        cx.spawn(async move |this, cx| {
            let looked = looking.await;
            this.update(cx, |this, cx| {
                (this.reading.busy, this.reading.looked) = (false, true);
                this.reading.pictures |= looked.as_ref().is_some_and(|(_, any)| *any);
                this.reading.kept = looked.map(|(kept, _)| kept);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

/// Reads a page's picture, gives the book its words and keeps them; or what was kept of it before. On a background
/// thread.
fn read_page(book: &Book, page: usize, (wide, high): (f32, f32), kept: Option<&Path>) -> Result<Seen, Unread> {
    if let Some(lines) = kept.and_then(|kept| kept_page(&kept.join(format!("{page}.txt")))) {
        let text = Arc::new(PageText::of_lines(&lines));
        book.give_text(page, text.clone());
        return Ok(Seen::Read(text));
    }
    if !book.text_shared(page).chars.is_empty() {
        return Ok(Seen::Own);
    }
    // A blank leaf or a cover is not read: there are no words in it, and drawing it large enough to read costs much.
    // Nothing is kept for it: it is looked at again the next time the book is opened, so a page of text taken for one is
    // not kept as having no words.
    if book.draw_to_read(page, GLANCE).is_some_and(|glance| passed_over(&glance, page, book.pages())) {
        let text = Arc::new(PageText::default());
        book.give_text(page, text.clone());
        return Ok(Seen::Read(text));
    }
    let scale = SHARP.min(LONGEST / wide.max(high).max(1.));
    // A page that could not be drawn is not read: in a blank picture nothing would be found, and kept as its words.
    let Some(drawn) = book.draw_to_read(page, scale) else { return Err(Unread::Other) };
    let lines = match cb_ocr::read(&drawn.bgra, drawn.width, drawn.height) {
        Ok(lines) => lines,
        Err(cb_ocr::Unread::NoReader) => return Err(Unread::NoReader),
        Err(_) => return Err(Unread::Other),
    };
    // The picture may have been drawn smaller than asked.
    let (kx, ky) = (wide / drawn.width as f32, high / drawn.height as f32);
    let mut lines: Vec<Vec<GivenWord>> = lines
        .into_iter()
        .map(|line| line.words.into_iter().map(|w| (w.text, [w.x0 * kx, w.y0 * ky, w.x1 * kx, w.y1 * ky])).collect())
        .collect();
    // What the page, the pages near it that were read, and the rest of the book say are words.
    let near = (page.saturating_sub(4)..page + 5).filter(|p| *p != page).filter_map(|p| book.given(p));
    let mut texts: Vec<String> = near.map(|t| t.text.clone()).collect();
    texts.extend(lines.iter().map(|l| l.iter().map(|w| w.0.as_str()).collect::<Vec<_>>().join(" ")));
    let here = cb_pdf::Lexicon::of(texts.iter().map(String::as_str));
    let book_words = book.lexicon_ready();
    without_note_marks(&mut lines, |w| here.has(w) || book_words.as_ref().is_some_and(|b| b.has(w)));
    if let Some(kept) = kept {
        keep(kept, page, &lines);
    }
    let text = Arc::new(PageText::of_lines(&lines));
    book.give_text(page, text.clone());
    Ok(Seen::Read(text))
}

/// Takes off the note marks that Windows reads as a figure glued to the word before them ("reason1", "qualities.1"), or
/// as an "l" after its full stop ("qualities.l"), where the word without it is one the book has. An "l" straight after a
/// small letter ("reasonl") is left: that might be a word the book has nowhere else. Short words ("vol.1"), figures
/// ("11.") and Roman numerals are left too.
fn without_note_marks(lines: &mut [Vec<GivenWord>], known: impl Fn(&str) -> bool) {
    for (word, _) in lines.iter_mut().flatten() {
        let mut back = word.chars().rev();
        let (Some(last), Some(before)) = (back.next(), back.next()) else { continue };
        let stem = &word[..word.len() - last.len_utf8()];
        let core = stem.trim_end_matches(['.', ',', ';', ':']).to_lowercase();
        let after_stop = matches!(before, '.' | ',' | ';' | ':');
        let mark = match last {
            '1'..='9' => before.is_lowercase() || after_stop,
            'l' => after_stop,
            _ => false,
        };
        if mark && core.chars().count() >= 4 && core.chars().all(char::is_alphabetic) && known(&core) {
            let keep = stem.len();
            word.truncate(keep);
        }
    }
}

/// Whether the picture of this page of a book of so many pages is passed over, not read: a blank leaf anywhere, and a
/// cover only among the first and last pages. A dark page in the middle of a book may be a plate, a picture with words
/// under it, so there only a page with next to no ink is passed over.
fn passed_over(drawn: &cb_pdf::Drawn, page: usize, pages: usize) -> bool {
    let at_an_end = page < COVERS || page + COVERS >= pages;
    if at_an_end { bare(drawn) } else { blank(drawn) }
}

/// Whether a picture of a page has no words to read in it: next to no ink on it (a blank leaf), or nearly all of it near
/// one dark colour with a little lettering on it (a cover of cloth). Paper is lighter than such a cloth, even browned or
/// on a grey film, and a page of text has more ink on it than a cover's title: a page that is passed over is never read,
/// while a cover that is read costs only the time it takes, once.
fn bare(drawn: &cb_pdf::Drawn) -> bool {
    let shades = Shades::of(drawn);
    shades.blank() || (shades.ground < 100 && shades.apart(48) * 50 < shades.all)
}

/// Whether a picture of a page has next to no ink on it: a blank leaf.
fn blank(drawn: &cb_pdf::Drawn) -> bool {
    Shades::of(drawn).blank()
}

/// How many pixels of a picture of a page are of each shade, from black to white.
struct Shades {
    count: [usize; 256],
    all: usize,
    /// The page's own shade, the one most of its pixels are near.
    ground: usize,
}

impl Shades {
    fn of(drawn: &cb_pdf::Drawn) -> Shades {
        let all = (drawn.width as usize * drawn.height as usize).max(1);
        let mut count = [0usize; 256];
        for p in drawn.bgra.chunks_exact(4) {
            let light = (u32::from(p[0]) * 114 + u32::from(p[1]) * 587 + u32::from(p[2]) * 299) / 1000;
            count[light.min(255) as usize] += 1;
        }
        let mut seen = 0;
        let ground = (0..256).find(|s| {
            seen += count[*s];
            seen * 2 >= all
        });
        Shades { count, all, ground: ground.unwrap_or(255) }
    }

    /// How many pixels stand further than this apart from the page's own shade.
    fn apart(&self, far: usize) -> usize {
        self.count.iter().enumerate().filter(|(s, _)| s.abs_diff(self.ground) > far).map(|(_, n)| n).sum()
    }

    /// Next to no ink: what stands well apart from the page's own shade.
    fn blank(&self) -> bool {
        self.apart(64) * 1000 < self.all
    }
}

/// The folder for a book's pages: named for the file's size, the time it was last changed, and a hash of where it is
/// and of its first and last bytes, so a file that is changed is read again and two files are never taken for one.
fn folder_of(folder: &Path, book: &Path) -> Option<PathBuf> {
    let about = std::fs::metadata(book).ok()?;
    let changed = about.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
    let place = book.to_string_lossy().to_lowercase();
    let ends = ends_of(book, about.len())?;
    let hash = hash(&[place.as_bytes(), &ends]);
    Some(folder.join(format!("{}-{changed}-{hash:016x}", about.len())))
}

/// The first and the last bytes of a file.
fn ends_of(book: &Path, len: u64) -> Option<Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(book).ok()?;
    let mut bytes = Vec::new();
    file.by_ref().take(ENDS).read_to_end(&mut bytes).ok()?;
    if len > ENDS {
        file.seek(SeekFrom::Start(len.saturating_sub(ENDS).max(ENDS))).ok()?;
        file.take(ENDS).read_to_end(&mut bytes).ok()?;
    }
    Some(bytes)
}

/// FNV-1a: a hash that stays the same from one version of the app to the next, as the name of a folder must.
fn hash(parts: &[&[u8]]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for part in parts {
        for b in part.iter().chain(&[0xff]) {
            h = (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    h
}

/// Takes away the folders of books not opened for a long while, and all but the newest when there are many: once
/// each time the app runs.
fn prune_once(folder: &Path) {
    static PRUNED: Once = Once::new();
    PRUNED.call_once(|| prune(folder, SystemTime::now()));
}

fn prune(folder: &Path, now: SystemTime) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    // Only folders named as `folder_of` names them.
    let ours = |name: &str| name.contains('-') && name.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
    let mut books: Vec<(SystemTime, PathBuf)> = entries
        .flatten()
        .filter(|e| e.file_name().to_str().is_some_and(ours) && e.path().is_dir())
        .map(|e| (last_used(&e.path()), e.path()))
        .collect();
    books.sort_by(|a, b| b.0.cmp(&a.0));
    for (newer, (used, path)) in books.iter().enumerate() {
        if newer >= FOLDERS || now.duration_since(*used).is_ok_and(|unused| unused > UNUSED) {
            let _ = std::fs::remove_dir_all(path);
        }
    }
}

/// Says that a book's folder is used now. Writing the same empty file again would not change its time on Windows, so
/// the time is written into it, and set.
fn used_now(book: &Path) {
    let now = SystemTime::now();
    let since = now.duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
    let file = book.join("used");
    if std::fs::write(&file, since.to_string()).is_ok() {
        let _ = std::fs::File::options().write(true).open(&file).and_then(|f| f.set_modified(now));
    }
}

/// When a book's folder was last used: when the book was opened, else when a page was kept.
fn last_used(book: &Path) -> SystemTime {
    let when = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    when(&book.join("used")).or_else(|| when(book)).unwrap_or(SystemTime::UNIX_EPOCH)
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
    // A name of its own: two tabs on one book may be writing the same page.
    static WRITTEN: AtomicU64 = AtomicU64::new(0);
    let part = folder.join(format!("{page}.{}-{}.part", std::process::id(), WRITTEN.fetch_add(1, Ordering::Relaxed)));
    let whole = folder.join(format!("{page}.txt"));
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
        let parts = std::fs::read_dir(&folder).expect("the folder").flatten();
        assert!(parts.filter(|f| f.path().extension().is_some_and(|e| e == "part")).count() == 0);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_page_that_cannot_be_drawn_is_neither_read_nor_kept() {
        let folder = std::env::temp_dir().join(format!("cb-read-undrawn-{}", std::process::id()));
        let book = Book::from_bytes(cb_pdf::made::pictures()).expect("it opens");
        // A page that is not there cannot be drawn, as one that breaks the drawing or takes too long.
        let read = read_page(&book, 7, (420., 595.), Some(&folder));
        assert!(matches!(read, Err(Unread::Other)));
        assert!(!folder.join("7.txt").exists());
        assert!(book.draw_to_read(7, 1.).is_none());
        assert!(book.draw_to_read(0, 1.).is_some_and(|d| (d.width, d.height) == (420, 595)));
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn note_marks_read_as_letters_or_figures_are_taken_off() {
        let line = |words: &[&str]| words.iter().map(|w| (w.to_string(), [0.; 4])).collect::<Vec<GivenWord>>();
        let mut lines = vec![
            line(&["the", "reason1", "for", "specific", "qualities.l", "Now", "the", "reason", "is"]),
            line(&["CHAPTER", "1.", "Amyntas", "11.", "vol.1", "intellectuall", "ideal", "things.2", "abcde1"]),
        ];
        let words: Vec<String> = lines.iter().flatten().map(|w| w.0.to_lowercase()).collect();
        let known = |w: &str| words.iter().any(|x| x == w) || w == "qualities" || w == "things" || w == "intellectual";
        without_note_marks(&mut lines, known);
        let said: Vec<&str> = lines.iter().flatten().map(|w| w.0.as_str()).collect();
        assert_eq!(
            said,
            ["the", "reason", "for", "specific", "qualities.", "Now", "the", "reason", "is", "CHAPTER", "1.", "Amyntas", "11.", "vol.1", "intellectuall", "ideal", "things.", "abcde1"]
        );
    }

    #[test]
    fn covers_and_blank_leaves_are_not_read() {
        let book = Book::from_bytes(cb_pdf::made::covers()).expect("it opens");
        let glance = |page: usize| book.draw_to_read(page, GLANCE).expect("drawn");
        assert!(bare(&glance(0)), "the cover");
        assert!(bare(&glance(1)), "the blank leaf");
        assert!(!bare(&glance(2)), "the page of text");
        let pictures = Book::from_bytes(cb_pdf::made::pictures()).expect("it opens");
        assert!((0..3).all(|p| !bare(&pictures.draw_to_read(p, GLANCE).expect("drawn"))), "pictures of pages");
        let scanned = Book::from_bytes(cb_pdf::made::scanned()).expect("it opens");
        assert!(!bare(&scanned.draw_to_read(0, GLANCE).expect("drawn")), "a scanned page");
        // A blank leaf and a cover are taken as read, with no words, while the book is open; but nothing is kept, so they
        // are looked at again the next time.
        let folder = std::env::temp_dir().join(format!("cb-read-blank-{}", std::process::id()));
        for page in [0, 1] {
            let read = read_page(&book, page, (420., 595.), Some(&folder));
            assert!(matches!(read, Ok(Seen::Read(text)) if text.text.is_empty()), "page {page}");
            assert!(!folder.join(format!("{page}.txt")).exists(), "page {page}");
        }
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// A page of text as it is drawn at a glance, on paper of this shade (blue, green, red): lines of dark letters on
    /// less than a tenth of it.
    fn printed(paper: [u8; 3]) -> cb_pdf::Drawn {
        let (width, height) = (420u32, 595u32);
        let mut bgra = Vec::with_capacity((width * height * 4) as usize);
        for y in 0..height {
            for x in 0..width {
                let ink = (60..540).contains(&y) && y % 18 < 3 && (50..370).contains(&x) && x % 6 < 4;
                let [b, g, r] = if ink { [30, 35, 40] } else { paper };
                bgra.extend_from_slice(&[b, g, r, 255]);
            }
        }
        cb_pdf::Drawn { width, height, bgra }
    }

    #[test]
    fn a_page_of_text_on_brown_paper_or_grey_film_is_read_wherever_it_is() {
        for (paper, what) in [([110, 140, 165], "browned paper"), ([140, 140, 140], "a grey film")] {
            let page = printed(paper);
            assert!(!bare(&page) && !blank(&page), "{what}");
            // First or last in the book too, and in a book of a few pages, all of which are at an end.
            for (at, of) in [(0, 190), (1, 190), (2, 5), (40, 190), (189, 190), (0, 3), (2, 3)] {
                assert!(!passed_over(&page, at, of), "{what}: page {at} of {of}");
            }
        }
        // A cover is passed over among the first and last pages only, a blank leaf anywhere, a page of text nowhere.
        let covers = Book::from_bytes(cb_pdf::made::covers()).expect("it opens");
        let glance = |page: usize| covers.draw_to_read(page, GLANCE).expect("drawn");
        for (at, of) in [(0, 190), (1, 190), (188, 190), (189, 190), (0, 3), (2, 3)] {
            assert!(passed_over(&glance(0), at, of), "the cover as page {at} of {of}");
        }
        assert!(!passed_over(&glance(0), 40, 190), "a page as dark as the cover, in the middle");
        assert!(passed_over(&glance(1), 40, 190), "the blank leaf");
        assert!(!passed_over(&glance(2), 0, 190), "the page of text, first in the book");
    }

    #[test]
    fn a_page_kept_before_is_read_back_when_it_is_wanted() {
        let folder = std::env::temp_dir().join(format!("cb-read-again-{}", std::process::id()));
        keep(&folder, 1, &[vec![("Wonder".to_owned(), [50., 62., 86., 70.])]]);
        let book = Book::from_bytes(cb_pdf::made::pictures()).expect("it opens");
        assert!(book.given(1).is_none(), "nothing is read before it is wanted");
        let read = read_page(&book, 1, (420., 595.), Some(&folder));
        assert!(matches!(read, Ok(Seen::Read(text)) if text.text == "Wonder"));
        assert_eq!(book.text(1).text, "Wonder");
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn two_books_of_one_size_and_time_are_kept_apart() {
        let dir = std::env::temp_dir().join(format!("cb-read-two-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a folder");
        let (one, two) = (dir.join("one.pdf"), dir.join("two.pdf"));
        std::fs::write(&one, b"%PDF one book").expect("written");
        std::fs::write(&two, b"%PDF two book").expect("written");
        let at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        for file in [&one, &two] {
            std::fs::File::options().write(true).open(file).and_then(|f| f.set_modified(at)).expect("the time");
        }
        let kept = Path::new("kept");
        assert_ne!(folder_of(kept, &one), folder_of(kept, &two));
        assert_eq!(folder_of(kept, &one), folder_of(kept, &one));
        // The same bytes in another place are another book too.
        std::fs::copy(&one, dir.join("three.pdf")).expect("copied");
        let three = dir.join("three.pdf");
        std::fs::File::options().write(true).open(&three).and_then(|f| f.set_modified(at)).expect("the time");
        assert_ne!(folder_of(kept, &one), folder_of(kept, &three));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn folders_of_books_not_opened_for_long_are_taken_away() {
        let root = std::env::temp_dir().join(format!("cb-read-prune-{}", std::process::id()));
        let now = SystemTime::now();
        let made = |name: &str, ago: u64| {
            let book = root.join(name);
            std::fs::create_dir_all(&book).expect("a folder");
            std::fs::write(book.join("used"), "").expect("written");
            let at = now - Duration::from_secs(ago * 24 * 60 * 60);
            std::fs::File::options().write(true).open(book.join("used")).and_then(|f| f.set_modified(at)).expect("the time");
            book
        };
        let (old, new, other) = (made("12-34-ab", 120), made("12-35-cd", 3), made("notes", 400));
        prune(&root, now);
        assert!(!old.exists() && new.exists(), "only the old one goes");
        assert!(other.exists(), "what is not a book's folder stays");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_folder_used_again_is_kept_again() {
        let root = std::env::temp_dir().join(format!("cb-read-used-{}", std::process::id()));
        let book = root.join("12-36-ef");
        std::fs::create_dir_all(&book).expect("a folder");
        std::fs::write(book.join("used"), "").expect("written");
        let long_ago = SystemTime::now() - Duration::from_secs(120 * 24 * 60 * 60);
        std::fs::File::options().write(true).open(book.join("used")).and_then(|f| f.set_modified(long_ago)).expect("the time");
        used_now(&book);
        let used = last_used(&book);
        assert!(SystemTime::now().duration_since(used).is_ok_and(|ago| ago < Duration::from_secs(600)), "{used:?}");
        prune(&root, SystemTime::now());
        assert!(book.exists(), "a book opened today stays");
        let _ = std::fs::remove_dir_all(&root);
    }
}
