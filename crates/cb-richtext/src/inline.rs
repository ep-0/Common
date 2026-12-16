//! Inline content of one block: a UTF-8 string plus a run list of styles.
//!
//! Invariants (checked by `debug_check`):
//! - the run lengths sum to `text.len()`, every run is non-empty and ends on a char boundary;
//! - adjacent runs never have equal styles, except atom runs (one atom per run);
//! - an atom run is exactly one U+FFFC (3 bytes) and carries the atom's verbatim Markdown.

use std::ops::Range;
use std::sync::Arc;

/// Character marks as a bit set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Marks(pub u8);

impl Marks {
    pub const NONE: Marks = Marks(0);
    pub const BOLD: Marks = Marks(1);
    pub const ITALIC: Marks = Marks(2);
    pub const UNDERLINE: Marks = Marks(4);
    pub const STRIKE: Marks = Marks(8);
    pub const CODE: Marks = Marks(16);
    pub const ALL: [Marks; 5] = [Self::BOLD, Self::ITALIC, Self::UNDERLINE, Self::STRIKE, Self::CODE];

    pub fn contains(self, m: Marks) -> bool {
        self.0 & m.0 == m.0 && m.0 != 0
    }
    pub fn with(self, m: Marks, on: bool) -> Marks {
        if on { Marks(self.0 | m.0) } else { Marks(self.0 & !m.0) }
    }
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// How a link was written, so a dirty block can be written back in the same form. Not part of
/// content equality (`Inline::canonical` compares url and title only).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum LinkKind {
    Inline,
    /// `<https://...>`
    Autolink,
    /// `<me@example.com>`; the model url carries `mailto:` so `[text](mailto:..)` is equivalent.
    Email,
    /// `[text][label]`, `[text][]` and `[text]` resolve through a definition kept as a Raw block.
    Reference { label: String, form: RefForm },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RefForm {
    Full,
    Collapsed,
    Shortcut,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Link {
    pub url: String,
    pub title: String,
    pub kind: LinkKind,
}

/// Style of a run. `atom` is the verbatim Markdown of an unsupported inline construct
/// (image, footnote reference, inline HTML other than the mark tags) shown as one object.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Style {
    pub marks: Marks,
    pub link: Option<Arc<Link>>,
    pub atom: Option<Arc<str>>,
}

impl Style {
    pub fn plain() -> Style {
        Style::default()
    }
    pub fn marks(marks: Marks) -> Style {
        Style { marks, ..Style::default() }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub len: usize,
    pub style: Style,
}

pub const ATOM_CHAR: char = '\u{FFFC}';
pub const ATOM_STR: &str = "\u{FFFC}";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Inline {
    pub text: String,
    pub runs: Vec<Run>,
}

impl Inline {
    pub fn plain(text: &str) -> Inline {
        Inline::styled(text, Style::plain())
    }

    pub fn styled(text: &str, style: Style) -> Inline {
        let mut i = Inline::default();
        i.push(text, style);
        i
    }

    pub fn atom(raw: &str, marks: Marks) -> Inline {
        Inline::atom_with(raw, marks, None)
    }

    /// An atom inside a link keeps the link (`[![badge](b.svg)](https://ci.example.com)`).
    pub fn atom_with(raw: &str, marks: Marks, link: Option<Arc<Link>>) -> Inline {
        Inline::styled(ATOM_STR, Style { marks, link, atom: Some(Arc::from(raw)) })
    }

    /// Plain text with atoms replaced by their source (code blocks and plain-text export).
    pub fn source_text(&self) -> String {
        let mut s = String::with_capacity(self.text.len());
        for (r, style) in self.spans() {
            match &style.atom {
                Some(a) => s.push_str(a),
                None => s.push_str(&self.text[r]),
            }
        }
        s
    }

    pub fn len(&self) -> usize {
        self.text.len()
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// True when `canonical()` would be empty: every character is edge whitespace that Markdown
    /// cannot store (a newline, or a space/tab outside code and atoms). Allocation-free, so the
    /// save path can test every block.
    pub fn is_blank(&self) -> bool {
        self.spans().all(|(r, s)| {
            s.atom.is_none()
                && self.text[r].chars().all(|c| c == '\n' || (matches!(c, ' ' | '\t') && !s.marks.contains(Marks::CODE)))
        })
    }

    /// Appends text with a style, merging with the last run when the styles match.
    pub fn push(&mut self, text: &str, style: Style) {
        if text.is_empty() {
            return;
        }
        self.text.push_str(text);
        if style.atom.is_none()
            && let Some(last) = self.runs.last_mut()
            && last.style == style
            && last.style.atom.is_none()
        {
            last.len += text.len();
            return;
        }
        self.runs.push(Run { len: text.len(), style });
    }

    pub fn append(&mut self, other: &Inline) {
        let mut start = 0;
        for run in &other.runs {
            self.push(&other.text[start..start + run.len], run.style.clone());
            start += run.len;
        }
    }

    /// Iterates `(byte range, style)` per run.
    pub fn spans(&self) -> impl Iterator<Item = (Range<usize>, &Style)> + '_ {
        let mut start = 0;
        self.runs.iter().map(move |r| {
            let range = start..start + r.len;
            start += r.len;
            (range, &r.style)
        })
    }

