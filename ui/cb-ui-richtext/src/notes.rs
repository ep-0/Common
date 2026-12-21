//! Footnotes on the page: the small raised numbers in the text, the notes under a thin rule at the end, and the way
//! from one to the other and back. Premises too: the number beside each, and in the text the numbers that refer to them.

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use cb_richtext::edit::Work;
use cb_richtext::notes::{mark_label, note_key};
use cb_richtext::premises::{reference_label, references_in};
use cb_richtext::{Affinity, Block, BlockId, BlockKind, Document, Marks, Position, Selection, markdown};
use gpui_kit::{App, Bounds, Context, FontStyle, FontWeight, Pixels, Point, SharedString, TextAlign, TextRun, Window, fill, font, point, px, size};

use crate::layout::{NOTE_INDENT, Palette, Typography};
use crate::{Placed, RichTextView};

/// Room above the first note, in which the rule is.
const ABOVE: f32 = 26.;
/// The number in the text, next to the size of the text.
const SMALL: f32 = 0.62;

/// Stands in the line where a reference to a premise is, unseen: about as wide as "(1)", and in every font for text.
const BRACKETED: &str = "\u{2030}";

/// What footnotes and premises show: the number of each, and which note has the rule above it.
#[derive(Default)]
pub struct Numbers {
    by_key: HashMap<String, usize>,
    premises: HashMap<String, usize>,
    first: HashSet<BlockId>,
    /// The version of the text they were counted in.
    counted: Option<u64>,
}

impl Numbers {
    /// Counts again if the text changed since.
    pub(crate) fn count(&mut self, doc: &Document, version: u64) {
        if self.counted == Some(version) {
            return;
        }
        self.counted = Some(version);
        self.by_key = doc.note_numbers();
        self.premises = doc.premise_numbers();
        self.first.clear();
        let mut after_note = false;
        for b in &doc.blocks {
            if b.kind.is_note() && !after_note {
                self.first.insert(b.id);
            }
            after_note = b.kind.is_note();
        }
    }

    /// Another text was loaded.
    pub(crate) fn forget(&mut self) {
        *self = Self::default();
    }

    fn of(&self, label: &str) -> Option<usize> {
        self.by_key.get(&note_key(label)).copied()
    }

    /// The number the page shows for the footnote `label`, as last counted.
    pub fn number_of(&self, label: &str) -> Option<usize> {
        self.of(label)
    }

    /// Whether the rule above the notes is drawn above `id`, as last counted.
    pub fn rule_above(&self, id: BlockId) -> bool {
        self.first.contains(&id)
    }

    /// The room above `b` that is there for the rule.
    pub(crate) fn above(&self, b: &Block, t: &Typography) -> Pixels {
        px(if self.first.contains(&b.id) { (ABOVE * t.zoom).round() } else { 0. })
    }

    /// The text of `b` with a space where each mark is, wide enough for its number and as long in bytes as the mark.
    /// `None` when there are no marks.
    pub(crate) fn shown(&self, b: &Block) -> Option<String> {
        let mut shown: Option<String> = None;
        for (range, style) in b.inline.spans() {
            if style.atom.as_deref().and_then(reference_label).is_some() {
                shown.get_or_insert_with(|| b.inline.text.clone()).replace_range(range, BRACKETED);
                continue;
            }
            let Some(label) = style.atom.as_deref().and_then(mark_label) else { continue };
            let space = match self.of(label).unwrap_or(1) {
                0..10 => "\u{2004}",
                10..100 => "\u{2002}",
                _ => "\u{2003}",
            };
            shown.get_or_insert_with(|| b.inline.text.clone()).replace_range(range, space);
        }
        shown
    }

