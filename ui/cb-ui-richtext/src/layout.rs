//! Per-block text layout on gpui's text system: one `shape_text` call per block at the block's
//! own font size, wrapped to the column width. Results are cached by (block id, rev, width, zoom).

use std::ops::Range;
use std::sync::Arc;

use icu_segmenter::LineSegmenter;

use gpui_kit::{
    Font, FontStyle, FontWeight, Hsla, LineLayout, Pixels, Point, SharedString, StrikethroughStyle, TextRun, UnderlineStyle,
    Window, WrappedLine, font, hsla, point, px,
};

use cb_richtext::{Affinity, Block, BlockKind, Container, Marks};

#[derive(Clone, Debug)]
pub struct Palette {
    pub text: Hsla,
    pub muted: Hsla,
    pub link: Hsla,
    pub selection: Hsla,
    pub caret: Hsla,
    pub quote_bar: Hsla,
    pub code_bg: Hsla,
    pub rule: Hsla,
    pub squiggle: Hsla,
    /// Find matches.
    pub search: Hsla,
    /// What is still to be written.
    pub gap: Hsla,
    /// The line under a passage that has a remark.
    pub remark: Hsla,
}

impl Default for Palette {
    fn default() -> Self {
        // Probe colours; the app uses `Palette::studio`.
        Palette {
            text: hsla(0.08, 0.25, 0.15, 1.),
            muted: hsla(0.08, 0.1, 0.4, 1.),
            link: hsla(0.6, 0.6, 0.4, 1.),
            selection: hsla(0.6, 0.7, 0.8, 0.6),
            caret: hsla(0.08, 0.3, 0.1, 1.),
            quote_bar: hsla(0.08, 0.15, 0.75, 1.),
            code_bg: hsla(0.08, 0.15, 0.93, 1.),
            rule: hsla(0.08, 0.1, 0.8, 1.),
            squiggle: hsla(0.0, 0.8, 0.5, 1.),
            search: hsla(0.14, 0.9, 0.6, 0.35),
            gap: hsla(0.06, 0.8, 0.6, 0.25),
            remark: hsla(0.08, 0.1, 0.4, 0.7),
        }
    }
}

impl Palette {
    /// A quieter copy of this palette for paragraphs the caret is not in.
    pub fn dimmed(&self) -> Self {
        const DIM: f32 = 0.36;
        Palette {
            text: self.text.opacity(DIM),
            muted: self.muted.opacity(DIM),
            link: self.link.opacity(DIM),
            quote_bar: self.quote_bar.opacity(DIM),
            code_bg: self.code_bg.opacity(DIM),
            rule: self.rule.opacity(DIM),
            squiggle: self.squiggle.opacity(DIM),
            remark: self.remark.opacity(DIM),
            ..self.clone()
        }
    }
}

#[derive(Clone, Debug)]
pub struct Typography {
    pub body: SharedString,
    pub mono: SharedString,
    /// Document zoom (Ctrl+= / Ctrl+-) times the app's text size; multiplies every size, so paragraph styles stay in
    /// proportion.
    pub zoom: f32,
    /// Column width at zoom 1 (about 72 characters of Georgia 17 px).
    pub measure: f32,
}

impl Default for Typography {
    fn default() -> Self {
        Typography { body: "Georgia".into(), mono: "Cascadia Mono".into(), zoom: 1.0, measure: 680.0 }
    }
}

/// Paragraph-style metrics. Sizes are the spec's: Title 32, Heading 1/2/3 = 28/24/20, Normal 17.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    pub font_size: Pixels,
    pub line_height: Pixels,
    pub bold: bool,
    pub mono: bool,
    pub space_before: Pixels,
    pub space_after: Pixels,
    pub indent: Pixels,
}

/// The size of a normal paragraph, which the other sizes go with.
pub const BODY_SIZE: f32 = 17.0;

