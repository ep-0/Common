//! Markdown codec: pulldown-cmark 0.13 with byte offsets in, source-splicing writer out.
//!
//! Guarantees (tested in tests/roundtrip.rs, tests/edit_sequences.rs, tests/adversarial.rs):
//! 1. `serialize(parse(s)) == s` byte for byte when nothing was edited (BOM and CRLF included).
//! 2. Clean blocks are copied from the source when their container context is unchanged; the
//!    source between two originally adjacent clean blocks is copied too.
//! 3. Unsupported constructs are Raw blocks (block level) or atoms (inline: images, footnote
//!    references, inline HTML, Pandoc citations) and are written back verbatim. A footnote of one
//!    paragraph is a Note block.
//! 4. `verify(doc, serialize(doc))`: the saved text reopens as the model (kinds, container
//!    structure up to id renaming, tightness, canonical inline content).

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, LinkType, Options, Parser, Tag, TagEnd};

use super::inline::{ATOM_CHAR, Inline, Link, LinkKind, Marks, RefForm, Style};
use super::{
    Block, BlockKind, Container, ContainerId, Document, Eol, HeadingMap, ListItem, ListKind, SourceSpan,
    can_follow_tight, common_prefix, continuation_path,
};

pub fn options() -> Options {
    // Deliberately NOT enabled: smart punctuation (changes text), heading attributes (would strip
    // `{#id}` from text), math and GFM alerts (would turn literal text into constructs).
    Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS
}

// ------------------------------------------------------------------------------------------------
// Preprocessing: BOM and line endings
// ------------------------------------------------------------------------------------------------

fn prepare(src: &str) -> (Cow<'_, str>, Eol, bool) {
    let (bom, s) = match src.strip_prefix('\u{feff}') {
        Some(rest) => (true, rest),
        None => (false, src),
    };
    if !s.contains('\r') {
        return (Cow::Borrowed(s), Eol::Lf, bom);
    }
    let b = s.as_bytes();
    let crlf_only = b.iter().enumerate().all(|(i, &c)| match c {
        b'\r' => b.get(i + 1) == Some(&b'\n'),
        b'\n' => i > 0 && b[i - 1] == b'\r',
        _ => true,
    });
    if crlf_only { (Cow::Owned(s.replace("\r\n", "\n")), Eol::Crlf, bom) } else { (Cow::Borrowed(s), Eol::Mixed, bom) }
}

// ------------------------------------------------------------------------------------------------
// Container prefixes (shared by parse and write)
// ------------------------------------------------------------------------------------------------

/// Measures the container prefix of a leaf's first source line. `opened[d]` says whether
/// container `d` starts on this line. Returns `(consumed bytes, content pad)` per container, or
/// None when the line does not have the expected shape (tabs, a missing `>`).
fn measure_prefix(line: &str, path: &[Container], opened: &[bool]) -> Option<Vec<(usize, usize)>> {
    let b = line.as_bytes();
    let mut i = 0;
    let mut out = Vec::with_capacity(path.len());
    for (d, c) in path.iter().enumerate() {
        let start = i;
        let mut pad;
        match c {
            Container::Quote { .. } => {
                let mut sp = 0;
                while sp < 3 && b.get(i) == Some(&b' ') {
                    i += 1;
                    sp += 1;
                }
                if b.get(i) != Some(&b'>') {
                    return None;
                }
                i += 1;
                if b.get(i) == Some(&b' ') {
                    i += 1;
                }
                pad = i - start;
            }
            Container::Item(it) if opened[d] => {
                let mut sp = 0;
                while sp < 3 && b.get(i) == Some(&b' ') {
                    i += 1;
                    sp += 1;
                }
                match it.kind {
                    ListKind::Bullet(_) => {
                        if !matches!(b.get(i), Some(b'-' | b'*' | b'+')) {
                            return None;
                        }
                        i += 1;
                    }
                    ListKind::Ordered(_) => {
                        let ds = i;
                        while b.get(i).is_some_and(u8::is_ascii_digit) {
                            i += 1;
                        }
                        if i == ds || i - ds > 9 || !matches!(b.get(i), Some(b'.' | b')')) {
                            return None;
                        }
                        i += 1;
                    }
                }
                let ms = i;
                while b.get(i) == Some(&b' ') {
                    i += 1;
                }
                let n = i - ms;
                if i >= b.len() {
                    pad = ms - start + 1; // empty first line: content indent is marker + 1
                } else if n == 0 {
                    return None;
                } else if n >= 5 {
                    i = ms + 1; // indented code inside the item
                    pad = i - start;
                } else {
                    pad = i - start;
                }
            }
            Container::Item(it) => {
                let want = it.pad as usize;
                if want == 0 {
                    return None;
                }
                let mut sp = 0;
                while sp < want && b.get(i) == Some(&b' ') {
                    i += 1;
                    sp += 1;
                }
                if sp < want && i < b.len() {
                    return None;
                }
                pad = want;
            }
        }
        if line[start..i.min(line.len())].contains('\t') {
            return None;
        }
        pad = pad.max(1);
        out.push((i - start, pad));
    }
    Some(out)
}

/// Strips the continuation prefix of `path` from a line (lenient: stops at a lazy line).
fn strip_cont<'a>(line: &'a str, path: &[Container]) -> &'a str {
    let b = line.as_bytes();
    let mut i = 0;
    for c in path {
        match c {
            Container::Quote { .. } => {
                let mut j = i;
                let mut sp = 0;
                while sp < 3 && b.get(j) == Some(&b' ') {
                    j += 1;
                    sp += 1;
                }
                if b.get(j) != Some(&b'>') {
                    break;
                }
                j += 1;
                if b.get(j) == Some(&b' ') {
                    j += 1;
                }
                i = j;
            }
            Container::Item(it) => {
                let want = it.pad.max(1) as usize;
                let mut sp = 0;
                while sp < want && b.get(i) == Some(&b' ') {
                    i += 1;
                    sp += 1;
                }
            }
        }
    }
    &line[i.min(line.len())..]
}

/// Removes container prefixes from every line after the first of a multi-line atom or Raw body.
fn strip_following_lines(text: &str, path: &[Container]) -> String {
    if !text.contains('\n') || path.is_empty() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    for (k, line) in text.split('\n').enumerate() {
        if k > 0 {
            out.push('\n');
            out.push_str(strip_cont(line, path));
        } else {
            out.push_str(line);
        }
    }
    out
}

// ------------------------------------------------------------------------------------------------
// Parse
// ------------------------------------------------------------------------------------------------

struct Leaf {
    kind: BlockKind,
    heading: Option<u8>,
    path: Vec<Container>,
    inline: Inline,
    start: usize,
    end: usize,
    /// Bytes of container prefix on the first source line (None = could not be measured).
    prefix_len: Option<usize>,
}

enum Frame {
    Quote { id: ContainerId, leaves: usize },
    List { loose: bool, first_leaf: usize, depth: usize },
    Item { id: ContainerId, start: usize, leaves: usize, checked: Option<bool>, kind: ListKind, number: u64, pad: u8 },
}

#[derive(Default)]
struct OpenLeaf {
    kind: Option<BlockKind>,
    heading: Option<u8>,
    path: Vec<Container>,
    inline: Inline,
    start: usize,
    end: usize,
    implicit: bool,
    counts: [u16; 4], // bold, italic, underline, strike
    link: Option<Arc<Link>>,
    atom_skip: u32,
    prefix_len: Option<usize>,
    /// (text start, text len, verbatim) for each plain Text event, plus its source range.
    chunks: Vec<(usize, usize, bool, Range<usize>)>,
}

impl OpenLeaf {
    fn style(&self) -> Style {
        let mut m = Marks::NONE;
        for (i, mark) in [Marks::BOLD, Marks::ITALIC, Marks::UNDERLINE, Marks::STRIKE].into_iter().enumerate() {
            if self.counts[i] > 0 {
                m = m.with(mark, true);
            }
        }
        Style { marks: m, link: self.link.clone(), atom: None }
    }
    fn count_ix(m: Marks) -> usize {
        match m {
            Marks::BOLD => 0,
            Marks::ITALIC => 1,
            Marks::UNDERLINE => 2,
            _ => 3,
        }
    }
}

struct P<'s> {
    src: &'s str,
    frames: Vec<Frame>,
    leaves: Vec<Leaf>,
    cur: Option<OpenLeaf>,
    pending_start: Option<usize>,
    raw_skip: Option<(u32, usize)>,
    next_cid: u32,
    /// Paragraphs that are written as premises are premises.
    premises: bool,
}

/// Inline HTML tags that map to marks. Everything else is an atom.
fn html_mark(tag: &str) -> Option<(Marks, bool)> {
    let t = tag.trim();
    let (closing, name) = if let Some(rest) = t.strip_prefix("</") {
        (true, rest.strip_suffix('>')?)
    } else {
        (false, t.strip_prefix('<')?.strip_suffix('>')?)
    };
    let mark = match name.trim().to_ascii_lowercase().as_str() {
        "u" | "ins" => Marks::UNDERLINE,
        "strong" | "b" => Marks::BOLD,
        "em" | "i" => Marks::ITALIC,
        "del" | "s" | "strike" => Marks::STRIKE,
        _ => return None,
    };
    Some((mark, closing))
}

fn line_start(src: &str, pos: usize) -> usize {
    src[..pos].rfind('\n').map(|i| i + 1).unwrap_or(0)
}

fn line_at(src: &str, pos: usize) -> &str {
    let s = line_start(src, pos);
    let e = src[s..].find('\n').map(|i| s + i).unwrap_or(src.len());
    &src[s..e]
}

/// Extends `start..end` to whole lines, excluding the final line ending.
fn extend_lines(src: &str, start: usize, end: usize) -> Range<usize> {
    let s = line_start(src, start);
    let b = src.as_bytes();
    let mut e = end.max(s);
    while e > s && (b[e - 1] == b'\n' || b[e - 1] == b'\r') {
        e -= 1;
    }
    let mut e = src[e..].find('\n').map(|i| e + i).unwrap_or(src.len());
    if e > s && b[e - 1] == b'\r' {
        e -= 1;
    }
    s..e
}

/// Pandoc citation group content (`@key`, `-@key`, `see @a, p. 3; @b`).
fn is_citation(inner: &str) -> bool {
    if inner.starts_with('?') {
        // A gap, whatever is noted in it.
        return false;
    }
    let b = inner.as_bytes();
    b.iter().enumerate().any(|(k, &c)| {
        c == b'@'
            && (k == 0 || matches!(b[k - 1], b' ' | b';' | b'-'))
            && b.get(k + 1).is_some_and(|n| n.is_ascii_alphanumeric() || *n == b'_')
    })
}

/// Turns `[..@key..]` spans of plain, verbatim source text into citation atoms, so the writer
/// never escapes their brackets and the caret treats them as one object.
fn recognize_citations(inline: &Inline, chunks: &[(usize, usize, bool, Range<usize>)]) -> Option<Inline> {
    to_atoms(inline, find_citations(inline, chunks))
}

