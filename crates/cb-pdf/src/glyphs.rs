//! The letters of a page with their places, as the page draws them.

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::time::{Duration, Instant};

use hayro_interpret::font::{Glyph, GlyphRun};
use hayro_interpret::hayro_cmap::BfString;
use hayro_interpret::kurbo::{Affine, BezPath, Point, Rect};
use hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps, InterpreterCache,
    InterpreterSettings, SoftMask, TransformExt, interpret_page,
};
use hayro_syntax::page::Page;

/// More letters than this are not a page of a book.
const MOST: usize = 200_000;

/// One character where it is drawn. Places are points from the top left corner of the page as it is seen.
#[derive(Clone, Copy, Debug)]
pub struct Mark {
    pub ch: char,
    /// Where it begins and ends on its baseline.
    pub from: (f32, f32),
    pub to: (f32, f32),
    /// The height of its type in points.
    pub size: f32,
}

/// A page's letters in the order they are drawn, and the page's size.
pub struct Marks {
    pub marks: Vec<Mark>,
    pub size: (f32, f32),
}

/// Stops the work when a page takes too long.
struct Enough;

/// Takes the letters of a page. What was found is kept when the page breaks off or takes longer than this.
pub fn of(page: &Page<'_>, longest: Duration) -> Marks {
    let size = page.render_dimensions();
    let mut taker = Taker { marks: Vec::new(), unknown: 0, until: Instant::now() + longest, size, near: HashMap::new() };
    let transform = page.initial_transform(true).to_kurbo();
    let frame = Rect::new(0.0, 0.0, f64::from(size.0), f64::from(size.1));
    // A panic of the library is caught here so that the letters before it are kept.
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let cache = InterpreterCache::new();
        let mut context = Context::new(transform, frame, &cache, page.xref(), InterpreterSettings::default());
        interpret_page(page, &mut context, &mut taker);
    }));
    // Letters the file has no names for cannot be read: such a page is as good as a scanned one.
    if taker.unknown > taker.marks.len() / 2 {
        taker.marks.clear();
    }
    Marks { marks: taker.marks, size }
}

struct Taker {
    marks: Vec<Mark>,
    /// How many letters had no name.
    unknown: usize,
    until: Instant,
    size: (f32, f32),
    /// Where each character stands already, by rough place: bold type is often made by drawing it twice.
    near: HashMap<(char, i32, i32), (f32, f32)>,
}

impl Taker {
    fn take(&mut self, run: &GlyphRun<'_, '_>, place: Affine) {
        if Instant::now() > self.until || self.marks.len() > MOST {
            // Not `panic!`: nothing is wrong, and the app's panic hook is not to hear of it.
            resume_unwind(Box::new(Enough));
        }
        let across = |t: &Affine| {
            let [a, b, c, d, _, _] = t.as_coeffs();
            (a.hypot(b), c.hypot(d))
        };
        // Type that stands in for a missing font is stretched letter by letter to the widths the file gives. Those
        // widths are then counted twice, unless the stretching is taken out again.
        let ratio = |t: &Affine| {
            let (w, h) = across(t);
            if h > 0.0 { w / h } else { 1.0 }
        };
        let ratios = run.glyphs().iter().map(|g| ratio(&g.transform()));
        let (least, most) = ratios.fold((f64::MAX, 0.0_f64), |(l, m), r| (l.min(r), m.max(r)));
        let stretched = most - least > 0.005;
        for glyph in run.glyphs() {
            let (advance, drawn) = match &**glyph {
                Glyph::Outline(g) => (g.advance_width(), false),
                Glyph::Type3(g) => (g.advance_width(), true),
            };
            let own = glyph.transform();
            let whole = place * own;
            let mut advance = f64::from(advance.unwrap_or(500.0));
            if stretched {
                advance /= ratio(&own).max(0.01);
            }
            let (from, to) = (whole * Point::ZERO, whole * Point::new(advance, 0.0));
            let mut size = across(&whole).1 * 1000.0;
            let wide = (to - from).hypot();
            // Letters drawn as pictures may be given in any unit; then their width tells more than their size.
            if drawn && wide > 0.0 && (wide > size * 1.4 || size > wide * 8.0) {
                size = wide * 2.0;
            }
            let values = [from.x, from.y, to.x, to.y, size];
            if values.iter().any(|v| !v.is_finite()) || size < 0.5 {
                continue;
            }
            let middle = from.midpoint(to);
            let (w, h) = (f64::from(self.size.0), f64::from(self.size.1));
            if middle.x < 0.0 || middle.y < 0.0 || middle.x > w || middle.y > h {
                continue;
            }
            let name = match glyph.as_unicode() {
                Some(BfString::Char(c)) => c.to_string(),
                Some(BfString::String(s)) => s,
                None if drawn => old_tex(glyph.char_code()).to_owned(),
                None => String::new(),
            };
            let name = plain(&name);
            if name.is_empty() {
                self.unknown += 1;
                continue;
            }
            let many = name.chars().count() as f64;
            for (i, ch) in name.chars().enumerate() {
                let (a, b) = (from.lerp(to, i as f64 / many), from.lerp(to, (i + 1) as f64 / many));
                let mark = Mark { ch, from: (a.x as f32, a.y as f32), to: (b.x as f32, b.y as f32), size: size as f32 };
                if !self.twice(&mark) {
                    self.marks.push(mark);
                }
            }
        }
    }