pub const QUOTE_INDENT: f32 = 22.0;
pub const ITEM_INDENT: f32 = 28.0;
/// The number of a footnote stands before its text.
pub const NOTE_INDENT: f32 = 26.0;
/// The number of a premise, in brackets, stands before its text.
pub const PREMISE_INDENT: f32 = 36.0;

pub fn font_size_for(kind: &BlockKind) -> f32 {
    style_tokens(kind, false).0
}

/// Paragraph styles at 100% zoom (studio-tokens.json `typography.prose`):
/// (size, line height, semibold, mono, space before, space after).
pub fn style_tokens(kind: &BlockKind, quoted: bool) -> (f32, f32, bool, bool, f32, f32) {
    match kind {
        BlockKind::Title => (36.0, 44.0, true, false, 0.0, 6.0),
        BlockKind::Heading(1) => (24.0, 32.0, true, false, 12.0, 8.0),
        BlockKind::Heading(2) => (20.0, 28.0, true, false, 8.0, 6.0),
        BlockKind::Heading(_) => (17.0, 30.0, true, false, 4.0, 4.0),
        BlockKind::Paragraph if quoted => (19.0, 30.0, false, false, 0.0, 20.0),
        BlockKind::Paragraph => (17.0, 30.0, false, false, 0.0, 30.0),
        BlockKind::Code { .. } => (15.0, 22.0, false, true, 4.0, 10.0),
        BlockKind::Raw => (14.0, 20.0, false, true, 4.0, 10.0),
        BlockKind::Rule => (17.0, 17.0, false, false, 8.0, 8.0),
        BlockKind::Note(_) => (14.0, 22.0, false, false, 0.0, 6.0),
        BlockKind::Premise(_) => (17.0, 30.0, false, false, 0.0, 16.0),
    }
}

pub fn metrics(b: &Block, t: &Typography) -> Metrics {
    let z = t.zoom;
    let (size, lh, bold, mono, before, after) = style_tokens(&b.kind, b.quote_depth() > 0);
    let tight_item = b.list_item().is_some_and(|i| i.tight);
    let after = if tight_item { 3.0 } else { after };
    let indent: f32 = b
        .path
        .iter()
        .map(|c| match c {
            Container::Quote { .. } => QUOTE_INDENT,
            Container::Item(_) => ITEM_INDENT,
        })
        .sum();
    let indent = match b.kind {
        BlockKind::Note(_) => NOTE_INDENT,
        BlockKind::Premise(_) => PREMISE_INDENT,
        _ => indent,
    };
    Metrics {
        font_size: px(size * z),
        line_height: px((lh * z).round()),
        bold,
        mono,
        space_before: px(before * z),
        space_after: px(after * z),
        indent: px(indent * z),
    }
}

/// Block height without shaping: wrapped-line count from an average advance of 0.5 em. Used to
/// place unshaped blocks (scroll anchoring across them, the scrollbar); replaced by the real
/// height once the block is laid out.
pub fn estimate_height(b: &Block, width: Pixels, t: &Typography) -> Pixels {
    let m = metrics(b, t);
    let avail = (width - m.indent).max(px(40.));
    let per_line = ((avail / (m.font_size * 0.5)).floor() as usize).max(1);
    let lines: usize = if b.kind == BlockKind::Rule {
        1
    } else {
        b.inline.text.split('\n').map(|l| l.chars().count().div_ceil(per_line).max(1)).sum()
    };
    m.space_before + m.line_height * lines + m.space_after
}

/// One visual row: block-local byte range and its y relative to the text origin.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// Index of the piece (hard line) the row belongs to.
    pub line: usize,
    pub start: usize,
    pub end: usize,
    pub y: Pixels,
    /// Last row of its hard line (no soft wrap after it).
    pub last_in_line: bool,
    /// x of the row's first glyph within its hard line (long lines; 0 for wrapped pieces). f64:
    /// a long line can be 100,000+ px wide, where f32 resolves only 1/64 px.
    pub x0: f64,
}