/// References to premises (`(@label)`), from `from` on, are atoms too.
fn find_references(inline: &Inline, chunks: &[(usize, usize, bool, Range<usize>)], from: usize) -> Vec<Range<usize>> {
    let written = crate::premises::written_in(&inline.text).into_iter();
    written.filter(|r| r.start >= from && is_plain_source(inline, chunks, r)).collect()
}

/// `r` is written in the source as it reads, outside code and links.
fn is_plain_source(inline: &Inline, chunks: &[(usize, usize, bool, Range<usize>)], r: &Range<usize>) -> bool {
    covered_verbatim(r.clone(), chunks)
        && inline
            .spans()
            .filter(|(s, _)| s.start < r.end && s.end > r.start)
            .all(|(_, s)| s.link.is_none() && s.atom.is_none() && !s.marks.contains(Marks::CODE))
}

fn find_citations(inline: &Inline, chunks: &[(usize, usize, bool, Range<usize>)]) -> Vec<Range<usize>> {
    let t = &inline.text;
    let mut found: Vec<Range<usize>> = Vec::new();
    let mut i = 0;
    while let Some(off) = t[i..].find('[') {
        let a = i + off;
        let rest = &t[a + 1..];
        let Some(close) = rest.find([']', '[', '\n']) else { break };
        if rest.as_bytes()[close] != b']' {
            i = a + 1;
            continue;
        }
        let b = a + 1 + close + 1; // one past ']'
        if is_citation(&t[a + 1..b - 1]) && is_plain_source(inline, chunks, &(a..b)) {
            found.push(a..b);
            i = b;
        } else {
            i = a + 1;
        }
    }
    found
}

/// `found` (in order, apart from each other) as atoms.
fn to_atoms(inline: &Inline, found: Vec<Range<usize>>) -> Option<Inline> {
    let t = &inline.text;
    if found.is_empty() {
        return None;
    }
    let mut out = Inline::default();
    let mut at = 0;
    for r in found {
        out.append(&inline.slice(at..r.start));
        let marks = inline.style_at(r.start + 1).marks;
        out.append(&Inline::atom(&t[r.clone()], marks));
        at = r.end;
    }
    out.append(&inline.slice(at..inline.len()));
    Some(out)
}

fn covered_verbatim(r: Range<usize>, chunks: &[(usize, usize, bool, Range<usize>)]) -> bool {
    let mut pos = r.start;
    let mut last_src_end: Option<usize> = None;
    for (ts, tl, verbatim, sr) in chunks {
        let (ts, te) = (*ts, ts + tl);
        if te <= pos || ts >= r.end {
            continue;
        }
        if ts > pos || !verbatim {
            return false;
        }
        // Offset of `pos` inside this chunk maps 1:1 to source (verbatim chunk).
        let src_pos = sr.start + (pos - ts);
        if let Some(prev) = last_src_end
            && prev != src_pos
        {
            return false;
        }
        let end = te.min(r.end);
        last_src_end = Some(sr.start + (end - ts));
        pos = end;
        if pos >= r.end {
            return true;
        }
    }
    false
}

/// Citation text in an inline built by the app (a Book insert) becomes citation atoms, as it
/// would on reopening the saved file.
pub fn citations_to_atoms(inl: &Inline) -> Inline {
    let chunks: Vec<(usize, usize, bool, Range<usize>)> = inl
        .spans()
        .filter(|(_, s)| s.link.is_none() && s.atom.is_none() && !s.marks.contains(Marks::CODE))
        .map(|(r, _)| (r.start, r.len(), true, r))
        .collect();
    recognize_citations(inl, &chunks).unwrap_or_else(|| inl.clone())
}

/// Citation (`[@key]`) and footnote reference (`[^1]`) atoms: bracketed text whose atom-ness
/// depends on context (a footnote definition elsewhere), never on how it is written.
fn is_citation_atom(raw: &str) -> bool {
    if crate::premises::reference_label(raw).is_some() {
        // Plain text again once its premise is gone, unless the label is the app's own.
        return true;
    }
    raw.len() >= 2
        && raw.starts_with('[')
        && raw.ends_with(']')
        && !raw[1..raw.len() - 1].contains(['[', ']', '\n'])
        && (is_citation(&raw[1..raw.len() - 1]) || raw.starts_with("[^"))
}

/// Canonical content with citation and footnote-reference atoms flattened to their text: typed
/// `[@key]` (plain text in the model) and a reopened citation atom are the same content, and so
/// are a `[^1]` atom and the plain `[^1]` it reopens as once its definition is deleted.
pub fn flat(inl: &Inline) -> Inline {
    let c = inl.canonical().with_inline_links().canonical();
    if !c.spans().any(|(_, s)| s.atom.as_deref().is_some_and(is_citation_atom)) {
        return c;
    }
    let mut out = Inline::default();
    for (r, s) in c.spans() {
        match s.atom.as_deref() {
            Some(raw) if is_citation_atom(raw) => out.push(raw, Style { marks: s.marks, link: s.link.clone(), atom: None }),
            _ => out.append(&c.slice(r)),
        }
    }
    out.canonical()
}

impl<'s> P<'s> {
    fn new(src: &'s str) -> Self {
        P { src, frames: Vec::new(), leaves: Vec::new(), cur: None, pending_start: None, raw_skip: None, next_cid: 1, premises: false }
    }

    fn cid(&mut self) -> ContainerId {
        let c = ContainerId(self.next_cid);
        self.next_cid += 1;
        c
    }

    /// The container path for a new leaf, and which containers it opens.
    fn path(&self) -> (Vec<Container>, Vec<bool>) {
        let mut path = Vec::new();
        let mut opened = Vec::new();
        for f in &self.frames {
            match f {
                Frame::Quote { id, leaves } => {
                    path.push(Container::Quote { id: *id });
                    opened.push(*leaves == 0);
                }
                Frame::List { .. } => {}
                Frame::Item { id, leaves, checked, kind, number, pad, .. } => {
                    path.push(Container::Item(ListItem {
                        id: *id,
                        kind: *kind,
                        first: *leaves == 0,
                        checked: if *leaves == 0 { *checked } else { None },
                        number: *number,
                        tight: true,
                        pad: *pad,
                    }));
                    opened.push(*leaves == 0);
                }
            }
        }
        (path, opened)
    }

    /// Path for a leaf starting at `start`, with item pads measured from its first line.
    fn leaf_path(&mut self, start: usize) -> (Vec<Container>, Option<usize>) {
        let (mut path, opened) = self.path();
        let line = line_at(self.src, start);
        let m = measure_prefix(line, &path, &opened);
        if let Some(m) = &m {
            let mut d = 0;
            for f in &mut self.frames {
                match f {
                    Frame::Quote { .. } => d += 1,
                    Frame::List { .. } => {}
                    Frame::Item { pad, .. } => {
                        if opened[d] {
                            *pad = m[d].1.min(255) as u8;
                            if let Container::Item(it) = &mut path[d] {
                                it.pad = *pad;
                            }
                        }
                        d += 1;
                    }
                }
            }
        }
        let prefix_len = m.map(|m| m.iter().map(|x| x.0).sum());
        (path, prefix_len)
    }

    fn note_leaf(&mut self) {
        for f in &mut self.frames {
            match f {
                Frame::Quote { leaves, .. } | Frame::Item { leaves, .. } => *leaves += 1,
                Frame::List { .. } => {}
            }
        }
    }

    fn open_leaf(&mut self, kind: BlockKind, heading: Option<u8>, start: usize, implicit: bool) {
        self.close_leaf_if_implicit();
        let start = self.pending_start.take().map_or(start, |p| p.min(start));
        let (path, prefix_len) = self.leaf_path(start);
        self.note_leaf();
        if !implicit && kind == BlockKind::Paragraph {
            // An explicit paragraph directly inside an item means the list is loose.
            if matches!(self.frames.last(), Some(Frame::Item { .. })) {
                for f in self.frames.iter_mut().rev() {
                    if let Frame::List { loose, .. } = f {
                        *loose = true;
                        break;
                    }
                }
            }
        }
        self.cur = Some(OpenLeaf { kind: Some(kind), heading, path, start, end: start, implicit, prefix_len, ..Default::default() });
    }

    fn close_leaf(&mut self, end: usize) {
        if let Some(mut l) = self.cur.take() {
            l.end = l.end.max(end);
            let mut kind = l.kind.take().unwrap_or(BlockKind::Paragraph);
            if let BlockKind::Code { .. } = &mut kind {
                if l.inline.text.ends_with('\n') {
                    l.inline.text.pop();
                    if let Some(r) = l.inline.runs.last_mut() {
                        r.len -= 1;
                        if r.len == 0 {
                            l.inline.runs.pop();
                        }
                    }
                }
            } else {
                let premise = self.premise(&l, &kind);
                let from = premise.as_ref().map_or(0, |p| p.len() + "(@)".len());
                let mut found = find_citations(&l.inline, &l.chunks);
                let refs = find_references(&l.inline, &l.chunks, from);
                found.extend(refs.into_iter().filter(|r| !found.iter().any(|c| r.start < c.end && c.start < r.end)).collect::<Vec<_>>());
                found.sort_by_key(|r| r.start);
                if let Some(cited) = to_atoms(&l.inline, found) {
                    l.inline = cited;
                }
                if let Some(label) = premise {
                    let space = l.inline.text[from..].starts_with(' ');
                    l.inline = l.inline.slice(from + usize::from(space)..l.inline.len());
                    kind = BlockKind::Premise(label.as_str().into());
                }
            }
            if matches!(kind, BlockKind::Heading(_)) && l.inline.text.contains('\n') {
                // A hard break in a setext heading: headings are one line in the model (I4).
                l.inline.text = l.inline.text.replace('\n', " ");
            }
            self.leaves.push(Leaf {
                kind,
                heading: l.heading,
                path: l.path,
                inline: l.inline,
                start: l.start,
                end: l.end,
                prefix_len: l.prefix_len,
            });
        }
    }

    /// The label of a paragraph that is written as a premise.
    fn premise(&self, l: &OpenLeaf, kind: &BlockKind) -> Option<String> {
        if !self.premises || *kind != BlockKind::Paragraph || l.heading.is_some() || !l.path.is_empty() {
            return None;
        }
        let label = crate::premises::opening(&l.inline.text)?;
        let whole = 0..label.len() + "(@)".len();
        let at = l.chunks.first().map(|(.., r)| r.start)?;
        let escaped = self.src[..at].ends_with('\\');
        let plain = l.inline.spans().take_while(|(r, _)| r.start < whole.end).all(|(_, s)| s.marks == Marks::NONE);
        (!escaped && plain && is_plain_source(&l.inline, &l.chunks, &whole)).then(|| label.to_owned())
    }

    fn close_leaf_if_implicit(&mut self) {
        if self.cur.as_ref().is_some_and(|l| l.implicit) {
            let end = self.cur.as_ref().map(|l| l.end).unwrap_or(0);
            self.close_leaf(end);
        }
    }

