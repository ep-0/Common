//! Reading PDFs: a book that stands beside the essay. It gives a page as a picture, the page's text in the order it
//! is read with the place of every character, the number printed for the page, and what the file says about itself.
//!
//! The drawing and the parsing are `hayro`'s (pure Rust). It meets files from anywhere, so none of its work is done on
//! the caller's thread: [`apart`] runs it on a thread of its own with a deep stack, catches a panic there, and stops
//! waiting after a while. What comes of a bad file is an error or an empty page, nothing worse.

mod about;
mod find;
mod given;
mod glyphs;
mod lexicon;
pub mod made;
mod reading;
mod reference;
mod words;

use std::collections::{HashMap, HashSet};
use std::panic::AssertUnwindSafe;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, mpsc};
use std::time::Duration;

use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings};
use hayro_interpret::InterpreterSettings;
use hayro_syntax::{DecryptionError, LoadPdfError, Pdf};

pub use find::{find, find_on};
pub use given::GivenWord;
pub use lexicon::{Lexicon, Words};
pub use reference::joined;
pub use words::{CharBox, PageText};

/// Larger files are not read: the whole file is held in memory.
const MOST_BYTES: u64 = 1 << 30;
/// The most pixels of one picture.
const MOST_PIXELS: f64 = 40_000_000.0;
/// The longest side of a picture (the renderer counts pixels in 16 bits).
const LONGEST_SIDE: f64 = 30_000.0;
/// How long to wait for the file to be taken apart, for a page's text, and for a page's picture.
const OPENING: Duration = Duration::from_secs(60);
const TELLING: Duration = Duration::from_secs(15);
const DRAWING: Duration = Duration::from_secs(30);
/// An A4 page, for a page that is not there.
const A4: (f32, f32) = (595.0, 842.0);

/// Why a file cannot be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PdfError {
    /// There is no such file.
    NotFound,
    /// It needs a password.
    Locked,
    /// It is not a PDF, or too broken to be read; what went wrong, for the log.
    Damaged(String),
}

impl std::fmt::Display for PdfError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound => f.write_str("no such file"),
            Self::Locked => f.write_str("the PDF needs a password"),
            Self::Damaged(why) => write!(f, "the PDF cannot be read: {why}"),
        }
    }
}

impl std::error::Error for PdfError {}

/// An opened PDF. Cheap to clone; may be used from any thread.
#[derive(Clone)]
pub struct Book {
    inner: Arc<Inner>,
}

struct Inner {
    pdf: Arc<Pdf>,
    about: about::About,
    /// The text alone of the pages that were searched, kept for the next search.
    searched: Vec<OnceLock<Arc<str>>>,
    /// Pages that took too long to draw: they are not tried again.
    slow: Mutex<HashSet<usize>>,
    /// Words of pages that have none of their own, given from elsewhere (`given.rs`).
    given: Mutex<HashMap<usize, Arc<PageText>>>,
    /// The words of the whole book, once they were gathered.
    lexicon: OnceLock<Arc<Lexicon>>,
}

/// A page's picture.
pub struct Drawn {
    /// Pixels across.
    pub width: u32,
    /// Pixels down.
    pub height: u32,
    /// Premultiplied, 4 bytes a pixel: blue, green, red, alpha.
    pub bgra: Vec<u8>,
}

impl Book {
    /// Opens a file.
    pub fn open(path: &Path) -> Result<Book, PdfError> {
        let read = |e: std::io::Error| match e.kind() {
            std::io::ErrorKind::NotFound => PdfError::NotFound,
            _ => PdfError::Damaged(e.to_string()),
        };
        if std::fs::metadata(path).map_err(read)?.len() > MOST_BYTES {
            return Err(PdfError::Damaged("the file is too large".to_owned()));
        }
        Book::from_bytes(std::fs::read(path).map_err(read)?)
    }