    /// Paints the numbers of the marks in `b`, or of the note it is.
    pub(crate) fn paint(&self, v: &Placed, b: &Block, t: &Typography, p: &Palette, window: &mut Window, cx: &mut App) {
        let l = &v.layout;
        let lh = l.m.line_height;
        let number = |n: usize, at: Point<Pixels>, font_size: Pixels, window: &mut Window, cx: &mut App| {
            let text: SharedString = n.to_string().into();
            let run = TextRun {
                len: text.len(),
                font: font(t.body.clone()),
                color: p.link,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let line = window.text_system().shape_line(text, font_size, &[run], None);
            let _ = line.paint(at, lh, TextAlign::Left, None, window, cx);
        };
        for (rect, label) in marks(v, b) {
            if let Some(n) = self.of(&label) {
                let up = l.m.font_size * 0.24;
                number(n, point(rect.origin.x, rect.origin.y - up), l.m.font_size * SMALL, window, cx);
            }
        }
        for (rect, label, marks) in references(v, b) {
            let n = self.premises.get(&label);
            let text: SharedString = n.map_or("(?)".into(), |n| format!("({n})").into());
            let mut face = font(t.body.clone());
            if l.m.bold || marks.contains(Marks::BOLD) {
                face.weight = FontWeight::SEMIBOLD;
            }
            if marks.contains(Marks::ITALIC) {
                face.style = FontStyle::Italic;
            }
            let color = if n.is_some() { p.link } else { p.muted };
            let run = TextRun { len: text.len(), font: face, color, background_color: None, underline: None, strikethrough: None };
            let shape = |size: Pixels| window.text_system().shape_line(text.clone(), size, std::slice::from_ref(&run), None);
            let mut line = shape(l.m.font_size);
            if line.width > rect.size.width {
                line = shape(l.m.font_size * (rect.size.width / line.width));
            }
            let x = rect.origin.x + (rect.size.width - line.width) / 2.;
            let _ = line.paint(point(x, rect.origin.y), lh, TextAlign::Left, None, window, cx);
        }
        if let Some(n) = b.premise_label().and_then(|label| self.premises.get(label)) {
            let text: SharedString = format!("({n})").into();
            let run = TextRun {
                len: text.len(),
                font: font(t.body.clone()),
                color: p.text,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let line = window.text_system().shape_line(text, l.m.font_size, &[run], None);
            let at = point(v.origin.x, v.origin.y + l.text_origin.y);
            let _ = line.paint(at, lh, TextAlign::Left, None, window, cx);
        }
        if let BlockKind::Note(label) = &b.kind {
            if l.above > px(0.) {
                let width = px(180. * t.zoom).min(l.width);
                let rule = Bounds::new(point(v.origin.x, v.origin.y + px(4. * t.zoom)), size(width, px(1.)));
                window.paint_quad(fill(rule, p.quote_bar));
            }
            if let Some(n) = self.of(label) {
                number(n, point(v.origin.x, v.origin.y + l.text_origin.y), l.m.font_size, window, cx);
            }
        }
    }
}

/// Where the marks of a block stand in the window, with their labels.
fn marks(v: &Placed, b: &Block) -> Vec<(Bounds<Pixels>, String)> {
    let marks = b.inline.spans().filter_map(|(r, s)| Some((r, mark_label(s.atom.as_deref()?)?.to_owned())));
    marks.map(|(r, label)| (place(v, r), label)).collect()
}

/// The same of the references to premises, with how they are written.
fn references(v: &Placed, b: &Block) -> Vec<(Bounds<Pixels>, String, Marks)> {
    let refs = references_in(&b.inline).map(|(r, label)| (r.clone(), label.to_owned(), b.inline.style_at(r.end).marks));
    refs.map(|(r, label, marks)| (place(v, r), label, marks)).collect()
}

/// Where what stands in the line at `r` is in the window.
fn place(v: &Placed, r: std::ops::Range<usize>) -> Bounds<Pixels> {
    let l = &v.layout;
    let row = l.row_for(r.start, Affinity::Downstream);
    let (x0, x1) = (l.x_for(row, r.start), l.x_for(row, r.end));
    let at = v.origin + l.text_origin + point(x0, l.rows[row].y);
    Bounds::new(at, size((x1 - x0).max(px(8.)), l.m.line_height))
}

impl RichTextView {
    /// What can be clicked to get from a mark to its note and back, and from a number to its premise, with the place it
    /// goes to.
    pub(crate) fn note_targets(&self) -> Vec<(Bounds<Pixels>, Position)> {
        let shared = self.shared.borrow();
        let mut out = Vec::new();
        for v in &shared.visible {
            let Some(b) = self.editor.doc.blocks.get(v.ix).filter(|b| b.id == v.id) else { continue };
            for (rect, label) in marks(v, b) {
                out.extend(self.editor.note_of(&note_key(&label)).map(|to| (rect, to)));
            }
            for (rect, label, _) in references(v, b) {
                out.extend(self.editor.premise_of(&label).map(|to| (rect, to)));
            }
            if let BlockKind::Note(label) = &b.kind {
                let at = point(v.origin.x, v.origin.y + v.layout.text_origin.y);
                let rect = Bounds::new(at, size(px(NOTE_INDENT * self.typography.zoom), v.layout.m.line_height));
                out.extend(self.editor.mark_of(&note_key(label)).map(|to| (rect, to)));
            }
        }
        out
    }

    /// A click on the number of a footnote goes to its other end, one on the number of a premise to the premise.
    pub(crate) fn click_note(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some((_, to)) = self.note_targets().into_iter().find(|(rect, _)| rect.contains(&at)) else { return false };
        self.commit_composition();
        self.focus_editor(window, cx);
        self.editor.set_selection(Selection::caret(to));
        self.affinity = Affinity::Downstream;
        self.moved(false, window, cx);
        true
    }

    /// A new footnote at the caret, with the caret in its note. In a note it goes back to the text.
    pub fn insert_footnote(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.commit_composition();
        if let Some(mark) = self.editor.note_at_caret().and_then(|note| self.editor.mark_of(&note)) {
            self.editor.set_selection(Selection::caret(mark));
            self.moved(false, window, cx);
            return true;
        }
        if self.locked() || !self.editor.insert_footnote(Instant::now()) {
            return false;
        }
        self.edited(window, cx);
        true
    }

    /// Makes the selected paragraphs numbered premises, or plain ones again. The first new one is told of.
    pub fn toggle_premise(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.commit_composition();
        if self.locked() || !self.editor.toggle_premise(Instant::now()) {
            return false;
        }
        self.edited(window, cx);
        let doc = &self.editor.doc;
        let here = doc.block(self.editor.ordered().0.block).and_then(Block::premise_label);
        if let Some(n) = here.and_then(|label| doc.premise_numbers().get(label).copied()) {
            cx.emit(crate::RichTextEvent::PremiseMade(n));
        }
        true
    }

    /// The labels of the footnotes before the caret: what was cited so far.
    pub fn labels_before_caret(&self) -> Vec<String> {
        self.editor.labels_before(self.editor.selection().head)
    }

    /// Puts `works` (entry and the words that tell the work) under "Bibliography" at the end, or brings what is there up
    /// to date; `written` are the entries the app made before. A new bibliography gets the caret. False when nothing
    /// changed.
    pub fn set_bibliography(
        &mut self,
        works: Vec<(String, Vec<String>)>,
        written: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.commit_composition();
        if self.locked() {
            return false;
        }
        let entry = |md: &str| markdown::parse_fragment(md).into_iter().next().map(|(_, _, inline)| inline);
        let works = works.into_iter().filter_map(|(text, known_by)| Some(Work { entry: entry(&text)?, known_by }));
        let written: Vec<String> = written.iter().filter_map(|w| Some(entry(w)?.text)).collect();
        let there = self.editor.bibliography().is_some();
        if !self.editor.set_bibliography(works.collect(), &written, Instant::now()) {
            return false;
        }
        if let Some(heading) = self.editor.bibliography().filter(|_| !there) {
            self.editor.set_selection(Selection::caret(heading));
        }
        self.edited(window, cx);
        true
    }

    /// Ctrl+End: the end of the text, and from there the end of the notes.
    pub(crate) fn end_of_text(&self) -> Position {
        let doc = &self.editor.doc;
        let end = |b: &Block| Position { block: b.id, offset: if b.kind.is_atomic() { 0 } else { b.inline.len() } };
        let head = self.editor.selection().head;
        let last = end(&doc.blocks[doc.blocks.len() - 1]);
        match doc.notes_start().checked_sub(1).map(|ix| (ix, end(&doc.blocks[ix]))) {
            Some((ix, text)) if text != head && self.editor.ix(head.block) <= ix => text,
            _ => last,
        }
    }
}