    fn container_start(&mut self, start: usize) {
        self.close_leaf_if_implicit();
        self.pending_start = Some(self.pending_start.map_or(start, |p| p.min(start)));
    }

    fn push_leaf(&mut self, kind: BlockKind, start: usize, end: usize) {
        let start = self.pending_start.take().map_or(start, |p| p.min(start));
        let (path, prefix_len) = self.leaf_path(start);
        self.note_leaf();
        self.leaves.push(Leaf { kind, heading: None, path, inline: Inline::default(), start, end, prefix_len });
    }

    fn item_marker(&self, start: usize) -> (ListKind, u64) {
        let rest = self.src[start..].trim_start_matches([' ', '\t']);
        let b = rest.as_bytes();
        match b.first() {
            Some(c @ (b'-' | b'*' | b'+')) => (ListKind::Bullet(*c), 0),
            _ => {
                let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
                let delim = rest.as_bytes().get(digits.len()).copied().unwrap_or(b'.');
                (ListKind::Ordered(delim), digits.parse().unwrap_or(1))
            }
        }
    }

    fn inline_event(&mut self, ev: Event<'_>, range: Range<usize>) {
        if self.cur.is_none() {
            self.open_leaf(BlockKind::Paragraph, None, range.start, true);
        }
        let src = self.src;
        let Some(l) = self.cur.as_mut() else { return };
        l.end = l.end.max(range.end);
        if l.atom_skip > 0 {
            match ev {
                Event::Start(_) => l.atom_skip += 1,
                Event::End(_) => l.atom_skip -= 1,
                _ => {}
            }
            return;
        }
        let is_code_block = matches!(l.kind, Some(BlockKind::Code { .. }));
        let atom = |l: &mut OpenLeaf, raw: &str| {
            let s = l.style();
            let raw = strip_following_lines(raw, &l.path);
            l.inline.append(&Inline::atom_with(&raw, s.marks, s.link));
        };
        match ev {
            Event::Text(t) => {
                if is_code_block {
                    l.inline.push(&t, Style::plain());
                } else {
                    let s = l.style();
                    if s.link.is_none() {
                        let verbatim = src.get(range.clone()) == Some(&*t);
                        l.chunks.push((l.inline.len(), t.len(), verbatim, range.clone()));
                    }
                    l.inline.push(&t, s);
                }
            }
            Event::Code(t) => {
                let mut s = l.style();
                s.marks = s.marks.with(Marks::CODE, true);
                l.inline.push(&t, s);
            }
            Event::SoftBreak => {
                let s = l.style();
                l.inline.push(" ", s);
            }
            Event::HardBreak => {
                let s = l.style();
                l.inline.push("\n", s);
            }
            Event::Start(Tag::Emphasis) => l.counts[1] += 1,
            Event::End(TagEnd::Emphasis) => l.counts[1] = l.counts[1].saturating_sub(1),
            Event::Start(Tag::Strong) => l.counts[0] += 1,
            Event::End(TagEnd::Strong) => l.counts[0] = l.counts[0].saturating_sub(1),
            Event::Start(Tag::Strikethrough) => l.counts[3] += 1,
            Event::End(TagEnd::Strikethrough) => l.counts[3] = l.counts[3].saturating_sub(1),
            Event::Start(Tag::Link { link_type, dest_url, title, id }) => {
                let reference = |form| LinkKind::Reference { label: id.to_string(), form };
                let kind = match link_type {
                    LinkType::Autolink => LinkKind::Autolink,
                    LinkType::Email => LinkKind::Email,
                    LinkType::Reference | LinkType::ReferenceUnknown => reference(RefForm::Full),
                    LinkType::Collapsed | LinkType::CollapsedUnknown => reference(RefForm::Collapsed),
                    LinkType::Shortcut | LinkType::ShortcutUnknown => reference(RefForm::Shortcut),
                    _ => LinkKind::Inline,
                };
                let url = if link_type == LinkType::Email && !dest_url.starts_with("mailto:") {
                    format!("mailto:{dest_url}")
                } else {
                    dest_url.to_string()
                };
                l.link = Some(Arc::new(Link { url, title: title.to_string(), kind }));
            }
            Event::End(TagEnd::Link) => l.link = None,
            Event::Start(Tag::Image { .. } | Tag::Superscript | Tag::Subscript) => {
                atom(l, &src[range]);
                l.atom_skip = 1;
            }
            Event::InlineHtml(h) => match html_mark(&h) {
                Some((m, false)) => l.counts[OpenLeaf::count_ix(m)] += 1,
                Some((m, true)) if l.counts[OpenLeaf::count_ix(m)] > 0 => l.counts[OpenLeaf::count_ix(m)] -= 1,
                _ => atom(l, &src[range]),
            },
            Event::FootnoteReference(_) | Event::InlineMath(_) | Event::DisplayMath(_) | Event::Html(_) => {
                atom(l, &src[range])
            }
            Event::TaskListMarker(_) | Event::Rule | Event::Start(_) | Event::End(_) => {}
        }
    }

    /// A footnote as a block of its own, if it is one paragraph or empty. Anything else is kept as it was written: also
    /// what is in the source and no event tells of, as a link definition.
    fn push_note(&mut self, range: Range<usize>, events: Vec<(Event<'_>, Range<usize>)>) {
        let src = self.src;
        // The label as it stands, and where the text begins.
        let label = src[range.clone()].strip_prefix("[^").and_then(|s| s.find("]:").map(|i| &s[..i]));
        let text = range.start + label.map_or(0, |l| "[^]:".len() + l.len());
        let blank = |r: Range<usize>| src.get(r).is_some_and(|s| s.trim().is_empty());
        let one_line = |ev: &Event<'_>, r: &Range<usize>| {
            !matches!(ev, Event::InlineHtml(_) | Event::Start(Tag::Image { .. })) || !src[r.clone()].contains('\n')
        };
        let simple = match events.as_slice() {
            [] => blank(text..range.end),
            [(Event::Start(Tag::Paragraph), p), inner @ .., (Event::End(TagEnd::Paragraph), _)] => {
                blank(text..p.start) && inner.iter().all(|(e, r)| is_inline(e) && one_line(e, r))
            }
            _ => false,
        };
        let Some(label) = label.filter(|_| simple && self.frames.is_empty()) else {
            return self.push_leaf(BlockKind::Raw, range.start, range.end);
        };
        let end = events.last().map_or(text, |(_, p)| p.end);
        self.open_leaf(BlockKind::Note(label.into()), None, range.start, false);
        for (ev, r) in events {
            if is_inline(&ev) {
                self.inline_event(ev, r);
            }
        }
        self.close_leaf(end);
    }