/// One shaped segment of a long hard line: fixed text (it ends at a word start chosen once and
/// mapped through later edits), shaped unwrapped with `layout_line`.
pub struct LongSeg {
    /// Block offset of the segment's first byte.
    pub start: usize,
    /// x of the segment's first glyph within the hard line (f64 sum of segment widths).
    pub x0: f64,
    pub layout: Arc<LineLayout>,
    /// UAX#14 break opportunities at glyph starts, segment-relative (exactly what gpui's wrapper
    /// computes for a whole line, restricted to this segment).
    pub breaks: Arc<Vec<usize>>,
}

/// A hard line longer than `SEGMENT_MIN_LINE`: shaped in fixed segments, wrapped by us with
/// gpui's own greedy rule over the concatenated glyph positions, painted row by row.
pub struct LongLine {
    pub start: usize,
    pub len: usize,
    pub width: f64,
    pub segs: Vec<LongSeg>,
}

impl LongLine {
    fn seg_at(&self, off: usize) -> &LongSeg {
        &self.segs[self.segs.partition_point(|s| s.start <= off).saturating_sub(1)]
    }

    /// x of a block offset within the hard line.
    pub fn x_at(&self, off: usize) -> f64 {
        let s = self.seg_at(off);
        s.x0 + s.layout.x_for_index(off - s.start).as_f32() as f64
    }

    /// Block offset nearest to x within the hard line.
    pub fn index_at(&self, x: f64) -> usize {
        let s = &self.segs[self.segs.partition_point(|s| s.x0 <= x).saturating_sub(1)];
        let local = px((x - s.x0) as f32);
        let i = s.layout.closest_index_for_x(local);
        // Past the start of the segment's last glyph gpui returns the segment end without
        // comparing with that glyph's start; the whole line would (the next glyph exists there).
        if i == s.layout.len
            && let Some(last) = s.layout.runs.iter().rev().find_map(|r| r.glyphs.last())
            && local - last.position.x < s.layout.width - local
        {
            return s.start + last.index;
        }
        s.start + i
    }
}

pub enum Piece {
    /// A hard line shaped and wrapped by gpui (`shape_text`).
    Wrapped(WrappedLine),
    Long(LongLine),
}

pub struct BlockLayout {
    pub rev: u64,
    pub width: Pixels,
    pub zoom: f32,
    pub dimmed: bool,
    pub m: Metrics,
    /// One piece per hard line.
    pub pieces: Vec<Piece>,
    /// Block offset where each piece starts.
    pub line_starts: Vec<usize>,
    pub rows: Vec<Row>,
    pub text_height: Pixels,
    pub height: Pixels,
    /// Room above the first footnote, part of the height.
    pub above: Pixels,
    /// Relative to the block's top-left corner in the column.
    pub text_origin: Point<Pixels>,
    /// Text and runs the layout was made from (rows of long lines are shaped from them when
    /// painted), and the segment ends of its long lines, which the next layout of this block maps
    /// through the edit and reuses: unchanged segments keep their text and runs, so `layout_line`
    /// returns the cached (held) layout.
    pub text: SharedString,
    pub runs: Vec<TextRun>,
    pub seg_ends: Vec<usize>,
}

/// Hard lines longer than this are shaped in fixed segments (§7.2 D13).
pub const SEGMENT_MIN_LINE: usize = 2048;
/// Target segment length in bytes.
pub const SEGMENT_LEN: usize = 1200;

