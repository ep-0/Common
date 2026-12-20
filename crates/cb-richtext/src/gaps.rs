//! Gaps: what is still to be written, marked in the text as `[?find the passage in Kant]`. They are plain words of the
//! paragraph, in the file too, so nothing is lost when the essay is read elsewhere.

use std::borrow::Cow;
use std::ops::Range;

use super::{Block, BlockId, Document, Marks};

pub const OPEN: &str = "[?";
pub const CLOSE: &str = "]";

/// Where the gaps in `text` are, with their brackets.
pub fn gaps_in(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = text[from..].find(OPEN).map(|i| from + i) {
        let inside = at + OPEN.len();
        let end = text[inside..].find(['[', ']', '\n']).map(|i| inside + i);
        match end {
            Some(end) if text[end..].starts_with(CLOSE) => {
                out.push(at..end + CLOSE.len());
                from = end + CLOSE.len();
            }
            _ => from = inside,
        }
    }
    out
}

/// `text` without its gaps, which are no part of what is written.
pub(crate) fn without(text: &str) -> Cow<'_, str> {
    let gaps = gaps_in(text);
    if gaps.is_empty() {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    for gap in gaps {
        out.push_str(&text[from..gap.start]);
        out.push(' ');
        from = gap.end;
    }
    out.push_str(&text[from..]);
    Cow::Owned(out)
}

impl Block {
    /// The gaps in what is written here. Code has none.
    pub fn gaps(&self) -> Vec<Range<usize>> {
        if !self.kind.is_textual() || !self.inline.text.contains(OPEN) {
            return Vec::new();
        }
        let in_code = |r: &Range<usize>| self.inline.style_at(r.start + 1).marks.contains(Marks::CODE);
        gaps_in(&self.inline.text).into_iter().filter(|r| !in_code(r)).collect()
    }
}

impl Document {
    pub fn gaps(&self) -> Vec<(BlockId, Range<usize>)> {
        self.blocks.iter().flat_map(|b| b.gaps().into_iter().map(|r| (b.id, r))).collect()
    }
}