    fn run<'e>(mut self, events: impl Iterator<Item = (Event<'e>, Range<usize>)>) -> (Vec<Leaf>, u32) {
        // The footnote that is being read: how deep it is, and what it holds so far.
        let mut note: Option<(u32, Vec<(Event<'e>, Range<usize>)>)> = None;
        for (ev, range) in events {
            if let Some((depth, held)) = &mut note {
                match &ev {
                    Event::Start(_) => *depth += 1,
                    Event::End(_) => *depth -= 1,
                    _ => {}
                }
                if *depth > 0 {
                    held.push((ev, range));
                } else if let Some((_, held)) = note.take() {
                    self.push_note(range, held);
                }
                continue;
            }
            if let Some((depth, start)) = self.raw_skip.as_mut() {
                match ev {
                    Event::Start(_) => *depth += 1,
                    Event::End(_) => {
                        *depth -= 1;
                        if *depth == 0 {
                            let start = *start;
                            self.raw_skip = None;
                            self.push_leaf(BlockKind::Raw, start, range.end);
                        }
                    }
                    _ => {}
                }
                continue;
            }
            match ev {
                Event::Start(Tag::Paragraph) => self.open_leaf(BlockKind::Paragraph, None, range.start, false),
                Event::End(TagEnd::Paragraph) => self.close_leaf(range.end),
                Event::Start(Tag::Heading { level, .. }) => {
                    let n = match level {
                        HeadingLevel::H1 => 1,
                        HeadingLevel::H2 => 2,
                        HeadingLevel::H3 => 3,
                        HeadingLevel::H4 => 4,
                        HeadingLevel::H5 => 5,
                        HeadingLevel::H6 => 6,
                    };
                    self.open_leaf(BlockKind::Heading(n), Some(n), range.start, false)
                }
                Event::End(TagEnd::Heading(_)) => self.close_leaf(range.end),
                Event::Start(Tag::CodeBlock(kind)) => {
                    let info = match kind {
                        CodeBlockKind::Fenced(info) => info.to_string(),
                        CodeBlockKind::Indented => String::new(),
                    };
                    self.open_leaf(BlockKind::Code { info }, None, range.start, false)
                }
                Event::End(TagEnd::CodeBlock) => self.close_leaf(range.end),
                Event::Start(Tag::BlockQuote(_)) => {
                    self.container_start(range.start);
                    let id = self.cid();
                    self.frames.push(Frame::Quote { id, leaves: 0 });
                }
                Event::End(TagEnd::BlockQuote(_)) => {
                    self.close_leaf_if_implicit();
                    if let Some(Frame::Quote { leaves: 0, .. }) = self.frames.last() {
                        let start = self.pending_start.unwrap_or(range.start);
                        self.push_leaf(BlockKind::Paragraph, start, range.end);
                    }
                    self.frames.pop();
                }
                Event::Start(Tag::List(_)) => {
                    self.container_start(range.start);
                    let depth = self.frames.iter().filter(|f| !matches!(f, Frame::List { .. })).count();
                    self.frames.push(Frame::List { loose: false, first_leaf: self.leaves.len(), depth });
                }
                Event::End(TagEnd::List(_)) => {
                    self.close_leaf_if_implicit();
                    if let Some(Frame::List { loose, first_leaf, depth }) = self.frames.pop() {
                        for leaf in &mut self.leaves[first_leaf..] {
                            if let Some(Container::Item(item)) = leaf.path.get_mut(depth) {
                                item.tight = !loose;
                            }
                        }
                    }
                }
                Event::Start(Tag::Item) => {
                    self.container_start(range.start);
                    let (kind, number) = self.item_marker(range.start);
                    let id = self.cid();
                    self.frames.push(Frame::Item { id, start: range.start, leaves: 0, checked: None, kind, number, pad: 0 });
                }
                Event::End(TagEnd::Item) => {
                    self.close_leaf_if_implicit();
                    if let Some(Frame::Item { leaves: 0, start, .. }) = self.frames.last() {
                        let start = *start;
                        self.push_leaf(BlockKind::Paragraph, start, range.end);
                    }
                    self.frames.pop();
                }
                Event::TaskListMarker(checked) => {
                    if let Some(Frame::Item { checked: c, .. }) = self.frames.last_mut() {
                        *c = Some(checked);
                    }
                    if let Some(l) = self.cur.as_mut()
                        && let Some(Container::Item(item)) = l.path.last_mut()
                        && item.first
                    {
                        item.checked = Some(checked);
                    }
                }
                Event::Rule => {
                    self.close_leaf_if_implicit();
                    self.push_leaf(BlockKind::Rule, range.start, range.end);
                }
                Event::Start(Tag::FootnoteDefinition(_)) => {
                    self.close_leaf_if_implicit();
                    note = Some((1, Vec::new()));
                }
                Event::Start(
                    Tag::HtmlBlock | Tag::Table(_) | Tag::MetadataBlock(_) | Tag::DefinitionList,
                ) => {
                    self.close_leaf_if_implicit();
                    self.raw_skip = Some((1, range.start));
                }
                ev => {
                    let in_leaf_block = self.cur.as_ref().is_some_and(|l| !l.implicit);
                    if in_leaf_block || is_inline(&ev) {
                        self.inline_event(ev, range);
                    }
                }
            }
        }
        self.close_leaf_if_implicit();
        (self.leaves, self.next_cid)
    }
}

fn is_inline(ev: &Event<'_>) -> bool {
    matches!(
        ev,
        Event::Text(_)
            | Event::Code(_)
            | Event::InlineHtml(_)
            | Event::Html(_)
            | Event::FootnoteReference(_)
            | Event::InlineMath(_)
            | Event::DisplayMath(_)
            | Event::SoftBreak
            | Event::HardBreak
            | Event::Start(
                Tag::Emphasis | Tag::Strong | Tag::Strikethrough | Tag::Link { .. } | Tag::Image { .. } | Tag::Superscript | Tag::Subscript
            )
            | Event::End(
                TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link | TagEnd::Image | TagEnd::Superscript | TagEnd::Subscript
            )
    )
}

fn is_blankish(line: &str) -> bool {
    line.chars().all(|c| c.is_whitespace() || c == '>')
}

/// Leaves plus Raw gap blocks, in source order, with whole-line ranges.
fn leaves_with_gaps(src: &str, leaves: Vec<Leaf>) -> Vec<(Range<usize>, Leaf)> {
    // Whole lines, and repair overlaps (should not happen) by merging into Raw.
    let mut ranged: Vec<(Range<usize>, Leaf)> = Vec::with_capacity(leaves.len());
    for leaf in leaves {
        let r = extend_lines(src, leaf.start, leaf.end);
        if let Some((prev, prev_leaf)) = ranged.last_mut()
            && r.start < prev.end
        {
            *prev = prev.start..prev.end.max(r.end);
            prev_leaf.kind = BlockKind::Raw;
            continue;
        }
        ranged.push((r, leaf));
    }
    // Non-blank text between leaves (link reference definitions, stray markers) becomes Raw,
    // inside the containers its neighbours share.
    let mut all: Vec<(Range<usize>, Leaf)> = Vec::with_capacity(ranged.len() + 4);
    let mut cursor = 0;
    let gap_raws = |from: usize, to: usize, path: &[Container], all: &mut Vec<(Range<usize>, Leaf)>| {
        let mut run: Option<Range<usize>> = None;
        let mut off = from;
        let flush = |r: Range<usize>, all: &mut Vec<(Range<usize>, Leaf)>| {
            let leaf = Leaf {
                kind: BlockKind::Raw,
                heading: None,
                path: continuation_path(path),
                inline: Inline::default(),
                start: r.start,
                end: r.end,
                prefix_len: None,
            };
            all.push((r, leaf));
        };
        for line in src[from..to].split_inclusive('\n') {
            let content = line.trim_end_matches(['\n', '\r']);
            let lr = off..off + content.len();
            if is_blankish(content) {
                if let Some(r) = run.take() {
                    flush(r, all);
                }
            } else {
                run = Some(match run {
                    Some(r) => r.start..lr.end,
                    None => lr,
                });
            }
            off += line.len();
        }
        if let Some(r) = run {
            flush(r, all);
        }
    };
    let n = ranged.len();
    let paths: Vec<Vec<Container>> = ranged.iter().map(|(_, l)| l.path.clone()).collect();
    for (i, (r, leaf)) in ranged.into_iter().enumerate() {
        let shared: Vec<Container> = if i > 0 { paths[i - 1][..common_prefix(&paths[i - 1], &paths[i])].to_vec() } else { Vec::new() };
        gap_raws(cursor, r.start, &shared, &mut all);
        cursor = r.end;
        all.push((r, leaf));
    }
    let _ = n;
    gap_raws(cursor, src.len(), &[], &mut all);
    all
}

/// Detects the heading map (D4): TitleFirst when there is no level-1 heading, or the only one is
/// the first block after any leading Raw blocks (front matter, comments) and is top-level.
fn detect_heading_map(leaves: &[(Range<usize>, Leaf)]) -> HeadingMap {
    let slot = leaves.iter().position(|(_, l)| l.kind != BlockKind::Raw && !l.kind.is_note());
    let h1: Vec<usize> = leaves.iter().enumerate().filter(|(_, (_, l))| l.heading == Some(1)).map(|(i, _)| i).collect();
    match h1.as_slice() {
        [] => HeadingMap::TitleFirst,
        [only] if Some(*only) == slot && leaves[*only].1.path.is_empty() => HeadingMap::TitleFirst,
        _ => HeadingMap::Plain,
    }
}

fn heading_kind(level: u8, map: HeadingMap) -> BlockKind {
    match map {
        HeadingMap::Plain => BlockKind::Heading(level),
        HeadingMap::TitleFirst if level == 1 => BlockKind::Title,
        HeadingMap::TitleFirst => BlockKind::Heading(level - 1),
    }
}

pub fn parse(src: &str) -> Document {
    parse_with(src, None)
}

/// Parses with a persisted heading map. A persisted TitleFirst is ignored when the file now has
/// more than one `#` heading (edited elsewhere), since that cannot be TitleFirst.
pub fn parse_with(src: &str, map: Option<HeadingMap>) -> Document {
    let (text, eol, bom) = prepare(src);
    let text: &str = &text;
    let (mut leaves, next_cid) = P { premises: true, ..P::new(text) }.run(Parser::new_ext(text, options()).into_offset_iter());
    only_references(&mut leaves);
    let mut all = leaves_with_gaps(text, leaves);
    // Tightness by the CommonMark rule, from blank lines between the leaves that matter (pulldown
    // only reveals looseness through paragraph tags, so a list of headings or quotes would
    // always read tight). The editor's `normalize` uses the same rule.
    {
        let paths: Vec<&[Container]> = all.iter().map(|(_, l)| l.path.as_slice()).collect();
        let mut loose: Vec<(usize, Vec<usize>)> = Vec::new();
        for run in super::list_runs(&paths) {
            let d = run.depth;
            let blank = run.blocks.windows(2).any(|w| {
                w[1] == w[0] + 1
                    && super::list_gap(paths[w[0]], paths[w[1]], d).is_some()
                    && text[all[w[0]].0.end..all[w[1]].0.start].matches('\n').count() >= 2
            });
            if blank {
                loose.push((d, run.blocks));
            }
        }
        for (_, l) in all.iter_mut() {
            for c in l.path.iter_mut() {
                if let Container::Item(it) = c {
                    it.tight = true;
                }
            }
        }
        for (d, blocks) in loose {
            for j in blocks {
                if let Some(Container::Item(it)) = all[j].1.path.get_mut(d) {
                    it.tight = false;
                }
            }
        }
    }
    let detected = detect_heading_map(&all);
    let map = match (map, detected) {
        (Some(HeadingMap::TitleFirst), HeadingMap::Plain) | (None, _) => detected,
        (Some(m), _) => m,
    };
    let mut next_id = 1u64;
    let mut next_rev = 1u64;
    let blocks = all
        .into_iter()
        .enumerate()
        .map(|(ord, (range, leaf))| {
            let kind = match leaf.heading {
                Some(level) => heading_kind(level, map),
                None => leaf.kind,
            };
            let inline = if kind == BlockKind::Raw {
                let raw = &text[range.clone()];
                let body = match leaf.prefix_len {
                    Some(p) => {
                        let first_end = raw.find('\n').unwrap_or(raw.len());
                        let first = &raw[p.min(first_end)..first_end];
                        let rest = &raw[first_end..];
                        format!("{first}{}", strip_following_lines(&format!("x{rest}"), &leaf.path).split_at(1).1)
                    }
                    None => strip_following_lines(raw, &leaf.path).trim_start().to_string(),
                };
                Inline::plain(&body)
            } else {
                leaf.inline
            };
            let b = Block {
                id: super::BlockId(next_id),
                kind,
                path: leaf.path,
                inline,
                src: Some(SourceSpan { range, ord: ord as u32 }),
                dirty: false,
                rev: next_rev,
            };
            next_id += 1;
            next_rev += 1;
            b
        })
        .collect();
    Document::from_parts(blocks, Arc::from(text), next_id, next_rev, next_cid, map, eol, bom)
}

/// What only looks like a reference is text: there is no premise with its label, and the app did not make it.
fn only_references(leaves: &mut [Leaf]) {
    use crate::premises::{is_own, reference_label};
    let premise = |l: &Leaf| if let BlockKind::Premise(label) = &l.kind { Some(label.clone()) } else { None };
    let labels: HashSet<Arc<str>> = leaves.iter().filter_map(premise).collect();
    let is_text = |s: &Style| {
        s.atom.as_deref().and_then(reference_label).is_some_and(|l| !labels.contains(l) && !is_own(l))
    };
    for l in leaves {
        if !l.inline.spans().any(|(_, s)| is_text(s)) {
            continue;
        }
        let mut out = Inline::default();
        for (r, s) in l.inline.spans() {
            match &s.atom {
                Some(raw) if is_text(s) => out.push(raw, Style { atom: None, ..s.clone() }),
                _ => out.push(&l.inline.text[r], s.clone()),
            }
        }
        l.inline = out;
    }
}

/// A fragment for inserts and Paste Markdown: blocks with fragment-local container ids (the
/// editor renames them on insert).
pub fn parse_fragment(md: &str) -> Vec<(BlockKind, Vec<Container>, Inline)> {
    let d = parse_with(md, Some(HeadingMap::Plain));
    d.blocks.into_iter().map(|b| (b.kind, b.path, b.inline)).collect()
}

/// Parses `md` (one written paragraph) followed by the document's definitions, so reference
/// links and footnote references resolve as they will in the saved file.
fn reparse_inline(md: &str, defs: &str) -> Option<Inline> {
    let full;
    let text = if defs.is_empty() {
        md
    } else {
        full = format!("{md}\n\n{defs}\n");
        &full
    };
    let (leaves, _) = P::new(text).run(Parser::new_ext(text, options()).into_offset_iter());
    let mut it = leaves.into_iter();
    let first = it.next()?;
    if first.kind != BlockKind::Paragraph || !first.path.is_empty() || it.any(|l| l.kind != BlockKind::Raw && !l.kind.is_note()) {
        return None;
    }
    Some(first.inline)
}

// ------------------------------------------------------------------------------------------------
// Serialize
// ------------------------------------------------------------------------------------------------

fn is_empty_para(b: &Block) -> bool {
    b.kind == BlockKind::Paragraph && b.inline.is_blank()
}

/// The blocks a save writes: empty paragraphs exist only while editing (Markdown cannot store
/// them) unless they are the only leaf of a quote or item (`>` and `-`). When an item's first
/// leaf is dropped, its next leaf opens the item.
pub fn persisted(doc: &Document) -> Vec<Cow<'_, Block>> {
    let bl = &doc.blocks;
    let sole = |i: usize| -> bool {
        let Some(c) = bl[i].path.last() else { return false };
        let id = c.id();
        let has = |j: usize| bl[j].path.iter().any(|x| x.id() == id);
        !(i > 0 && has(i - 1)) && !(i + 1 < bl.len() && has(i + 1))
    };
    let mut out: Vec<Cow<'_, Block>> = Vec::with_capacity(bl.len());
    let mut opened: HashSet<ContainerId> = HashSet::new();
    let mut dropped_checked: HashMap<ContainerId, Option<bool>> = HashMap::new();
    for (i, b) in bl.iter().enumerate() {
        if is_empty_para(b) && !sole(i) {
            if let Some(Container::Item(it)) = b.path.last()
                && it.first
            {
                dropped_checked.insert(it.id, it.checked);
            }
            continue;
        }
        let mut fix: Option<Block> = None;
        let n = b.path.len();
        for (d, c) in b.path.iter().enumerate() {
            if let Container::Item(it) = c {
                if it.first {
                    opened.insert(it.id);
                } else if !opened.contains(&it.id) {
                    let nb = fix.get_or_insert_with(|| {
                        let mut c = b.clone();
                        c.dirty = true;
                        c
                    });
                    if let Container::Item(x) = &mut nb.path[d] {
                        x.first = true;
                        if d + 1 == n && b.kind == BlockKind::Paragraph {
                            x.checked = dropped_checked.get(&it.id).copied().flatten();
                        }
                    }
                    opened.insert(it.id);
                }
            }
        }
        out.push(fix.map(Cow::Owned).unwrap_or(Cow::Borrowed(b)));
    }
    // Dropping empty paragraphs can remove the blank line that made a list loose: tightness is
    // recomputed for what is written.
    if out.len() != bl.len() {
        let views: Vec<super::LeafView> = out
            .iter()
            .map(|b| super::LeafView {
                path: &b.path,
                kind: &b.kind,
                inline: &b.inline,
                src: if b.is_clean() { b.src.as_ref() } else { None },
            })
            .collect();
        let updates = super::list_tightness(&views, &doc.source);
        drop(views);
        for (d, blocks, tight) in updates {
            for j in blocks {
                if matches!(out[j].path.get(d), Some(Container::Item(it)) if it.tight != tight)
                    && let Container::Item(it) = &mut out[j].to_mut().path[d]
                {
                    it.tight = tight;
                }
            }
        }
    }
    out
}