pub fn text_runs(b: &Block, m: &Metrics, t: &Typography, p: &Palette) -> Vec<TextRun> {
    let base_family = if m.mono { t.mono.clone() } else { t.body.clone() };
    let quoted = b.quote_depth() > 0 && b.kind == BlockKind::Paragraph;
    let mut runs = Vec::new();
    for (range, style) in b.inline.spans() {
        let code = style.marks.contains(Marks::CODE);
        let mut f: Font = font(if code { t.mono.clone() } else { base_family.clone() });
        if m.bold || style.marks.contains(Marks::BOLD) {
            f.weight = FontWeight::SEMIBOLD;
        }
        // Quote paragraph style: italic (an italic run inside a quote reads upright, as in Word).
        if style.marks.contains(Marks::ITALIC) != quoted {
            f.style = FontStyle::Italic;
        }
        let underline = (style.marks.contains(Marks::UNDERLINE) || style.link.is_some())
            .then(|| UnderlineStyle { thickness: px(1.), color: None, wavy: false });
        // The number of a premise is drawn over what stands in its place.
        let drawn = style.atom.as_deref().and_then(cb_richtext::premises::reference_label).is_some();
        let strikethrough = style.marks.contains(Marks::STRIKE).then(|| StrikethroughStyle { thickness: px(1.), color: None });
        runs.push(TextRun {
            len: range.len(),
            font: f,
            color: if drawn { gpui_kit::transparent_black() } else if style.link.is_some() { p.link } else { p.text },
            background_color: if code { Some(p.code_bg) } else { None },
            underline,
            strikethrough,
        });
    }
    runs
}

pub fn slice_runs(runs: &[TextRun], range: Range<usize>) -> Vec<TextRun> {
    let mut out = Vec::new();
    let mut at = 0;
    for r in runs {
        let (s, e) = (at, at + r.len);
        at = e;
        let (lo, hi) = (s.max(range.start), e.min(range.end));
        if lo < hi {
            let mut r = r.clone();
            r.len = hi - lo;
            out.push(r);
        }
        if at >= range.end {
            break;
        }
    }
    out
}

/// Row starts of a gpui-wrapped piece, relative to the piece.
fn row_starts(wl: &WrappedLine) -> Vec<usize> {
    let layout = &wl.unwrapped_layout;
    let mut v = vec![0usize];
    for wb in wl.wrap_boundaries() {
        v.push(layout.runs[wb.run_ix].glyphs[wb.glyph_ix].index);
    }
    v
}

/// A segment may end at `e` when `e` starts a word after a run of spaces that follows a letter,
/// digit or sentence punctuation. Those positions are UAX#14 break opportunities (LB18) whose
/// rules need no context across the cut, so per-segment break analysis equals whole-line analysis.
fn valid_end(text: &str, e: usize) -> bool {
    let b = text.as_bytes();
    if e == 0 || e >= b.len() || b[e - 1] != b' ' || !text.is_char_boundary(e) {
        return false;
    }
    let next_ok = text[e..].chars().next().is_some_and(|c| c.is_alphanumeric());
    let before = text[..e].trim_end_matches(' ').chars().next_back();
    next_ok && before.is_some_and(|c| c.is_alphanumeric() || matches!(c, '.' | ',' | ';' | ':' | '!' | '?'))
}