    /// Whether the same character stands at the same place already.
    fn twice(&mut self, mark: &Mark) -> bool {
        let (x, y) = mark.from;
        let near = mark.size * 0.1;
        let (col, row) = ((x / 2.0) as i32, (y / 2.0) as i32);
        for c in col - 1..=col + 1 {
            for r in row - 1..=row + 1 {
                if let Some(&(x1, y1)) = self.near.get(&(mark.ch, c, r))
                    && (x - x1).abs() < near
                    && (y - y1).abs() < near
                {
                    return true;
                }
            }
        }
        self.near.insert((mark.ch, col, row), (x, y));
        false
    }
}

/// The characters as they are read: ligatures written out, the many kinds of spaces and hyphens made one.
fn plain(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for ch in name.chars() {
        // Old symbol fonts keep their letters in a private corner, at the place of the plain ones.
        let ch = match ch {
            '\u{F020}'..='\u{F07E}' => char::from_u32(ch as u32 - 0xF000).unwrap_or(ch),
            _ => ch,
        };
        match ch {
            '\u{AD}' | '\u{2010}' | '\u{2011}' => out.push('-'),
            '\u{200B}'..='\u{200F}' | '\u{2060}' | '\u{FEFF}' | '\u{FFFD}' | '\u{E000}'..='\u{F8FF}' => {}
            c if c.is_whitespace() => out.push(' '),
            c if c.is_control() => {}
            c => match ligature(c) {
                Some(letters) => out.push_str(letters),
                None => out.push(c),
            },
        }
    }
    out
}

/// The letters of a ligature.
pub fn ligature(c: char) -> Option<&'static str> {
    Some(match c {
        'ﬀ' => "ff",
        'ﬁ' => "fi",
        'ﬂ' => "fl",
        'ﬃ' => "ffi",
        'ﬄ' => "ffl",
        'ﬅ' | 'ﬆ' => "st",
        _ => return None,
    })
}

/// Old TeX files draw their letters as small pictures without names. Their places in the font are TeX's own, which
/// for letters and figures are the common ones.
fn old_tex(code: u32) -> &'static str {
    const COMMON: &str = "!\"#$%&'()*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`abcdefghijklmnopqrstuvwxyz";
    match code {
        11 => "ff",
        12 => "fi",
        13 => "fl",
        14 => "ffi",
        15 => "ffl",
        34 => "”",
        39 => "’",
        92 => "“",
        96 => "‘",
        123 => "–",
        124 => "—",
        33..=122 => COMMON.get((code - 33) as usize..(code - 32) as usize).unwrap_or(""),
        _ => "",
    }
}

impl<'a> Device<'a> for Taker {
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, _: &DrawMode) {
        // Unseen text is taken too: it is what lies under the picture of a scanned page.
        self.take(run, props.transform);
    }
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn draw_rect(&mut self, _: &Rect, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_clip_rect(&mut self, _: &Rect) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode, _: bool, _: bool) {}
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}