/// Top-level Raw blocks that hold link reference or footnote definitions.
fn definitions_text(doc: &Document) -> String {
    let mut s = String::new();
    for b in &doc.blocks {
        if b.kind == BlockKind::Raw && b.path.is_empty() && b.inline.text.starts_with('[') {
            if !s.is_empty() {
                s.push_str("\n\n");
            }
            s.push_str(&b.inline.text);
        }
    }
    s
}

struct Writer<'d> {
    src: &'d str,
    defs: String,
    /// Those and the footnotes, for text that has marks.
    defs_and_notes: String,
    /// Normalized labels the definitions define; a clean block whose reference link lost its
    /// definition is rewritten (its link is then written inline) instead of copied.
    defined: HashSet<String>,
    map: HeadingMap,
    out: String,
    /// Content pad (columns) of each item as written in this save.
    pads: HashMap<ContainerId, usize>,
    /// Items whose first leaf was copied verbatim (their clean continuations may be too).
    verbatim_items: HashSet<ContainerId>,
    /// Running ordered-list numbers per depth: (parent instances, kind, last number).
    numbering: Vec<Option<(Vec<Container>, ListKind, u64)>>,
}

pub fn serialize(doc: &Document) -> String {
    let blocks = persisted(doc);
    let defs = definitions_text(doc);
    let defined = Parser::new_ext(&defs, options()).reference_definitions().iter().map(|(l, _)| norm_label(l)).collect();
    let mut defs_and_notes = defs.clone();
    for label in doc.blocks.iter().filter(|b| b.kind.is_note()).filter_map(Block::note_label) {
        defs_and_notes.push_str(&format!("\n\n[^{label}]: x"));
    }
    let mut w = Writer {
        src: &doc.source,
        defs,
        defs_and_notes,
        defined,
        map: doc.heading_map,
        out: String::with_capacity(doc.source.len() + 64),
        pads: HashMap::new(),
        verbatim_items: HashSet::new(),
        numbering: Vec::new(),
    };
    let max_ord = doc.last_ord;
    let mut prev: Option<&Block> = None;
    let mut prev_verbatim = false;
    for (i, b) in blocks.iter().enumerate() {
        let b: &Block = b;
        let k = prev.map_or(0, |p| common_prefix(&p.path, &b.path));
        let numbers = w.numbers(b, k);
        let vb = w.is_verbatim(b, k);
        if i == 0 {
            if vb && let Some(s) = &b.src && s.ord == 0 {
                w.out.push_str(&w.src[..s.range.start]);
            }
        } else if let (Some(p), true, true) = (prev, prev_verbatim, vb)
            && let (Some(ps), Some(bs)) = (&p.src, &b.src)
            && bs.ord == ps.ord + 1
        {
            w.out.push_str(&w.src[ps.range.end..bs.range.start]);
        } else if let Some(p) = prev {
            let sep = w.separator(p, b, k);
            w.out.push_str(&sep);
        }
        if vb {
            for c in &b.path[k..] {
                if let Container::Item(it) = c {
                    w.pads.insert(it.id, it.pad as usize);
                    w.verbatim_items.insert(it.id);
                }
            }
            let s = b.src.as_ref().map(|s| s.range.clone()).unwrap_or(0..0);
            w.out.push_str(&w.src[s]);
        } else {
            w.write_block(b, k, &numbers);
        }
        prev = Some(b);
        prev_verbatim = vb;
    }
    if let Some(last) = prev {
        match &last.src {
            Some(s) if prev_verbatim && Some(s.ord) == max_ord => w.out.push_str(&w.src[s.range.end..]),
            _ => w.out.push('\n'),
        }
    }
    let mut out = w.out;
    if doc.eol == Eol::Crlf {
        out = out.replace('\n', "\r\n");
    }
    if doc.bom {
        out.insert(0, '\u{feff}');
    }
    out
}

impl Writer<'_> {
    /// A clean block is copied verbatim when every item it continues was opened by a verbatim
    /// leaf (so the source indentation of its lines is still right) and every item it opens has
    /// a measured source pad (so its own clean continuations can follow).
    fn is_verbatim(&self, b: &Block, k: usize) -> bool {
        if !b.is_clean() {
            return false;
        }
        let lost_definition = b.inline.spans().any(|(_, s)| {
            matches!(s.link.as_deref(), Some(Link { kind: LinkKind::Reference { label, .. }, .. }) if !self.defined.contains(&norm_label(label)))
        });
        if lost_definition {
            return false;
        }
        b.path.iter().enumerate().all(|(d, c)| match c {
            Container::Item(it) if d < k => self.verbatim_items.contains(&it.id),
            Container::Item(it) => it.pad > 0,
            Container::Quote { .. } => true,
        })
    }

    /// Display numbers for the ordered items `b` opens (depth -> number).
    fn numbers(&mut self, b: &Block, k: usize) -> Vec<Option<u64>> {
        let mut out = vec![None; b.path.len()];
        // Close runs this leaf does not continue.
        for d in 0..self.numbering.len() {
            let keep = match (&self.numbering[d], b.path.get(d)) {
                (Some((parent, kind, _)), Some(Container::Item(it))) => {
                    super::same_instances(parent, &b.path[..d]) && it.kind == *kind
                }
                _ => false,
            };
            if !keep {
                self.numbering[d] = None;
            }
        }
        for (d, c) in b.path.iter().enumerate() {
            if let Container::Item(it) = c
                && d >= k
                && it.first
            {
                if self.numbering.len() <= d {
                    self.numbering.resize(d + 1, None);
                }
                let n = match &self.numbering[d] {
                    Some((_, _, last)) => last + 1,
                    None => it.number,
                };
                self.numbering[d] = Some((b.path[..d].to_vec(), it.kind, n));
                out[d] = Some(n);
            }
        }
        out
    }

    fn cont_of(&self, c: &Container) -> String {
        match c {
            Container::Quote { .. } => "> ".to_string(),
            Container::Item(it) => " ".repeat(self.pads.get(&it.id).copied().unwrap_or(it.pad.max(2) as usize)),
        }
    }

    /// Separator between two written blocks when the source between them cannot be reused.
    fn separator(&self, a: &Block, b: &Block, k: usize) -> String {
        let blank = || {
            let shared: String = b.path[..k].iter().map(|c| self.cont_of(c)).collect();
            format!("\n{}\n", shared.trim_end())
        };
        if let (Some(Container::Item(x)), Some(Container::Item(y))) = (a.path.get(k), b.path.get(k))
            && y.first
            && x.kind == y.kind
        {
            return if y.tight { "\n".to_string() } else { blank() };
        }
        if k > 0
            && let Container::Item(z) = &b.path[k - 1]
            && z.tight
            && can_follow_tight(&a.path, &a.kind, &b.path, &b.kind, &b.inline, k)
        {
            return "\n".to_string();
        }
        blank()
    }

    /// The definitions that what `b` says is read back with.
    fn defs_for(&self, b: &Block) -> &str {
        let marks = b.inline.text.contains("[^") || crate::notes::marks_in(&b.inline).next().is_some();
        if marks { &self.defs_and_notes } else { &self.defs }
    }

    fn write_block(&mut self, b: &Block, k: usize, numbers: &[Option<u64>]) {
        let mut first = String::new();
        let mut cont = String::new();
        let mut marker_char = None;
        for (d, c) in b.path.iter().enumerate() {
            if d < k {
                let s = self.cont_of(c);
                first.push_str(&s);
                cont.push_str(&s);
                continue;
            }
            match c {
                Container::Quote { .. } => {
                    first.push_str("> ");
                    cont.push_str("> ");
                }
                Container::Item(it) => {
                    let m = match it.kind {
                        ListKind::Bullet(ch) => {
                            marker_char = Some(ch);
                            format!("{} ", ch as char)
                        }
                        ListKind::Ordered(delim) => format!("{}{} ", numbers[d].unwrap_or(it.number), delim as char),
                    };
                    self.pads.insert(it.id, m.len());
                    first.push_str(&m);
                    cont.push_str(&" ".repeat(m.len()));
                }
            }
        }
        let defs = self.defs_for(b).to_owned();
        let out = &mut self.out;
        match &b.kind {
            BlockKind::Note(label) => {
                let md = inline_markdown(&b.inline, "    ", &defs);
                out.push_str(&format!("[^{label}]:"));
                if !md.is_empty() {
                    out.push(' ');
                    out.push_str(&md);
                }
            }
            BlockKind::Premise(label) => {
                let md = inline_markdown(&b.inline, "", &defs);
                out.push_str(&crate::premises::reference(label));
                if !md.is_empty() {
                    out.push(' ');
                    out.push_str(&md);
                }
            }
            BlockKind::Raw => {
                for (n, line) in b.inline.text.split('\n').enumerate() {
                    if n > 0 {
                        out.push('\n');
                        if line.is_empty() {
                            out.push_str(cont.trim_end());
                        } else {
                            out.push_str(&cont);
                        }
                    } else {
                        out.push_str(&first);
                    }
                    out.push_str(line);
                }
            }
            BlockKind::Rule => {
                out.push_str(&first);
                // `- ---` would be a thematic break, not an item holding one.
                out.push_str(if marker_char == Some(b'-') && k < b.path.len() { "***" } else { "---" });
            }
            BlockKind::Code { info } => {
                let text = &b.inline.text;
                let fence = if info.contains('`') {
                    "~".repeat(longest_run(text, '~').max(2) + 1)
                } else {
                    "`".repeat(longest_run(text, '`').max(2) + 1)
                };
                out.push_str(&first);
                out.push_str(&fence);
                out.push_str(info);
                for line in text.split('\n') {
                    out.push('\n');
                    out.push_str(if line.is_empty() { cont.trim_end() } else { &cont });
                    out.push_str(line);
                }
                out.push('\n');
                out.push_str(&cont);
                out.push_str(&fence);
            }
            BlockKind::Title | BlockKind::Heading(_) => {
                let level = match (b.kind.clone(), self.map) {
                    (BlockKind::Title, _) => 1,
                    (BlockKind::Heading(n), HeadingMap::TitleFirst) => (n as usize + 1).min(6),
                    (BlockKind::Heading(n), HeadingMap::Plain) => (n as usize).clamp(1, 6),
                    _ => 1,
                };
                out.push_str(&first);
                out.push_str(&"#".repeat(level));
                let mut one_line = b.inline.clone();
                one_line.text = one_line.text.replace('\n', " ");
                let mut md = inline_markdown(&one_line, &cont, &defs);
                protect_heading_tail(&mut md);
                if !md.is_empty() {
                    out.push(' ');
                    out.push_str(&md);
                }
            }
            BlockKind::Paragraph => {
                let mut md = inline_markdown(&b.inline, &cont, &defs);
                if b.path.is_empty() && crate::premises::first_label(&md).is_some() {
                    // It begins with a reference and is no premise itself.
                    md.insert(0, '\\');
                }
                let task = match b.path.last() {
                    Some(Container::Item(it)) if it.first && k < b.path.len() => it.checked,
                    _ => None,
                };
                if md.is_empty() && task.is_none() {
                    out.push_str(first.trim_end());
                } else {
                    out.push_str(&first);
                    if let Some(c) = task {
                        out.push_str(if c { "[x] " } else { "[ ] " });
                    }
                    out.push_str(&md);
                }
            }
        }
    }
}