    /// Opens a file that is already in memory.
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Book, PdfError> {
        if bytes.is_empty() {
            return Err(PdfError::Damaged("the file is empty".to_owned()));
        }
        let opened = apart(OPENING, move || {
            let pdf = Pdf::new(bytes).map_err(|e| match e {
                LoadPdfError::Decryption(DecryptionError::PasswordProtected) => PdfError::Locked,
                other => PdfError::Damaged(other.to_string()),
            })?;
            if pdf.pages().is_empty() {
                return Err(PdfError::Damaged("it has no pages".to_owned()));
            }
            let about = about::About::of(&pdf);
            Ok((Arc::new(pdf), about))
        });
        let (pdf, about) = match opened {
            Some(done) => done?,
            None => return Err(PdfError::Damaged("reading it failed".to_owned())),
        };
        let searched = (0..about.sizes.len()).map(|_| OnceLock::new()).collect();
        let (slow, given) = (Mutex::new(HashSet::new()), Mutex::new(HashMap::new()));
        Ok(Book { inner: Arc::new(Inner { pdf, about, searched, slow, given, lexicon: OnceLock::new() }) })
    }

    /// How many pages there are: at least one.
    pub fn pages(&self) -> usize {
        self.inner.about.sizes.len()
    }

    /// Width and height in points as it is seen (turned pages are turned). A page past the end counts as A4.
    pub fn size(&self, page: usize) -> (f32, f32) {
        self.inner.about.sizes.get(page).copied().unwrap_or(A4)
    }

    /// The number printed for the page ("xii", "214": the PDF's page labels), else its place counted from 1.
    pub fn label(&self, page: usize) -> String {
        match self.inner.about.labels.get(page) {
            Some(label) if !label.is_empty() => label.clone(),
            _ => (page + 1).to_string(),
        }
    }

    /// The title the file gives itself; None when it gives none or only a file name.
    pub fn title(&self) -> Option<String> {
        self.inner.about.title.clone()
    }

    /// The author the file names.
    pub fn author(&self) -> Option<String> {
        self.inner.about.author.clone()
    }

    /// The outline (bookmarks): depth from 0, title, page.
    pub fn contents(&self) -> Vec<(u8, String, usize)> {
        self.inner.about.contents.clone()
    }

    /// The page drawn on white, `scale` pixels to a point. A picture of more than 40 megapixels is drawn smaller; a
    /// page that cannot be drawn is white.
    pub fn draw(&self, page: usize, scale: f32) -> Drawn {
        let (wide, high) = self.size(page);
        let (width, height) = pixels(wide, high, scale);
        let slow = || self.inner.slow.lock().unwrap_or_else(PoisonError::into_inner);
        if page >= self.pages() || slow().contains(&page) {
            return white(width, height);
        }
        match self.render(page, width, height) {
            Some(Some(bgra)) => Drawn { width, height, bgra },
            failed => {
                if failed.is_none() {
                    slow().insert(page);
                }
                white(width, height)
            }
        }
    }

    /// The page drawn on white for its words to be read in it (as `draw`); None when it could not be drawn, so that
    /// nothing is read in a blank picture. A page that takes too long here is not counted slow, and is still drawn to
    /// be seen: a picture this large may take longer than one on the screen.
    pub fn draw_to_read(&self, page: usize, scale: f32) -> Option<Drawn> {
        let (wide, high) = self.size(page);
        let (width, height) = pixels(wide, high, scale);
        let slow = self.inner.slow.lock().unwrap_or_else(PoisonError::into_inner).contains(&page);
        if page >= self.pages() || slow {
            return None;
        }
        let bgra = self.render(page, width, height)??;
        Some(Drawn { width, height, bgra })
    }

    /// Draws a page this many pixels across and down, apart: None when it panicked or took too long, Some(None) when
    /// it is not there or came out another size.
    fn render(&self, page: usize, width: u32, height: u32) -> Option<Option<Vec<u8>>> {
        let pdf = self.inner.pdf.clone();
        apart(DRAWING, move || {
            let page = pdf.pages().get(page)?;
            let (wide, high) = page.render_dimensions();
            // The renderer cuts the pixels off to whole ones; the hundredth keeps it from losing one to rounding.
            let settings = PixmapSettings {
                x_scale: (width as f32 + 0.01) / wide,
                y_scale: (height as f32 + 0.01) / high,
                bg_color: WHITE,
            };
            let drawn =
                hayro::render(page, &RenderCache::new(), &InterpreterSettings::default(), &RenderSettings::default(), &settings);
            let right = u32::from(drawn.width()) == width && u32::from(drawn.height()) == height;
            right.then(|| {
                let mut bytes = drawn.data_as_u8_slice().to_vec();
                bytes.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
                bytes
            })
        })
    }