    pub fn slice(&self, range: Range<usize>) -> Inline {
        let mut out = Inline::default();
        for (r, style) in self.spans() {
            let s = r.start.max(range.start);
            let e = r.end.min(range.end);
            if s < e {
                out.push(&self.text[s..e], style.clone());
            }
        }
        out
    }

    /// Replaces `range` with `with`; returns what was removed.
    pub fn replace(&mut self, range: Range<usize>, with: &Inline) -> Inline {
        assert!(range.start <= range.end && range.end <= self.len(), "replace out of bounds");
        let removed = self.slice(range.clone());
        let mut out = self.slice(0..range.start);
        out.append(with);
        let tail = self.slice(range.end..self.len());
        out.append(&tail);
        *self = out;
        removed
    }

    /// Style of the character before `offset` (or after it at offset 0).
    pub fn style_at(&self, offset: usize) -> Style {
        let mut fallback = Style::default();
        for (r, style) in self.spans() {
            if offset > r.start && offset <= r.end {
                return style.clone();
            }
            if offset == 0 && r.start == 0 {
                fallback = style.clone();
            }
        }
        fallback
    }

    /// The style newly typed text takes at `offset`: the marks of the text before the caret,
    /// never a link or an atom (Word does not extend a hyperlink when you type after it).
    pub fn typing_style(&self, offset: usize) -> Style {
        let s = self.style_at(offset);
        Style { marks: s.marks, link: None, atom: None }
    }

    /// The link at `offset` (the character after it, else the one before) and the byte range of
    /// the adjacent runs that carry the same link.
    pub fn link_range_at(&self, offset: usize) -> Option<(Range<usize>, Arc<Link>)> {
        let spans: Vec<(Range<usize>, &Style)> = self.spans().collect();
        let i = spans
            .iter()
            .position(|(r, s)| s.link.is_some() && r.start <= offset && offset < r.end)
            .or_else(|| spans.iter().position(|(r, s)| s.link.is_some() && r.start < offset && offset <= r.end))?;
        let link = spans[i].1.link.clone()?;
        let same = |s: &Style| s.link.as_deref() == Some(&*link);
        let (mut a, mut b) = (i, i);
        while a > 0 && same(spans[a - 1].1) {
            a -= 1;
        }
        while b + 1 < spans.len() && same(spans[b + 1].1) {
            b += 1;
        }
        Some((spans[a].0.start..spans[b].0.end, link))
    }

    /// True when every character in `range` has `mark` (false for an empty range).
    pub fn all_have(&self, range: Range<usize>, mark: Marks) -> bool {
        if range.is_empty() {
            return false;
        }
        self.spans()
            .filter(|(r, _)| r.start < range.end && r.end > range.start)
            .all(|(_, s)| s.marks.contains(mark))
    }

    /// Marks shared by every character in `range`.
    pub fn common_marks(&self, range: Range<usize>) -> Marks {
        let mut acc: Option<u8> = None;
        for (r, s) in self.spans() {
            if r.start < range.end && r.end > range.start {
                acc = Some(acc.unwrap_or(0xff) & s.marks.0);
            }
        }
        Marks(acc.unwrap_or(0))
    }

    /// A copy of `range` with `f` applied to every run's style.
    pub fn restyled(&self, range: Range<usize>, f: impl Fn(&Style) -> Style) -> Inline {
        let mut out = Inline::default();
        for (r, style) in self.spans() {
            let s = r.start.max(range.start);
            let e = r.end.min(range.end);
            if s < e {
                out.push(&self.text[s..e], f(style));
            }
        }
        out
    }