fn protect_heading_tail(md: &mut String) {
    if md.ends_with('#') {
        let run_start = md.trim_end_matches('#').len();
        if run_start == 0 || md[..run_start].ends_with(' ') {
            md.insert(run_start, '\\');
        }
    }
}

fn longest_run(s: &str, ch: char) -> usize {
    let (mut best, mut cur) = (0, 0);
    for c in s.chars() {
        if c == ch {
            cur += 1;
            best = best.max(cur);
        } else {
            cur = 0;
        }
    }
    best
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Markdown,
    Html,
}

/// How much text is escaped: Minimal escapes only what could start a construct in context
/// (`snake_case`, `AT&T`, `5 < 6`, `[@key]` stay readable); Full escapes every special character.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Esc {
    Minimal,
    Full,
}

/// Inline Markdown for one block. Tries, in order, (delimiters, minimal escaping), (delimiters,
/// full escaping), (HTML marks, minimal), (HTML marks, full), and keeps the first whose reparse
/// (with the document's definitions) has the same canonical content.
pub fn inline_markdown(inl: &Inline, cont_prefix: &str, defs: &str) -> String {
    let canon = inl.canonical();
    let want = flat(&canon);
    // Reference links keep their form while their definition resolves; otherwise they are
    // written inline (the second variant).
    let inline_refs = canon.with_inline_links();
    let variants: &[&Inline] = if inline_refs == canon { &[&canon] } else { &[&canon, &inline_refs] };
    let tiers = [(Mode::Markdown, Esc::Minimal), (Mode::Markdown, Esc::Full), (Mode::Html, Esc::Minimal), (Mode::Html, Esc::Full)];
    let mut body = None;
    'search: for v in variants {
        for (mode, esc) in tiers {
            let md = write_inline(v, mode, esc);
            if reparse_inline(&md, defs).is_some_and(|p| flat(&p) == want) {
                body = Some(md);
                break 'search;
            }
        }
    }
    let body = body.unwrap_or_else(|| write_inline(variants[variants.len() - 1], Mode::Html, Esc::Full));
    if cont_prefix.is_empty() { body } else { body.replace('\n', &format!("\n{cont_prefix}")) }
}

/// Which tier `inline_markdown` uses for `inl` (tests and metrics).
pub fn writer_tier(inl: &Inline, defs: &str) -> &'static str {
    let canon = inl.canonical();
    for (mode, esc, name) in [
        (Mode::Markdown, Esc::Minimal, "markdown-minimal"),
        (Mode::Markdown, Esc::Full, "markdown-full"),
        (Mode::Html, Esc::Minimal, "html-minimal"),
        (Mode::Html, Esc::Full, "html-full"),
    ] {
        if reparse_inline(&write_inline(&canon, mode, esc), defs).is_some_and(|p| flat(&p) == flat(&canon)) {
            return name;
        }
    }
    "fallback"
}

/// Whether the writer needs the HTML fallback for `inl` (exposed for tests/metrics).
pub fn needs_html_fallback(inl: &Inline) -> bool {
    writer_tier(inl, "").starts_with("html") || writer_tier(inl, "") == "fallback"
}

#[derive(Clone, PartialEq)]
enum Open {
    Link(Arc<Link>),
    Mark(Marks),
}

const OPEN_ORDER: [Marks; 4] = [Marks::STRIKE, Marks::BOLD, Marks::ITALIC, Marks::UNDERLINE];

fn open_tag(m: Marks, mode: Mode) -> &'static str {
    match (m, mode) {
        (Marks::BOLD, Mode::Markdown) => "**",
        (Marks::ITALIC, Mode::Markdown) => "*",
        (Marks::STRIKE, Mode::Markdown) => "~~",
        (Marks::BOLD, Mode::Html) => "<strong>",
        (Marks::ITALIC, Mode::Html) => "<em>",
        (Marks::STRIKE, Mode::Html) => "<del>",
        _ => "<u>",
    }
}

fn close_tag(m: Marks, mode: Mode) -> &'static str {
    match (m, mode) {
        (Marks::BOLD, Mode::Markdown) => "**",
        (Marks::ITALIC, Mode::Markdown) => "*",
        (Marks::STRIKE, Mode::Markdown) => "~~",
        (Marks::BOLD, Mode::Html) => "</strong>",
        (Marks::ITALIC, Mode::Html) => "</em>",
        (Marks::STRIKE, Mode::Html) => "</del>",
        _ => "</u>",
    }
}

fn entity_like(rest: &[char]) -> bool {
    // `&` followed by `#123;`, `#x1F;` or `name;`
    let mut i = 0;
    if rest.first() == Some(&'#') {
        i = 1;
        if matches!(rest.get(1), Some('x' | 'X')) {
            i = 2;
        }
    }
    let s = i;
    while rest.get(i).is_some_and(|c| c.is_ascii_alphanumeric()) {
        i += 1;
    }
    i > s && rest.get(i) == Some(&';')
}

fn push_dest_char(c: char, rest: &[char], out: &mut String) {
    if c == '&' && entity_like(rest) {
        out.push('\\');
    }
    out.push(c);
}

