//! The words of a picture of a page (a book that was scanned without its words), read by Windows itself on this PC
//! (Windows.Media.Ocr): nothing is downloaded and nothing leaves the PC. A picture goes in, as blue, green, red and alpha
//! bytes so many pixels across and down, and its lines come out, each with its words and where they stand.
//!
//! Elsewhere than on Windows nothing is found. The reading is done on a thread of its own, made ready there for
//! Windows' components, and the caller waits for it: call it from a background thread, never the window's.

/// How long a picture may take to be read. After it the picture counts as not read, and the next one may be: were
/// Windows ever to hang over one, reading would otherwise stop for good.
#[cfg(windows)]
const LONGEST: std::time::Duration = std::time::Duration::from_secs(60);

/// A word and where it stands: pixels from the top left corner of the picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub text: String,
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

/// A line of the page: its words in the order they are read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    pub words: Vec<Word>,
}

/// Why a picture was not read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unread {
    /// This PC can read none of the languages its user has chosen.
    NoReader,
    /// The picture has a side longer than this many pixels, which is the most the reader takes.
    TooLarge(u32),
    /// Something else went wrong; what, for the log.
    Failed(String),
}

impl std::fmt::Display for Unread {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoReader => f.write_str("this PC can't read the words of pictures in its languages"),
            Self::TooLarge(most) => write!(f, "the picture is longer than {most} pixels"),
            Self::Failed(why) => write!(f, "the picture could not be read: {why}"),
        }
    }
}

impl std::error::Error for Unread {}

/// Reads the words of a picture: `bgra` holds 4 bytes a pixel (blue, green, red, alpha; the colours may be multiplied by
/// the alpha), `width` pixels a row, `height` rows. The lines come in the order Windows finds them, region by region:
/// not always from the top down, and a line may come in parts (`cb_pdf::PageText::of_lines` puts them in order).
pub fn read(bgra: &[u8], width: u32, height: u32) -> Result<Vec<Line>, Unread> {
    if width == 0 || height == 0 || bgra.len() < width as usize * height as usize * 4 {
        return Err(Unread::Failed("the picture is not whole".to_owned()));
    }
    // One picture at a time, whoever asks: reading takes much of the PC while it lasts.
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    on_windows::read(bgra, width, height)
}

#[cfg(windows)]
// Windows' components want COM made ready on the thread that uses them (CoInitializeEx), and undone after; the two calls
// are all that is unsafe here.
#[allow(unsafe_code)]
mod on_windows {
    use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::DataWriter;
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};

    use super::{Line, Unread, Word};

    pub(super) fn read(bgra: &[u8], width: u32, height: u32) -> Result<Vec<Line>, Unread> {
        // A thread of our own: the caller's may be made ready for COM in another way, or not at all.
        std::thread::scope(|s| {
            let reading = std::thread::Builder::new().name("words of a picture".to_owned()).spawn_scoped(s, || {
                // SAFETY: called once on this new thread, undone below only if it succeeded, after every object of
                // Windows' made here is gone (they live inside `recognise`).
                let ready = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
                let read = recognise(bgra, width, height);
                if ready.is_ok() {
                    // SAFETY: matches the CoInitializeEx above, on the same thread.
                    unsafe { CoUninitialize() };
                }
                read
            });
            match reading {
                Ok(reading) => reading.join().unwrap_or_else(|_| Err(Unread::Failed("the reading stopped".to_owned()))),
                Err(e) => Err(Unread::Failed(e.to_string())),
            }
        })
    }

    fn recognise(bgra: &[u8], width: u32, height: u32) -> Result<Vec<Line>, Unread> {
        let failed = |e: windows::core::Error| Unread::Failed(e.message());
        // None when the PC has no reader for any of its user's languages.
        let engine = OcrEngine::TryCreateFromUserProfileLanguages().map_err(|_| Unread::NoReader)?;
        let most = OcrEngine::MaxImageDimension().map_err(failed)?;
        if width.max(height) > most {
            return Err(Unread::TooLarge(most));
        }
        let size = width as usize * height as usize * 4;
        let writer = DataWriter::new().map_err(failed)?;
        writer.WriteBytes(&bgra[..size]).map_err(failed)?;
        let buffer = writer.DetachBuffer().map_err(failed)?;
        let (wide, high) = (i32::try_from(width).unwrap_or(i32::MAX), i32::try_from(height).unwrap_or(i32::MAX));
        let bitmap = SoftwareBitmap::CreateCopyWithAlphaFromBuffer(
            &buffer,
            BitmapPixelFormat::Bgra8,
            wide,
            high,
            BitmapAlphaMode::Premultiplied,
        )
        .map_err(failed)?;
        let reading = engine.RecognizeAsync(&bitmap).map_err(failed)?;
        let (done, waiting) = std::sync::mpsc::channel();
        reading
            .when(move |_| {
                let _ = done.send(());
            })
            .map_err(failed)?;
        if waiting.recv_timeout(super::LONGEST).is_err() {
            let _ = reading.Cancel();
            return Err(Unread::Failed("it took too long".to_owned()));
        }
        let result = reading.GetResults().map_err(failed)?;
        let mut lines = Vec::new();
        for line in result.Lines().map_err(failed)? {
            let mut words = Vec::new();
            for word in line.Words().map_err(failed)? {
                let r = word.BoundingRect().map_err(failed)?;
                let text = word.Text().map_err(failed)?.to_string();
                words.push(Word { text, x0: r.X, y0: r.Y, x1: r.X + r.Width, y1: r.Y + r.Height });
            }
            if !words.is_empty() {
                lines.push(Line { words });
            }
        }
        Ok(lines)
    }
}

#[cfg(not(windows))]
mod on_windows {
    use super::{Line, Unread};

    /// There is no reader here: nothing is found.
    pub(super) fn read(_: &[u8], _: u32, _: u32) -> Result<Vec<Line>, Unread> {
        Ok(Vec::new())
    }
}