    /// Canonical form used to define round-trip equality. Bold, italic and strikethrough on
    /// whitespace at the edges of a marked span carry no meaning in Markdown (delimiters must
    /// touch non-space text), so the serializer moves that whitespace outside the delimiters
    /// and this function drops those marks from it. Spaces, tabs and hard breaks at the edges of
    /// a block are insignificant (Markdown strips them; the live model keeps them so that Enter
    /// then Backspace is exact within a session).
    pub fn canonical(&self) -> Inline {
        let mut marks: Vec<(char, usize, Style)> = Vec::new(); // (char, byte offset, style)
        for (r, style) in self.spans() {
            for (i, ch) in self.text[r.clone()].char_indices() {
                let mut style = style.clone();
                if ch == '\n' {
                    // A hard break is not part of a code span.
                    style.marks = style.marks.with(Marks::CODE, false);
                }
                marks.push((ch, r.start + i, style));
            }
        }
        // Edge whitespace and hard breaks of a block cannot be written in Markdown.
        let edge = |m: &(char, usize, Style)| {
            matches!(m.0, '\n' | ' ' | '\t') && m.2.atom.is_none() && (m.0 == '\n' || !m.2.marks.contains(Marks::CODE))
        };
        let lead = marks.iter().take_while(|m| edge(m)).count();
        marks.drain(..lead);
        while marks.last().is_some_and(edge) {
            marks.pop();
        }
        for m in [Marks::BOLD, Marks::ITALIC, Marks::STRIKE] {
            let mut i = 0;
            while i < marks.len() {
                if !marks[i].2.marks.contains(m) || marks[i].2.marks.contains(Marks::CODE) {
                    i += 1;
                    continue;
                }
                let start = i;
                while i < marks.len() && marks[i].2.marks.contains(m) && !marks[i].2.marks.contains(Marks::CODE) {
                    i += 1;
                }
                let end = i; // [start, end) is a maximal span with the mark
                let mut a = start;
                while a < end && marks[a].0.is_whitespace() && marks[a].2.atom.is_none() {
                    marks[a].2.marks = marks[a].2.marks.with(m, false);
                    a += 1;
                }
                let mut b = end;
                while b > a && marks[b - 1].0.is_whitespace() && marks[b - 1].2.atom.is_none() {
                    marks[b - 1].2.marks = marks[b - 1].2.marks.with(m, false);
                    b -= 1;
                }
            }
        }
        let mut out = Inline::default();
        let mut buf = [0u8; 4];
        for (ch, _, style) in marks {
            out.push(ch.encode_utf8(&mut buf), style);
        }
        out
    }

    /// `canonical` with every link in its inline form: the content a link's written form
    /// (reference, autolink) does not change. Used to compare content, never to write.
    pub fn with_inline_links(&self) -> Inline {
        let mut out = Inline::default();
        for (r, style) in self.spans() {
            let mut style = style.clone();
            if let Some(l) = &style.link
                && l.kind != LinkKind::Inline
            {
                style.link = Some(Arc::new(Link { kind: LinkKind::Inline, ..(**l).clone() }));
            }
            out.push(&self.text[r], style);
        }
        out
    }

    pub fn debug_check(&self) {
        let total: usize = self.runs.iter().map(|r| r.len).sum();
        assert_eq!(total, self.text.len(), "runs must cover the text");
        let mut start = 0;
        for (i, r) in self.runs.iter().enumerate() {
            assert!(r.len > 0, "empty run");
            assert!(self.text.is_char_boundary(start + r.len), "run not on char boundary");
            if let Some(a) = &r.style.atom {
                let _ = a;
                assert_eq!(&self.text[start..start + r.len], ATOM_STR, "atom run must be one U+FFFC");
            } else if i > 0 {
                assert!(self.runs[i - 1].style != r.style || self.runs[i - 1].style.atom.is_some(), "unmerged runs");
            }
            start += r.len;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replace_and_slice_keep_invariants() {
        let mut i = Inline::plain("hello world");
        i.replace(0..5, &Inline::styled("HELLO", Style::marks(Marks::BOLD)));
        i.debug_check();
        assert_eq!(i.text, "HELLO world");
        assert_eq!(i.runs.len(), 2);
        let removed = i.replace(3..8, &Inline::default());
        assert_eq!(removed.text, "LO wo");
        i.debug_check();
        assert_eq!(i.text, "HELrld");
        assert!(i.all_have(0..3, Marks::BOLD));
        assert!(!i.all_have(0..4, Marks::BOLD));
    }

    #[test]
    fn canonical_hoists_edge_whitespace() {
        let mut i = Inline::default();
        i.push("a", Style::plain());
        i.push(" b ", Style::marks(Marks::BOLD));
        i.push("c", Style::plain());
        let c = i.canonical();
        let mut want = Inline::default();
        want.push("a ", Style::plain());
        want.push("b", Style::marks(Marks::BOLD));
        want.push(" c", Style::plain());
        assert_eq!(c, want);
    }
}