/// Normalized link label (case-insensitive, whitespace collapsed), as CommonMark matches them.
pub(crate) fn norm_label(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

fn link_close(l: &Link, form: Option<RefForm>, out: &mut String) {
    if let (LinkKind::Reference { label, .. }, Some(form)) = (&l.kind, form) {
        match form {
            RefForm::Full => {
                out.push_str("][");
                out.push_str(label);
                out.push(']');
            }
            RefForm::Collapsed => out.push_str("][]"),
            RefForm::Shortcut => out.push(']'),
        }
        return;
    }
    out.push_str("](");
    let u: Vec<char> = l.url.chars().collect();
    if u.is_empty() || u.iter().any(|&c| matches!(c, ' ' | '<' | '>' | '(' | ')') || c.is_control()) {
        out.push('<');
        for (i, &c) in u.iter().enumerate() {
            if matches!(c, '<' | '>' | '\\') {
                out.push('\\');
            }
            push_dest_char(c, &u[i + 1..], out);
        }
        out.push('>');
    } else {
        for (i, &c) in u.iter().enumerate() {
            if c == '\\' {
                out.push('\\');
            }
            push_dest_char(c, &u[i + 1..], out);
        }
    }
    if !l.title.is_empty() {
        out.push_str(" \"");
        let t: Vec<char> = l.title.chars().collect();
        for (i, &c) in t.iter().enumerate() {
            if matches!(c, '"' | '\\') {
                out.push('\\');
            }
            push_dest_char(c, &t[i + 1..], out);
        }
        out.push('"');
    }
    out.push(')');
}

fn wants(style: &Style, o: &Open) -> bool {
    match o {
        Open::Link(l) => style.link.as_ref() == Some(l),
        Open::Mark(m) => style.marks.contains(*m),
    }
}

fn write_inline(inl: &Inline, mode: Mode, esc: Esc) -> String {
    let runs: Vec<(Range<usize>, &Style)> = inl.spans().collect();
    let n = runs.len();
    // extent[i] for an Open: the index one past the last consecutive run that still wants it.
    let extent = |i: usize, o: &Open| -> usize {
        let mut j = i;
        while j < n && wants(runs[j].1, o) {
            j += 1;
        }
        j
    };
    let mut out = String::new();
    let mut stack: Vec<Open> = Vec::new();
    let mut forms: Vec<Option<RefForm>> = Vec::new(); // parallel to Link entries in `stack`
    let mut line_start = true;
    // After a bracketed atom: whether it began its line.
    let mut after_bracket = None;
    let mut i = 0;
    while i < n {
        let (range, style) = (runs[i].0.clone(), runs[i].1);
        // Close what this run does not want (and everything opened after it).
        if let Some(p) = stack.iter().position(|o| !wants(style, o)) {
            while stack.len() > p {
                match stack.pop() {
                    Some(Open::Mark(m)) => out.push_str(close_tag(m, mode)),
                    Some(Open::Link(l)) => link_close(&l, forms.pop().flatten(), &mut out),
                    None => {}
                }
            }
        }
        // Autolink shortcut: `<url>` when the whole link is one plain run equal to its url.
        if let Some(l) = &style.link
            && !stack.iter().any(|o| matches!(o, Open::Link(_)))
            && matches!(l.kind, LinkKind::Autolink | LinkKind::Email)
            && style.marks.is_empty()
            && style.atom.is_none()
            && extent(i, &Open::Link(l.clone())) == i + 1
        {
            let shown = if l.kind == LinkKind::Email { l.url.strip_prefix("mailto:").unwrap_or(&l.url) } else { &l.url };
            if inl.text[range.clone()] == *shown && !shown.chars().any(|c| c.is_whitespace() || c == '<' || c == '>') {
                out.push('<');
                out.push_str(shown);
                out.push('>');
                line_start = false;
                i += 1;
                continue;
            }
        }
        // Open what it wants, longest-lasting first so nesting needs the fewest re-opens.
        let mut to_open: Vec<Open> = Vec::new();
        if let Some(l) = &style.link
            && !stack.iter().any(|o| matches!(o, Open::Link(x) if x == l))
        {
            to_open.push(Open::Link(l.clone()));
        }
        for m in OPEN_ORDER {
            if style.marks.contains(m) && !stack.contains(&Open::Mark(m)) {
                to_open.push(Open::Mark(m));
            }
        }
        to_open.sort_by_key(|o| std::cmp::Reverse(extent(i, o)));
        for o in to_open {
            match &o {
                Open::Mark(m) => out.push_str(open_tag(*m, mode)),
                Open::Link(l) => {
                    escape_bang_before_bracket(&mut out);
                    out.push('[');
                    // Collapsed and shortcut references only resolve while the text is the label.
                    let form = match &l.kind {
                        LinkKind::Reference { label, form } => {
                            let end = extent(i, &o);
                            let text: String = runs[i..end].iter().map(|(r, _)| &inl.text[r.clone()]).collect();
                            Some(if *form != RefForm::Full && norm_label(&text) != norm_label(label) { RefForm::Full } else { *form })
                        }
                        _ => None,
                    };
                    forms.push(form);
                }
            }
            stack.push(o);
        }
        let text = &inl.text[range];
        let next_after = runs.get(i + 1).and_then(|(r, s)| if s.atom.is_some() { Some('x') } else { inl.text[r.clone()].chars().next() });
        if let Some(raw) = &style.atom {
            if raw.starts_with('[') {
                escape_bang_before_bracket(&mut out);
            } else if raw.starts_with('(') && out.ends_with(']') {
                // `[@key](@label)` would be a link.
                out.push('\\');
            }
            out.push_str(raw);
            after_bracket = raw.ends_with(']').then_some(line_start);
            line_start = false;
            i += 1;
            continue;
        }
        // `[^1](x)` would be a link, and `[^1]: x` at the start of a line a definition.
        if let Some(began) = after_bracket.take()
            && (text.starts_with('(') || (began && text.starts_with(':')))
            && out.ends_with(']')
            && !style.marks.contains(Marks::CODE)
        {
            out.push('\\');
        }
        if style.marks.contains(Marks::CODE) {
            for (k, part) in text.split('\n').enumerate() {
                if k > 0 {
                    out.push_str("\\\n");
                    line_start = true;
                }
                if !part.is_empty() {
                    write_code_span(part, &mut out);
                    line_start = false;
                }
            }
        } else {
            let parts: Vec<&str> = text.split('\n').collect();
            let last = parts.len() - 1;
            for (k, part) in parts.into_iter().enumerate() {
                if k > 0 {
                    out.push_str("\\\n");
                    line_start = true;
                }
                escape_text(part, if k == last { next_after } else { None }, &mut line_start, esc, &mut out);
            }
        }
        i += 1;
    }
    while let Some(o) = stack.pop() {
        match o {
            Open::Mark(m) => out.push_str(close_tag(m, mode)),
            Open::Link(l) => link_close(&l, forms.pop().flatten(), &mut out),
        }
    }
    encode_trailing_spaces(&out)
}

/// Text `!` directly before a link's `[` would turn the link into an image: escape it, unless
/// it is already escaped (preceded by an odd number of backslashes).
fn escape_bang_before_bracket(out: &mut String) {
    if !out.ends_with('!') {
        return;
    }
    let before = &out[..out.len() - 1];
    let slashes = before.len() - before.trim_end_matches('\\').len();
    if slashes % 2 == 0 {
        out.insert(out.len() - 1, '\\');
    }
}

fn write_code_span(content: &str, out: &mut String) {
    let ticks = longest_run(content, '`') + 1;
    let fence = "`".repeat(ticks);
    let all_spaces = content.chars().all(|c| c == ' ');
    let pad = content.starts_with('`') || content.ends_with('`') || (!all_spaces && content.starts_with(' ') && content.ends_with(' '));
    out.push_str(&fence);
    if pad {
        out.push(' ');
    }
    out.push_str(content);
    if pad {
        out.push(' ');
    }
    out.push_str(&fence);
}

/// Escapes one line of text. Line-start rules apply in both modes; mid-line, Minimal escapes a
/// character only where it could open a construct given its neighbours.
fn escape_text(s: &str, next_after: Option<char>, line_start: &mut bool, esc: Esc, out: &mut String) {
    let chars: Vec<char> = s.chars().collect();
    let ws = |c: Option<char>| c.is_none_or(char::is_whitespace);
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied().or(next_after);
        if *line_start {
            let before = out.len();
            let rest_of_line = &chars[i..];
            let only = |ch: char| rest_of_line.iter().all(|&x| x == ch || x == ' ') && rest_of_line.iter().filter(|&&x| x == ch).count() >= 1;
            match c {
                ' ' => {
                    out.push_str("&#32;");
                    i += 1;
                    continue;
                }
                '\t' => {
                    out.push_str("&#9;");
                    i += 1;
                    continue;
                }
                '#' => {
                    let run = rest_of_line.iter().take_while(|&&x| x == '#').count();
                    if run <= 6 && matches!(rest_of_line.get(run), None | Some(' ' | '\t')) {
                        out.push('\\');
                    }
                }
                '>' | '|' => out.push('\\'),
                '-' | '+' | '*' => {
                    let thematic = rest_of_line.iter().all(|&x| x == c || x == ' ' || x == '\t')
                        && rest_of_line.iter().filter(|&&x| x == c).count() >= 3;
                    if matches!(next, None | Some(' ' | '\t')) || thematic || (c == '-' && only('-')) {
                        out.push('\\');
                    }
                }
                '=' if only('=') => out.push('\\'),
                '_' => {
                    let thematic = rest_of_line.iter().all(|&x| x == '_' || x == ' ' || x == '\t')
                        && rest_of_line.iter().filter(|&&x| x == '_').count() >= 3;
                    if thematic {
                        out.push('\\');
                    }
                }
                '[' => {
                    // `[ ] ` would become a task box in a list item; `[x]:` a definition.
                    let task = matches!(rest_of_line.get(1), Some(' ' | 'x' | 'X')) && rest_of_line.get(2) == Some(&']');
                    let close = rest_of_line.iter().position(|&x| x == ']');
                    let def = close.is_some_and(|p| rest_of_line.get(p + 1) == Some(&':'));
                    if task || def {
                        out.push('\\');
                        out.push('[');
                        *line_start = false;
                        i += 1;
                        continue;
                    }
                }
                d if d.is_ascii_digit() => {
                    let mut j = i;
                    while j < chars.len() && chars[j].is_ascii_digit() {
                        out.push(chars[j]);
                        j += 1;
                    }
                    if j < chars.len() && (chars[j] == '.' || chars[j] == ')') && j - i <= 9 {
                        let after = chars.get(j + 1).copied().or(if j + 1 == chars.len() { next_after } else { None });
                        if matches!(after, None | Some(' ' | '\t')) || esc == Esc::Full {
                            out.push('\\');
                        }
                        out.push(chars[j]);
                        j += 1;
                    }
                    *line_start = false;
                    i = j;
                    continue;
                }
                _ => {}
            }
            *line_start = false;
            // Escaped by a line-start rule, or a character with no mid-line meaning: done.
            if out.len() > before || matches!(c, '#' | '>' | '|' | '-' | '+' | '=') {
                out.push(c);
                i += 1;
                continue;
            }
        }
        let prev = out.chars().next_back();
        match esc {
            Esc::Full => match c {
                '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '~' => {
                    out.push('\\');
                    out.push(c);
                }
                '&' if entity_like(&chars[i + 1..]) || chars.get(i + 1).is_none() => {
                    out.push('\\');
                    out.push(c);
                }
                '\r' => out.push_str("&#13;"),
                ATOM_CHAR => out.push_str("&#xFFFC;"),
                _ => out.push(c),
            },
            Esc::Minimal => {
                let escape = match c {
                    '\\' => next.is_none_or(|n| n.is_ascii_punctuation()),
                    '`' => true,
                    '*' | '~' => !(ws(prev) && ws(next)),
                    '_' => {
                        let alnum = |x: Option<char>| x.is_some_and(char::is_alphanumeric);
                        !((alnum(prev) && alnum(next)) || (ws(prev) && ws(next)))
                    }
                    '[' => next == Some('^'),
                    ']' => matches!(next, Some('(' | '[')),
                    '<' => next.is_some_and(|n| n.is_ascii_alphabetic() || matches!(n, '/' | '!' | '?')),
                    '&' => entity_like(&chars[i + 1..]),
                    _ => false,
                };
                match c {
                    '\r' => out.push_str("&#13;"),
                    ATOM_CHAR => out.push_str("&#xFFFC;"),
                    _ => {
                        if escape {
                            out.push('\\');
                        }
                        out.push(c);
                    }
                }
            }
        }
        i += 1;
    }
}

/// Spaces and tabs at the end of a line are dropped by Markdown; write them as entities.
fn encode_trailing_spaces(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for (k, line) in s.split('\n').enumerate() {
        if k > 0 {
            out.push('\n');
        }
        let (body, bs) = match line.strip_suffix('\\') {
            Some(b) if !b.ends_with('\\') || b.ends_with("\\\\") => (b, "\\"),
            _ => (line, ""),
        };
        let trimmed = body.trim_end_matches([' ', '\t']);
        out.push_str(trimmed);
        for c in body[trimmed.len()..].chars() {
            out.push_str(if c == ' ' { "&#32;" } else { "&#9;" });
        }
        out.push_str(bs);
    }
    out
}

// ------------------------------------------------------------------------------------------------
// Structural comparison (G3, G6)
// ------------------------------------------------------------------------------------------------

/// One block of the structural skeleton: kind, container path with ids renamed by first
/// appearance, list facts that change rendering (marker kind, first, task state, tightness), and
/// canonical content (exact text for Code and Raw).
#[derive(Debug, PartialEq)]
pub struct Skel {
    pub kind: BlockKind,
    pub path: Vec<(char, u32, Option<(ListKind, bool, Option<bool>, bool)>)>,
    pub inline: Inline,
}