    /// Its text in reading order. Empty for a scanned page without text, unless it was given words.
    pub fn text(&self, page: usize) -> PageText {
        if page >= self.pages() {
            return PageText::default();
        }
        if let Some(given) = self.given(page) {
            return (*given).clone();
        }
        let pdf = self.inner.pdf.clone();
        apart(TELLING * 2, move || {
            pdf.pages().get(page).map(|page| reading::read(glyphs::of(page, TELLING))).unwrap_or_default()
        })
        .unwrap_or_default()
    }

    /// The same, shared: words given to a page are not copied.
    pub fn text_shared(&self, page: usize) -> Arc<PageText> {
        self.given(page).unwrap_or_else(|| Arc::new(self.text(page)))
    }

    /// The classical reference that holds this place of a page's text (a byte offset into `self.text(page).text`):
    /// Stephanus "514a" or Bekker "1028a10". None when the page has no clear system of margin numbers.
    pub fn reference_at(&self, page: usize, offset: usize) -> Option<String> {
        reference::at(self, page, offset)
    }

    /// From one place to another (each a page and a byte offset in its text, the second after the last letter):
    /// "514a", "514a–b", "514a–515c", "1028a10", "1028a10–15", "1028a10–b3". None if either end has none.
    pub fn reference_between(&self, from: (usize, usize), to: (usize, usize)) -> Option<String> {
        // The end of a passage is after its last letter: that letter says where it ends.
        let to = if to > from { (to.0, to.1.saturating_sub(1)) } else { to };
        let (from, to) = (self.reference_at(from.0, from.1)?, self.reference_at(to.0, to.1)?);
        Some(reference::joined(&from, &to))
    }

    /// The words of the whole book, gathered the first time (which reads every page: not on the window's thread).
    pub fn lexicon(&self) -> Arc<Lexicon> {
        self.inner.lexicon.get_or_init(|| Arc::new(Lexicon::of((0..self.pages()).map(|p| self.searched(p)).collect::<Vec<_>>().iter().map(|t| &**t)))).clone()
    }

    /// The words of the whole book, if they were gathered.
    pub fn lexicon_ready(&self) -> Option<Arc<Lexicon>> {
        self.inner.lexicon.get().cloned()
    }

    /// The text alone, kept for the next search.
    fn searched(&self, page: usize) -> Arc<str> {
        if let Some(given) = self.given(page) {
            return given.text.as_str().into();
        }
        match self.inner.searched.get(page) {
            Some(kept) => kept.get_or_init(|| self.text(page).text.into()).clone(),
            None => "".into(),
        }
    }
}

/// The picture's size: whole pixels, at least one, and no more than the limits allow.
fn pixels(wide: f32, high: f32, scale: f32) -> (u32, u32) {
    let scale = if scale.is_finite() && scale > 0.0 { f64::from(scale) } else { 1.0 };
    let (wide, high) = (f64::from(wide) * scale, f64::from(high) * scale);
    let less = (MOST_PIXELS / (wide * high)).sqrt().min(LONGEST_SIDE / wide.max(high)).min(1.0);
    ((wide * less).round().max(1.0) as u32, (high * less).round().max(1.0) as u32)
}

fn white(width: u32, height: u32) -> Drawn {
    Drawn { width, height, bgra: vec![255; width as usize * height as usize * 4] }
}

/// Does a piece of work on a thread of its own and waits for it, at most this long. None when it panicked or took
/// longer; a thread that takes longer is left to end by itself. Its stack is deep because a file may nest deeply, and
/// it is never the app's first thread because there a panic, even one that is caught, counts as the end of the app.
fn apart<T: Send + 'static>(longest: Duration, work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (done, waiting) = mpsc::channel();
    let started = std::thread::Builder::new().name("pdf".to_owned()).stack_size(32 << 20).spawn(move || {
        if let Ok(result) = std::panic::catch_unwind(AssertUnwindSafe(work)) {
            let _ = done.send(result);
        }
    });
    started.ok()?;
    waiting.recv_timeout(longest).ok()
}