fn default_end(text: &str, from: usize, limit: usize) -> Option<usize> {
    let mut i = from;
    while i < limit {
        if valid_end(text, i) {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// Old segment ends mapped into `new` through a common prefix/suffix diff of the texts.
fn mapped_ends(prev: &BlockLayout, new: &str) -> Vec<usize> {
    let old = prev.text.as_ref();
    let (ob, nb) = (old.as_bytes(), new.as_bytes());
    let p = ob.iter().zip(nb).take_while(|(a, b)| a == b).count();
    let max_s = (ob.len() - p).min(nb.len() - p);
    let s = ob.iter().rev().zip(nb.iter().rev()).take(max_s).take_while(|(a, b)| a == b).count();
    prev.seg_ends
        .iter()
        .filter_map(|&e| {
            if e <= p {
                Some(e)
            } else if e >= ob.len() - s {
                Some(nb.len() - (ob.len() - e))
            } else {
                None
            }
        })
        .filter(|&e| valid_end(new, e))
        .collect()
}

fn seg_breaks(seg_text: &str, layout: &LineLayout) -> Vec<usize> {
    let mut glyph_start = vec![false; seg_text.len() + 1];
    for r in &layout.runs {
        for g in r.glyphs.iter() {
            glyph_start[g.index] = true;
        }
    }
    LineSegmenter::new_for_non_complex_scripts(Default::default())
        .segment_str(seg_text)
        .filter(|&i| glyph_start[i])
        .collect()
}

/// Row starts `(block offset, x within the hard line)` of a long line: gpui's
/// `compute_wrap_boundaries` (gpui 0.3 line_layout.rs) run over the segments' glyphs.
fn wrap_long(text: &str, ll: &LongLine, wrap: Pixels) -> Vec<(usize, f64)> {
    let wrap = wrap.as_f32() as f64;
    let bytes = text.as_bytes();
    let line_end = ll.start + ll.len;
    let breaks: Vec<usize> = ll.segs.iter().flat_map(|s| s.breaks.iter().map(move |b| s.start + b)).collect();
    let mut last_index = usize::MAX;
    let mut glyphs = ll
        .segs
        .iter()
        .flat_map(|s| s.layout.runs.iter().flat_map(move |r| r.glyphs.iter().map(move |g| (s.start + g.index, s.x0 + g.position.x.as_f32() as f64))))
        .filter(move |(i, _)| std::mem::replace(&mut last_index, *i) != *i)
        .peekable();
    let mut rows = vec![(ll.start, 0f64)];
    let mut current: Option<Range<usize>> = None;
    let mut cand: Option<(usize, usize, f64)> = None;
    let (mut lb_ord, mut lb_x) = (0usize, 0f64);
    let mut ord = 0usize;
    while let Some((index, x)) = glyphs.next() {
        if bytes[index] != b' ' && current.as_ref().is_none_or(|c| !c.contains(&index)) {
            let k = breaks.partition_point(|b| *b <= index);
            if current.is_some() {
                cand = Some((ord, index, x));
            }
            let start = k.checked_sub(1).and_then(|p| breaks.get(p)).copied().unwrap_or(ll.start);
            let end = breaks.get(k).copied().unwrap_or(line_end);
            current = Some(start..end);
        }
        let next_x = glyphs.peek().map_or(ll.width, |(_, x)| *x);
        if next_x - lb_x > wrap && ord > lb_ord {
            let (o, i, bx) = cand.take().unwrap_or((ord, index, x));
            lb_ord = o;
            lb_x = bx;
            rows.push((i, bx));
        }
        ord += 1;
    }
    rows
}

pub fn layout_block(b: &Block, width: Pixels, t: &Typography, p: &Palette, window: &Window) -> BlockLayout {
    layout_block_with(b, width, t, p, window, None, true)
}

/// `layout_shown` of a block without footnotes.
pub fn layout_block_with(
    b: &Block,
    width: Pixels,
    t: &Typography,
    p: &Palette,
    window: &Window,
    prev: Option<&BlockLayout>,
    segmented: bool,
) -> BlockLayout {
    layout_shown(b, None, px(0.), width, t, p, false, window, prev, segmented)
}

/// Lays out a block: `shown` in place of its text, if it has footnote marks or references, and `above` more room over it. `prev` is the block's previous layout (still held, so its shaped segments
/// are in gpui's cache); `segmented: false` shapes every hard line whole (equivalence tests).
#[allow(clippy::too_many_arguments)]
pub(crate) fn layout_shown(
    b: &Block,
    shown: Option<String>,
    above: Pixels,
    width: Pixels,
    t: &Typography,
    p: &Palette,
    dimmed: bool,
    window: &Window,
    prev: Option<&BlockLayout>,
    segmented: bool,
) -> BlockLayout {
    let mut m = metrics(b, t);
    m.space_before += above;
    let wrap = (width - m.indent).max(px(40.));
    let text: SharedString = if b.kind == BlockKind::Rule { SharedString::default() } else { shown.unwrap_or_else(|| b.inline.text.clone()).into() };
    let dim_p = dimmed.then(|| p.dimmed());
    let runs = text_runs(b, &m, t, dim_p.as_ref().unwrap_or(p));
    let ts = window.text_system();
    let lh = m.line_height;
    let long_line = segmented && text.split('\n').any(|l| l.len() > SEGMENT_MIN_LINE);
    let mut pieces = Vec::new();
    let mut line_starts = Vec::new();
    let mut rows: Vec<Row> = Vec::new();
    let mut seg_ends = Vec::new();
    let push_wrapped = |wl: WrappedLine, start: usize, pieces: &mut Vec<Piece>, line_starts: &mut Vec<usize>, rows: &mut Vec<Row>| {
        let rs = row_starts(&wl);
        for (k, s) in rs.iter().enumerate() {
            let e = rs.get(k + 1).copied().unwrap_or(wl.len());
            let y = lh * rows.len();
            rows.push(Row { line: pieces.len(), start: start + s, end: start + e, y, last_in_line: k + 1 == rs.len(), x0: 0. });
        }
        line_starts.push(start);
        pieces.push(Piece::Wrapped(wl));
    };
    if !long_line {
        let lines = ts.shape_text(text.clone(), m.font_size, &runs, Some(wrap), None).map(|v| v.into_iter().collect::<Vec<_>>()).unwrap_or_default();
        let mut start = 0;
        for wl in lines {
            let len = wl.len();
            push_wrapped(wl, start, &mut pieces, &mut line_starts, &mut rows);
            start += len + 1;
        }
    } else {
        let cands = prev.map(|pl| mapped_ends(pl, &text)).unwrap_or_default();
        let prev_segs: Vec<&LongSeg> = prev
            .map(|pl| pl.pieces.iter().filter_map(|pc| if let Piece::Long(ll) = pc { Some(ll.segs.iter()) } else { None }).flatten().collect())
            .unwrap_or_default();
        let mut a = 0;
        for line in text.split('\n') {
            let end = a + line.len();
            if line.len() <= SEGMENT_MIN_LINE {
                let wl = ts
                    .shape_text(line.to_string().into(), m.font_size, &slice_runs(&runs, a..end), Some(wrap), None)
                    .ok()
                    .and_then(|v| v.into_iter().next())
                    .unwrap_or_default();
                push_wrapped(wl, a, &mut pieces, &mut line_starts, &mut rows);
                a = end + 1;
                continue;
            }
            // Fixed segments: reuse mapped old ends when they give a segment of reasonable size.
            let mut ranges = Vec::new();
            let mut pos = a;
            while end - pos > SEGMENT_LEN + SEGMENT_LEN / 2 {
                let lo = pos + SEGMENT_LEN / 2;
                let hi = (pos + 2 * SEGMENT_LEN).min(end);
                let Some(e) = cands.iter().copied().find(|&c| c >= lo && c < hi).or_else(|| default_end(&text, pos + SEGMENT_LEN, end))
                else {
                    break;
                };
                ranges.push(pos..e);
                seg_ends.push(e);
                pos = e;
            }
            ranges.push(pos..end);
            let mut segs = Vec::with_capacity(ranges.len());
            let mut x0 = 0f64;
            for r in ranges {
                let layout = ts.layout_line(&text[r.clone()], m.font_size, &slice_runs(&runs, r.clone()), None);
                // Same Arc = gpui cache hit = same text and runs: the break analysis is reused.
                let breaks = prev_segs
                    .iter()
                    .find(|s| Arc::ptr_eq(&s.layout, &layout))
                    .map(|s| s.breaks.clone())
                    .unwrap_or_else(|| Arc::new(seg_breaks(&text[r.clone()], &layout)));
                let w = layout.width.as_f32() as f64;
                segs.push(LongSeg { start: r.start, x0, layout, breaks });
                x0 += w;
            }
            let ll = LongLine { start: a, len: line.len(), width: x0, segs };
            let starts = wrap_long(&text, &ll, wrap);
            for (k, &(s, x)) in starts.iter().enumerate() {
                let e = starts.get(k + 1).map_or(end, |n| n.0);
                let y = lh * rows.len();
                rows.push(Row { line: pieces.len(), start: s, end: e, y, last_in_line: k + 1 == starts.len(), x0: x });
            }
            line_starts.push(a);
            pieces.push(Piece::Long(ll));
            a = end + 1;
        }
    }
    if rows.is_empty() {
        rows.push(Row { line: 0, start: 0, end: 0, y: px(0.), last_in_line: true, x0: 0. });
    }
    let text_height = lh * rows.len();
    let height = m.space_before + text_height + m.space_after;
    BlockLayout {
        rev: b.rev,
        width,
        zoom: t.zoom,
        dimmed,
        m,
        pieces,
        line_starts,
        rows,
        text_height,
        height,
        above,
        text_origin: point(m.indent, m.space_before),
        text,
        runs,
        seg_ends,
    }
}

impl BlockLayout {
    pub fn matches(&self, b: &Block, width: Pixels, zoom: f32) -> bool {
        self.rev == b.rev && self.width == width && self.zoom == zoom
    }

    /// The row a caret at `offset` is drawn on.
    pub fn row_for(&self, offset: usize, affinity: Affinity) -> usize {
        for (i, r) in self.rows.iter().enumerate() {
            if offset >= r.start && offset <= r.end {
                let next_same_line = self.rows.get(i + 1).is_some_and(|n| n.line == r.line && n.start == offset);
                if offset == r.end && next_same_line && affinity == Affinity::Downstream {
                    continue;
                }
                return i;
            }
        }
        self.rows.len() - 1
    }

    /// x of `offset` within `row`, relative to the text origin.
    pub fn x_for(&self, row: usize, offset: usize) -> Pixels {
        let r = &self.rows[row];
        let o = offset.clamp(r.start, r.end);
        match self.pieces.get(r.line) {
            Some(Piece::Wrapped(wl)) => {
                let ls = self.line_starts[r.line];
                let ul = &wl.unwrapped_layout;
                ul.x_for_index(o - ls) - ul.x_for_index(r.start - ls)
            }
            Some(Piece::Long(ll)) => px((ll.x_at(o) - r.x0) as f32),
            None => px(0.),
        }
    }

    /// The first gpui-wrapped piece (tests).
    pub fn first_wrapped(&self) -> Option<&WrappedLine> {
        self.pieces.iter().find_map(|p| if let Piece::Wrapped(wl) = p { Some(wl) } else { None })
    }

    /// Caret position (top of its row) relative to the text origin.
    pub fn position(&self, offset: usize, affinity: Affinity) -> Point<Pixels> {
        let row = self.row_for(offset, affinity);
        point(self.x_for(row, offset), self.rows[row].y)
    }

    /// Offset nearest to `x` on `row` (x relative to the text origin).
    pub fn offset_at(&self, row: usize, x: Pixels) -> (usize, Affinity) {
        let r = &self.rows[row];
        let local = match self.pieces.get(r.line) {
            Some(Piece::Wrapped(wl)) => {
                let ls = self.line_starts[r.line];
                let ul = &wl.unwrapped_layout;
                let base = ul.x_for_index(r.start - ls);
                ul.closest_index_for_x(base + x.max(px(0.))) + ls
            }
            Some(Piece::Long(ll)) => ll.index_at(r.x0 + x.max(px(0.)).as_f32() as f64),
            None => return (0, Affinity::Downstream),
        };
        let off = local.clamp(r.start, r.end);
        // At a soft wrap the end of this row is the start of the next one; keep the caret here.
        let aff = if off == r.end && !r.last_in_line { Affinity::Upstream } else { Affinity::Downstream };
        (off, aff)
    }

    /// Hit-test a point relative to the text origin.
    pub fn hit(&self, p: Point<Pixels>) -> (usize, Affinity) {
        let lh = self.m.line_height;
        let row = if p.y < px(0.) { 0 } else { ((p.y / lh) as usize).min(self.rows.len() - 1) };
        self.offset_at(row, p.x)
    }

    pub fn row_range(&self, row: usize) -> Range<usize> {
        self.rows[row].start..self.rows[row].end
    }
}