pub fn skeleton<'a>(blocks: impl IntoIterator<Item = &'a Block>) -> Vec<Skel> {
    let mut names: HashMap<ContainerId, u32> = HashMap::new();
    blocks
        .into_iter()
        .map(|b| {
            let path = b
                .path
                .iter()
                .map(|c| {
                    let k = names.len() as u32;
                    let id = *names.entry(c.id()).or_insert(k);
                    match c {
                        Container::Quote { .. } => ('q', id, None),
                        Container::Item(it) => ('i', id, Some((it.kind, it.first, it.checked, it.tight))),
                    }
                })
                .collect();
            let inline = match b.kind {
                BlockKind::Code { .. } | BlockKind::Raw => b.inline.clone(),
                _ => flat(&b.inline),
            };
            Skel { kind: b.kind.clone(), path, inline }
        })
        .collect()
}

/// G6: the saved text reopens as the model (what `persisted` writes).
pub fn verify(doc: &Document, saved: &str) -> Result<(), String> {
    let back = parse_with(saved, Some(doc.heading_map));
    let model = persisted(doc);
    let a = skeleton(model.iter().map(|b| &**b));
    // An empty file reopens as the one empty paragraph every document has.
    let b = if model.is_empty() && back.blocks.len() == 1 && is_empty_para(&back.blocks[0]) {
        Vec::new()
    } else {
        skeleton(back.blocks.iter())
    };
    if a == b {
        return Ok(());
    }
    let first = a.iter().zip(&b).position(|(x, y)| x != y).unwrap_or(a.len().min(b.len()));
    Err(format!(
        "saved text does not reopen as the model (block {first}; {} vs {} blocks)\nmodel:  {:?}\nreopen: {:?}",
        a.len(),
        b.len(),
        a.get(first),
        b.get(first)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "# The Title\n\n## A heading\n\nA paragraph with **bold** and *italic* text,\nwrapped by hand.\n\n- one\n- two\n  - nested\n- [ ] task\n\n> A quote\n> continues here.\n\n[ref]: https://example.com\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n<div>raw html</div>\n\nFinal paragraph with a footnote[^1] and ![img](x.png).\n\n[^1]: The note.\n";

    #[test]
    fn untouched_document_round_trips_byte_for_byte() {
        let d = parse(SAMPLE);
        d.debug_check();
        assert_eq!(serialize(&d), SAMPLE);
        let kinds: Vec<_> = d.blocks.iter().map(|b| (b.kind.clone(), b.path.len())).collect();
        assert!(kinds.contains(&(BlockKind::Title, 0)));
        assert!(kinds.contains(&(BlockKind::Heading(1), 0)));
        assert!(d.blocks.iter().any(|b| b.kind == BlockKind::Raw && b.text().starts_with("| a |")));
        assert!(d.blocks.iter().any(|b| b.kind == BlockKind::Raw && b.text().starts_with("[ref]:")));
        assert!(d.blocks.iter().any(|b| b.kind == BlockKind::Raw && b.text().starts_with("<div>")));
        assert!(d.blocks.iter().any(|b| b.kind == BlockKind::Note("1".into()) && b.text() == "The note."));
    }

    #[test]
    fn crlf_and_bom_round_trip() {
        let s = "\u{feff}# T\r\n\r\nPara *x*\r\nline two\r\n\r\n- a\r\n- b\r\n";
        let d = parse(s);
        assert_eq!(serialize(&d), s);
        assert_eq!((d.eol, d.bom), (Eol::Crlf, true));
        assert_eq!(d.blocks[0].kind, BlockKind::Title, "the BOM is not part of the first block");
        // An edited block and the separators around it are written with CRLF too.
        let mut d = d;
        d.blocks[1].inline.replace(0..4, &Inline::plain("Text"));
        d.blocks[1].dirty = true;
        let out = serialize(&d);
        assert!(out.starts_with('\u{feff}'));
        assert!(!out.replace("\r\n", "").contains('\n'), "every line ending is CRLF: {out:?}");
        assert!(out.contains("Text *x* line two\r\n\r\n- a"));
    }

    #[test]
    fn editing_one_block_rewrites_only_that_block() {
        let mut d = parse(SAMPLE);
        let ix = d.blocks.iter().position(|b| b.text().starts_with("A paragraph")).unwrap();
        let mut b = d.blocks[ix].clone();
        b.inline.replace(0..1, &Inline::plain("The"));
        b.dirty = true;
        d.blocks[ix] = b;
        let out = serialize(&d);
        assert!(out.contains("The paragraph with **bold** and *italic* text, wrapped by hand.\n\n- one"));
        // Everything else is byte-identical.
        let before = SAMPLE.replace("A paragraph with **bold** and *italic* text,\nwrapped by hand.", "");
        let after = out.replace("The paragraph with **bold** and *italic* text, wrapped by hand.", "");
        assert_eq!(before, after);
    }

    #[test]
    fn lists_quotes_and_tasks_parse_into_paths() {
        let d = parse("- a\n  - b\n- [x] c\n\n> q\n");
        d.debug_check();
        let p: Vec<_> = d.blocks.iter().map(|b| (b.text().to_string(), b.path.clone())).collect();
        assert_eq!(p[0].0, "a");
        assert!(matches!(&p[1].1[..], [Container::Item(x), Container::Item(y)] if !x.first && y.first));
        assert!(matches!(&p[2].1[..], [Container::Item(x)] if x.checked == Some(true)));
        assert!(matches!(&p[3].1[..], [Container::Quote { .. }]));
        assert_ne!(p[0].1[0].id(), p[2].1[0].id(), "each item has its own identity");
    }

    #[test]
    fn underline_and_html_marks_parse_as_marks() {
        let d = parse("a <u>under</u> <strong>b</strong> <span>x</span>\n");
        let i = &d.blocks[0].inline;
        assert!(i.all_have(2..7, Marks::UNDERLINE));
        assert!(i.spans().any(|(_, s)| s.atom.as_deref() == Some("<span>")));
    }

    #[test]
    fn dirty_blocks_rewrite_canonically_and_reparse() {
        let mut d = parse("Hello\n");
        let mut i = Inline::default();
        i.push("bold ", Style::marks(Marks::BOLD));
        i.push("both", Style::marks(Marks::BOLD.with(Marks::ITALIC, true)));
        i.push(" under", Style::marks(Marks::UNDERLINE));
        i.push(" code`x", Style::marks(Marks::CODE));
        i.push(" *star* #hash", Style::plain());
        d.blocks[0].inline = i.clone();
        d.blocks[0].dirty = true;
        let out = serialize(&d);
        let back = parse(&out);
        assert!(back.blocks[0].same_content(&d.blocks[0]), "{out}\n{:?}", back.blocks[0].inline);
    }

    fn rewrite_all(src: &str) -> String {
        let mut d = parse(src);
        for b in &mut d.blocks {
            b.dirty = true;
        }
        serialize(&d)
    }

    #[test]
    fn minimal_escaping_keeps_ordinary_text_readable() {
        for (src, want) in [
            ("snake_case and AT&T and 5 < 6 ~ 7 * 8\n", "snake_case and AT&T and 5 < 6 ~ 7 * 8\n"),
            ("See https://x.example/a_b_c now\n", "See https://x.example/a_b_c now\n"),
            ("As Seneca wrote [@seneca-letters-13], time is short.\n", "As Seneca wrote [@seneca-letters-13], time is short.\n"),
            ("Two [see @a, p. 3; -@b] cites\n", "Two [see @a, p. 3; -@b] cites\n"),
            ("Literal \\*stars\\* stay\n", "Literal \\*stars\\* stay\n"),
            ("&amp;copy; is not ©\n", "\\&copy; is not ©\n"),
        ] {
            assert_eq!(rewrite_all(src), want, "rewriting {src:?}");
        }
        let d = parse("As Seneca wrote [@seneca-letters-13], time is short.\n");
        assert!(d.blocks[0].inline.spans().any(|(_, s)| s.atom.as_deref() == Some("[@seneca-letters-13]")));
        let d = parse("Escaped \\[@not-a-cite\\] stays text\n");
        assert!(d.blocks[0].inline.spans().all(|(_, s)| s.atom.is_none()), "escaped brackets are not a citation");
    }

    #[test]
    fn reference_links_and_linked_images_keep_their_form() {
        let src = "**Note** see [the docs][1] and [Foo] and [Bar][] and [![b](b.svg)](https://ci.example.com) and <me@example.com>\n\n[1]: https://docs.example\n[foo]: https://foo.example\n[bar]: https://bar.example\n";
        let out = rewrite_all(src);
        assert_eq!(out, src, "rewritten canonically, every link keeps its form");
        let d = parse(src);
        let linked_atom = d.blocks[0].inline.spans().find(|(_, s)| s.atom.is_some()).map(|(_, s)| s.link.clone());
        assert!(linked_atom.flatten().is_some_and(|l| l.url == "https://ci.example.com"));
    }

    #[test]
    fn multi_line_atoms_and_raw_blocks_in_quotes_keep_one_prefix() {
        let src = "> See ![a long\n> alt text](x.png) and <span\n> class=\"k\">x</span> here.\n\n> <div>\n> raw\n> </div>\n";
        let out = rewrite_all(src);
        let back = parse(&out);
        let d = parse(src);
        assert_eq!(skeleton(d.blocks.iter()), skeleton(back.blocks.iter()), "{out}");
        assert!(!out.contains("> >"), "no doubled prefix: {out}");
    }

    #[test]
    fn code_fences_and_link_destinations() {
        let src = "~~~ js`x\ncode\n~~~\n\n[t](https://u.example/?a=1&amp;copy=2 \"Tom &amp;amp; Jerry\")\n";
        let d = parse(src);
        let out = rewrite_all(src);
        let back = parse(&out);
        assert_eq!(skeleton(d.blocks.iter()), skeleton(back.blocks.iter()), "{out}");
    }

    #[test]
    fn heading_map_detection_skips_front_matter_and_respects_persisted_plain() {
        let d = parse("---\ntitle: x\n---\n\n# My Essay\n\n## Part\n");
        assert_eq!(d.heading_map, HeadingMap::TitleFirst);
        assert_eq!(d.blocks[1].kind, BlockKind::Title);
        assert_eq!(d.blocks[2].kind, BlockKind::Heading(1));
        let d = parse("# A\n\n# B\n");
        assert_eq!(d.heading_map, HeadingMap::Plain);
        assert_eq!(d.blocks[0].kind, BlockKind::Heading(1));
        let d = parse_with("# Only\n\n## Sub\n", Some(HeadingMap::Plain));
        assert_eq!((d.blocks[0].kind.clone(), d.blocks[1].kind.clone()), (BlockKind::Heading(1), BlockKind::Heading(2)));
        let d = parse_with("# A\n\n# B\n", Some(HeadingMap::TitleFirst));
        assert_eq!(d.heading_map, HeadingMap::Plain, "a file that cannot be TitleFirst opens Plain");
    }
}
