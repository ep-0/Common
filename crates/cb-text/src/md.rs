//! Markdown helpers used by core and the editor (§4.2): outline, paragraphs, citation keys, entry links, counts,
//! markup stripping and list auto-continue.
//!
//! Markdown is parsed with pulldown-cmark (CommonMark plus tables, footnotes, strikethrough and task lists). YAML
//! front matter is recognized here with strict rules (see [`front_matter_len`]), so an essay that opens with a `---`
//! rule keeps its text. Paragraph ranges are plain blank-line bounded blocks, so they are cheap enough for the
//! editor to compute around the caret.

use std::ops::Range;

use cb_types::EntryId;
use pulldown_cmark::{Event, LinkType, Options, Parser, Tag, TagEnd};
use uuid::Uuid;

use crate::premises;

/// Reading speed used for [`Counts::reading_minutes`] (words per minute; silent reading of non-fiction).
const READING_WPM: u32 = 238;

/// One ATX or setext heading of a document.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Heading {
    /// 1 to 6.
    pub level: u8,
    /// Heading text without its markers.
    pub text: String,
    /// Byte offset of the heading's line in the document.
    pub offset: usize,
}

fn options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
}

/// The document after its front matter, as events with byte ranges in `text`.
pub(crate) fn parser(text: &str) -> impl Iterator<Item = (Event<'_>, Range<usize>)> {
    let skip = front_matter_len(text);
    Parser::new_ext(&text[skip..], options())
        .into_offset_iter()
        .map(move |(event, range)| (event, range.start + skip..range.end + skip))
}

/// A YAML mapping line: `key:` followed by whitespace or the end of the line.
fn is_yaml_key_line(line: &str) -> bool {
    let mut chars = line.char_indices();
    if !chars
        .next()
        .is_some_and(|(_, c)| c.is_ascii_alphabetic() || c == '_')
    {
        return false;
    }
    for (i, c) in chars {
        if c == ':' {
            let after = &line[i + 1..];
            return after.is_empty() || after.starts_with(char::is_whitespace);
        }
        if !(c.is_ascii_alphanumeric() || c == '_' || c == '-') {
            return false;
        }
    }
    false
}

/// The byte length of the document's YAML front matter, closing line included (0 when there is none).
///
/// pulldown-cmark's own detection takes any `---` line followed by text as front matter, so an essay that opens
/// with a rule would silently lose its first section. Here front matter needs all of: a first line that is exactly
/// `---`; a first content line `key:` (`[A-Za-z_][A-Za-z0-9_-]*:` then whitespace or the end of the line); no blank
/// line; every other line a `key:` line, an indented line, a `- ` list item or a `#` comment; and a closing `---` or
/// `...` line. Trailing spaces on the delimiter lines are allowed.
fn front_matter_len(text: &str) -> usize {
    if !text.starts_with("---") {
        return 0;
    }
    let mut all = lines(text);
    let Some(open) = all.next() else {
        return 0;
    };
    if text[open.start..open.content_end].trim_end_matches([' ', '\t']) != "---" {
        return 0;
    }
    for (n, line) in all.enumerate() {
        let s = &text[line.start..line.content_end];
        let delimiter = s.trim_end_matches([' ', '\t']);
        if n > 0 && (delimiter == "---" || delimiter == "...") {
            return line.next.min(text.len());
        }
        let yaml = is_yaml_key_line(s)
            || (n > 0
                && ((s.starts_with([' ', '\t']) && !is_blank(s))
                    || s.starts_with('#')
                    || s == "-"
                    || s.starts_with("- ")));
        if !yaml {
            return 0;
        }
    }
    0
}

/// Start of the line containing byte `offset`.
fn line_start(text: &str, offset: usize) -> usize {
    text[..offset].rfind('\n').map_or(0, |i| i + 1)
}

/// The document outline, in document order: top-level headings (headings inside block quotes, lists or footnotes
/// are quoted material, not part of the outline). Inline markup is removed from the text.
#[must_use]
pub fn outline(text: &str) -> Vec<Heading> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut current: Option<Heading> = None;
    let mut in_image = 0usize;
    for (event, range) in parser(text) {
        match event {
            Event::Start(
                Tag::BlockQuote(_) | Tag::List(_) | Tag::Item | Tag::FootnoteDefinition(_),
            ) => depth += 1,
            Event::End(
                TagEnd::BlockQuote(_) | TagEnd::List(_) | TagEnd::Item | TagEnd::FootnoteDefinition,
            ) => {
                depth = depth.saturating_sub(1);
            }
            Event::Start(Tag::Heading { level, .. }) if depth == 0 => {
                current = Some(Heading {
                    level: level as u8,
                    text: String::new(),
                    offset: line_start(text, range.start),
                });
            }
            Event::End(TagEnd::Heading(_)) => {
                if let Some(mut h) = current.take() {
                    h.text = h.text.split_whitespace().collect::<Vec<_>>().join(" ");
                    out.push(h);
                }
            }
            Event::Start(Tag::Image { .. }) => in_image += 1,
            Event::End(TagEnd::Image) => in_image = in_image.saturating_sub(1),
            Event::Text(t) | Event::Code(t) if in_image == 0 => {
                if let Some(h) = current.as_mut() {
                    h.text.push_str(&t);
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if let Some(h) = current.as_mut() {
                    h.text.push(' ');
                }
            }
            _ => {}
        }
    }
    out
}

/// One line of `text`: `start..content_end` is the line without its terminator (`\n` or `\r\n`); `next` is where
/// the following line starts.
#[derive(Clone, Copy, Debug)]
struct Line {
    start: usize,
    content_end: usize,
    next: usize,
}

fn lines(text: &str) -> impl Iterator<Item = Line> + '_ {
    let mut pos = 0;
    std::iter::from_fn(move || {
        if pos > text.len() || (pos == text.len() && pos != 0 && text.ends_with('\n')) {
            return None;
        }
        let start = pos;
        let (content_end, next) = match text[start..].find('\n') {
            Some(i) => {
                let nl = start + i;
                let ce = if nl > start && text.as_bytes()[nl - 1] == b'\r' {
                    nl - 1
                } else {
                    nl
                };
                (ce, nl + 1)
            }
            None => (text.len(), text.len() + 1),
        };
        pos = next;
        Some(Line {
            start,
            content_end,
            next,
        })
    })
}

fn is_blank(s: &str) -> bool {
    s.chars().all(char::is_whitespace)
}

/// Floors `offset` to a `char` boundary of `text`, clamped to its length.
fn floor_boundary(text: &str, offset: usize) -> usize {
    let mut o = offset.min(text.len());
    while !text.is_char_boundary(o) {
        o -= 1;
    }
    o
}

/// Byte range of the paragraph (blank-line bounded block) containing `offset`.
///
/// The range starts at the first line's start and ends at the last line's end, without the line break. On a blank
/// line the result is the empty range at `offset` (floored to a `char` boundary and clamped to the text).
#[must_use]
pub fn paragraph_at(text: &str, offset: usize) -> Range<usize> {
    let offset = floor_boundary(text, offset);
    let line_of = |at: usize| -> Line {
        let start = line_start(text, at);
        let nl = text[at..].find('\n').map(|i| at + i);
        let (content_end, next) = match nl {
            Some(nl) => {
                let ce = if nl > start && text.as_bytes()[nl - 1] == b'\r' {
                    nl - 1
                } else {
                    nl
                };
                (ce, nl + 1)
            }
            None => (text.len(), text.len() + 1),
        };
        Line {
            start,
            content_end,
            next,
        }
    };
    let here = line_of(offset);
    if is_blank(&text[here.start..here.content_end]) {
        return offset..offset;
    }
    let mut start = here.start;
    while start > 0 {
        let prev = line_of(start - 1);
        if is_blank(&text[prev.start..prev.content_end]) {
            break;
        }
        start = prev.start;
    }
    let mut end_line = here;
    while end_line.next <= text.len() {
        let next = line_of(end_line.next);
        if next.start >= text.len() && next.start == next.content_end {
            break;
        }
        if is_blank(&text[next.start..next.content_end]) {
            break;
        }
        end_line = next;
    }
    start..end_line.content_end
}

/// Byte ranges of every paragraph (blank-line bounded block), in document order. Each range is what
/// [`paragraph_at`] returns for any offset inside it.
#[must_use]
pub fn paragraphs(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut current: Option<Range<usize>> = None;
    for line in lines(text) {
        if is_blank(&text[line.start..line.content_end]) {
            if let Some(r) = current.take() {
                out.push(r);
            }
        } else {
            match current.as_mut() {
                Some(r) => r.end = line.content_end,
                None => current = Some(line.start..line.content_end),
            }
        }
    }
    if let Some(r) = current {
        out.push(r);
    }
    out
}

/// Byte ranges where Markdown syntax is not prose: front matter, code spans and blocks, and raw HTML. Sorted and
/// disjoint, for [`inside`].
fn literal_ranges(text: &str) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    let front = front_matter_len(text);
    if front > 0 {
        out.push(0..front);
    }
    for (event, range) in parser(text) {
        match event {
            Event::Start(Tag::CodeBlock(_) | Tag::HtmlBlock)
            | Event::Code(_)
            | Event::Html(_)
            | Event::InlineHtml(_) => out.push(range),
            _ => {}
        }
    }
    merge_ranges(out)
}

/// Sorts ranges and merges overlapping ones (raw HTML lines lie inside their HTML block).
fn merge_ranges(mut ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    ranges.sort_by_key(|r| (r.start, r.end));
    let mut out: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for r in ranges {
        match out.last_mut() {
            Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
            _ => out.push(r),
        }
    }
    out
}

/// Whether `at` lies in one of `ranges` (sorted and disjoint): a binary search, so scanning a document stays
/// O(n log n) however many code spans it has.
fn inside(ranges: &[Range<usize>], at: usize) -> bool {
    let i = ranges.partition_point(|r| r.end <= at);
    ranges.get(i).is_some_and(|r| r.start <= at)
}

/// Characters a Pandoc citation key may contain after its first character (internal punctuation only).
fn is_key_punct(c: char) -> bool {
    matches!(
        c,
        ':' | '.' | '#' | '$' | '%' | '&' | '-' | '+' | '?' | '<' | '>' | '~' | '/'
    )
}

/// The key of one citation item ("see @doe99, p. 33", "-@smith04"), if it has one.
fn item_key(item: &str) -> Option<String> {
    let mut prev: Option<char> = None;
    for (i, c) in item.char_indices() {
        if c == '@' && prev.is_none_or(|p| p.is_whitespace() || p == '-') {
            let rest = &item[i + 1..];
            if let Some(braced) = rest.strip_prefix('{') {
                let close = braced.find('}')?;
                let key = &braced[..close];
                if !key.trim().is_empty() && !key.contains('\n') {
                    return Some(key.to_owned());
                }
                return None;
            }
            let mut chars = rest.char_indices();
            let (_, first) = chars.next()?;
            if !(first.is_alphanumeric() || first == '_') {
                prev = Some(c);
                continue;
            }
            let mut end = first.len_utf8();
            for (j, d) in chars {
                if d.is_alphanumeric() || d == '_' || is_key_punct(d) {
                    end = j + d.len_utf8();
                } else {
                    break;
                }
            }
            let key = rest[..end].trim_end_matches(is_key_punct);
            return Some(key.to_owned());
        }
        prev = Some(c);
    }
    None
}

/// Every bracketed Pandoc citation: its byte range and keys.
fn citations(text: &str) -> Vec<(Range<usize>, Vec<String>)> {
    if !text.contains("[") || !text.contains('@') {
        return Vec::new();
    }
    let literal = literal_ranges(text);
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(rel) = text[i..].find('[') {
        let open = i + rel;
        i = open + 1;
        // Escaped bracket, image, or code.
        let backslashes = bytes[..open]
            .iter()
            .rev()
            .take_while(|&&b| b == b'\\')
            .count();
        if backslashes % 2 == 1 || (open > 0 && bytes[open - 1] == b'!') || inside(&literal, open) {
            continue;
        }
        // The closing bracket, without crossing another `[` or a blank line.
        let mut close = None;
        let mut j = open + 1;
        while j < bytes.len() {
            match bytes[j] {
                b'[' => break,
                b']' => {
                    close = Some(j);
                    break;
                }
                b'\n' => {
                    let rest = &text[j + 1..];
                    let line_end = rest.find('\n').unwrap_or(rest.len());
                    if is_blank(&rest[..line_end]) {
                        break;
                    }
                }
                _ => {}
            }
            j += 1;
        }
        let Some(close) = close else { continue };
        // `[..](..)`, `[..][..]` and `[..]:` are links and link definitions.
        if matches!(bytes.get(close + 1), Some(b'(' | b'[' | b':')) {
            continue;
        }
        let content = &text[open + 1..close];
        // One that begins with a question mark is a gap, whatever is noted in it.
        if !content.contains('@') || content.starts_with('?') {
            continue;
        }
        let keys: Option<Vec<String>> = content.split(';').map(item_key).collect();
        if let Some(keys) = keys.filter(|k| !k.is_empty()) {
            out.push((open..close + 1, keys));
            i = close + 1;
        }
    }
    out
}

/// Every Pandoc citation key with the byte range of its citation: `[@key]` and `[@key, p. 3]`.
///
/// Also `[see @a, p. 3; -@b]` (each key with the range of the whole bracket) and `[@{key with spaces}]`. Brackets
/// inside code, escaped brackets, links (`[@x](url)`) and link definitions are not citations; every `;`-separated
/// item of a citation must contain a key.
#[must_use]
pub fn cite_keys(text: &str) -> Vec<(String, Range<usize>)> {
    citations(text)
        .into_iter()
        .flat_map(|(range, keys)| keys.into_iter().map(move |k| (k, range.clone())))
        .collect()
}

/// The labels of the footnotes in `text`, in the order of their marks.
#[must_use]
pub fn note_labels(text: &str) -> Vec<String> {
    let marks = parser(text).filter_map(|(event, _)| match event {
        Event::FootnoteReference(label) => Some(label.to_string()),
        _ => None,
    });
    marks.collect()
}

/// Every `[..](cb://entry/<uuid>)` link with its byte range, for usage reconcile.
///
/// Inline, reference and autolink forms all count; the range covers the whole link. Links in code are ignored.
#[must_use]
pub fn entry_links(text: &str) -> Vec<(EntryId, Range<usize>)> {
    if !text.contains("cb://") && !text.to_ascii_lowercase().contains("cb://") {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (event, range) in parser(text) {
        if let Event::Start(Tag::Link { dest_url, .. }) = event
            && let Some(id) = parse_entry_url(&dest_url)
        {
            out.push((id, range));
        }
    }
    out
}

/// `cb://entry/<uuid>` (scheme and host case-insensitive; a query or fragment is ignored).
fn parse_entry_url(url: &str) -> Option<EntryId> {
    const PREFIX: &str = "cb://entry/";
    let head = url.get(..PREFIX.len())?;
    if !head.eq_ignore_ascii_case(PREFIX) {
        return None;
    }
    let rest = &url[PREFIX.len()..];
    let id = rest.split(['?', '#', '/']).next().unwrap_or("");
    Uuid::parse_str(id).ok().map(EntryId::from_uuid)
}

/// Document statistics for the status bar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Counts {
    pub words: u32,
    pub chars: u32,
    pub paragraphs: u32,
    pub reading_minutes: u32,
}

/// Word, character, paragraph and reading-time counts of a Markdown document, measured on [`strip_markup`]:
///
/// - `words`: tokens separated by whitespace or an em dash that contain a letter or digit ("well-being", "3.14"
///   and "e.g." are one word each; a lone "—" or "&" is none). Front matter, code blocks, HTML, image text,
///   footnote markers, `[@key]` citations, the numbers of premises and gaps (`[?...]`) are not counted.
/// - `chars`: characters of the stripped text, spaces included, line breaks excluded.
/// - `paragraphs`: stripped blocks with at least one word (headings, paragraphs, list items, table rows).
/// - `reading_minutes`: `words / 238` rounded up (0 for an empty document).
#[must_use]
pub fn counts(text: &str) -> Counts {
    let plain = without_gaps(strip(&premises::rewritten(text, |_, _| String::new())));
    let words = count_words(&plain);
    let chars = plain.chars().filter(|c| !matches!(c, '\n' | '\r')).count();
    let paragraphs = plain.split("\n\n").filter(|b| count_words(b) > 0).count();
    let words = u32::try_from(words).unwrap_or(u32::MAX);
    Counts {
        words,
        chars: u32::try_from(chars).unwrap_or(u32::MAX),
        paragraphs: u32::try_from(paragraphs).unwrap_or(u32::MAX),
        reading_minutes: words.div_ceil(READING_WPM),
    }
}

/// What is still to be written, `[?find the passage]`, is no part of the text.
fn without_gaps(mut text: String) -> String {
    let mut from = 0;
    while let Some(at) = text[from..].find("[?").map(|i| from + i) {
        match text[at + 2..].find(['[', ']', '\n']).map(|i| at + 2 + i) {
            Some(end) if text[end..].starts_with(']') => text.replace_range(at..=end, " "),
            _ => from = at + 2,
        }
    }
    text
}

fn count_words(s: &str) -> usize {
    s.split(|c: char| c.is_whitespace() || matches!(c, '\u{2014}' | '\u{2015}'))
        .filter(|t| t.chars().any(char::is_alphanumeric))
        .count()
}

/// Marks where inline content (a citation, image, autolink, footnote marker or HTML tag) was removed inside a block
/// (pulldown-cmark replaces NUL in the input with U+FFFD, so the marker cannot collide with document text).
const GAP: char = '\0';

fn push_gap(cur: &mut String) {
    if !cur.ends_with(GAP) {
        cur.push(GAP);
    }
}

/// Plain text without Markdown markup, for spell check and embeddings.
///
/// Blocks (paragraphs, headings, list items, table rows, footnote definitions) are separated by a blank line; soft
/// line breaks become spaces and hard breaks newlines. Emphasis, link and inline-code text is kept; code blocks,
/// raw HTML, front matter, images, autolinked URLs, footnote markers, task boxes and `[@key]` citations are
/// removed. Premises and references to them have their numbers.
#[must_use]
pub fn strip_markup(text: &str) -> String {
    strip(&premises::numbered(text, ""))
}

fn strip(text: &str) -> String {
    let cites: Vec<Range<usize>> = citations(text).into_iter().map(|(r, _)| r).collect();
    let mut out = String::with_capacity(text.len());
    let mut cur = String::new();
    let mut skip = 0usize;
    let mut links: Vec<bool> = Vec::new();
    for (event, range) in parser(text) {
        match event {
            Event::Start(tag) => match tag {
                Tag::Paragraph
                | Tag::Heading { .. }
                | Tag::Item
                | Tag::BlockQuote(_)
                | Tag::List(_)
                | Tag::TableHead
                | Tag::TableRow
                | Tag::FootnoteDefinition(_)
                | Tag::DefinitionList
                | Tag::DefinitionListTitle
                | Tag::DefinitionListDefinition => flush(&mut cur, &mut out),
                Tag::CodeBlock(_) | Tag::HtmlBlock => {
                    flush(&mut cur, &mut out);
                    skip += 1;
                }
                Tag::Image { .. } => {
                    if skip == 0 {
                        push_gap(&mut cur);
                    }
                    skip += 1;
                }
                Tag::Link { link_type, .. } => {
                    let auto = matches!(link_type, LinkType::Autolink | LinkType::Email);
                    if auto {
                        if skip == 0 {
                            push_gap(&mut cur);
                        }
                        skip += 1;
                    }
                    links.push(auto);
                }
                Tag::TableCell if !cur.is_empty() && !cur.ends_with(' ') => cur.push(' '),
                _ => {}
            },
            Event::End(tag) => match tag {
                TagEnd::Paragraph
                | TagEnd::Heading(_)
                | TagEnd::Item
                | TagEnd::BlockQuote(_)
                | TagEnd::List(_)
                | TagEnd::TableHead
                | TagEnd::TableRow
                | TagEnd::FootnoteDefinition
                | TagEnd::DefinitionList
                | TagEnd::DefinitionListTitle
                | TagEnd::DefinitionListDefinition => flush(&mut cur, &mut out),
                TagEnd::CodeBlock | TagEnd::HtmlBlock | TagEnd::Image => {
                    skip = skip.saturating_sub(1);
                }
                TagEnd::Link => {
                    // Only autolinks were skipped.
                    let auto = links.pop() == Some(true);
                    skip = skip.saturating_sub(usize::from(auto));
                }
                _ => {}
            },
            Event::Text(t) if skip == 0 => push_text(&mut cur, text, &t, range, &cites),
            Event::Code(t) if skip == 0 => cur.push_str(&t),
            Event::SoftBreak if skip == 0 => cur.push(' '),
            Event::HardBreak if skip == 0 => cur.push('\n'),
            Event::FootnoteReference(_) | Event::InlineHtml(_) if skip == 0 => push_gap(&mut cur),
            _ => {}
        }
    }
    flush(&mut cur, &mut out);
    out
}

/// Appends a text event, leaving out the parts that belong to a citation (a [`GAP`] stands in for each).
///
/// `cites` is sorted and disjoint (document order), so the citations overlapping the event are found by binary
/// search and walked with a cursor: linear in the event, however many citations the document has.
fn push_text(cur: &mut String, source: &str, t: &str, range: Range<usize>, cites: &[Range<usize>]) {
    let first = cites.partition_point(|c| c.end <= range.start);
    let after = &cites[first..];
    let overlapping = &after[..after.partition_point(|c| c.start < range.end)];
    if overlapping.is_empty() {
        cur.push_str(t);
        return;
    }
    let raw = source.get(range.clone()).unwrap_or("");
    if raw != t {
        // Escapes or entities: drop the event only when it lies wholly inside a citation.
        if overlapping
            .iter()
            .any(|c| c.start <= range.start && range.end <= c.end)
        {
            push_gap(cur);
        } else {
            cur.push_str(t);
        }
        return;
    }
    let mut k = 0;
    for (i, c) in raw.char_indices() {
        let at = range.start + i;
        while overlapping.get(k).is_some_and(|r| r.end <= at) {
            k += 1;
        }
        if overlapping.get(k).is_some_and(|r| r.start <= at) {
            push_gap(cur);
        } else {
            cur.push(c);
        }
    }
}

/// Ends the current block: resolves gap marks (dropping the space before removed content that is followed by
/// punctuation, a space or the end, so "see [@a]." becomes "see."), trims it, and appends it to `out` after a blank
/// line.
fn flush(cur: &mut String, out: &mut String) {
    if cur.is_empty() {
        return;
    }
    let chars: Vec<char> = cur.chars().collect();
    let mut block = String::with_capacity(cur.len());
    for (i, &c) in chars.iter().enumerate() {
        if c == GAP {
            let next = chars[i + 1..].iter().find(|&&n| n != GAP);
            if next.is_none_or(|n| !n.is_alphanumeric()) {
                while block.ends_with([' ', '\t']) {
                    block.pop();
                }
            }
            continue;
        }
        block.push(c);
    }
    cur.clear();
    let mut block = block.trim().to_owned();
    while block.contains("\n\n") {
        block = block.replace("\n\n", "\n");
    }
    if block.is_empty() {
        return;
    }
    if !out.is_empty() {
        out.push_str("\n\n");
    }
    out.push_str(&block);
}

/// List auto-continue (P0): what Enter does at the end of a list item.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ListContinuation {
    /// Insert this marker after the newline ("- ", "4. ", "- [ ] ").
    Continue(String),
    /// The item is empty: remove its marker (byte range in the line) instead of continuing the list.
    EndList { marker: Range<usize> },
}

/// For the caret's line, the marker to insert after a newline ("- ", "4. ", "- [ ] "), or `EndList` when the item is
/// empty (the marker is removed instead), or `None` when the line is not a list item.
///
/// - Bullets (`-`, `*`, `+`) and ordered markers (`1.`, `1)`) need a space or tab after them; the indentation, any
///   block-quote prefix (`> `) and the spacing after the marker carry over.
/// - Ordered markers are incremented, keeping zero padding ("09." -> "10.", "007." -> "008.").
/// - Task boxes continue unchecked (`- [x] done` -> `- [ ] `).
/// - Thematic breaks ("---", "* * *") are not list items.
/// - `EndList::marker` spans the list indentation, the marker and the trailing whitespace (any block-quote prefix
///   stays), so removing it leaves the quote prefix or an empty line.
/// - A trailing `\n` or `\r\n` on `line` is ignored.
#[must_use]
pub fn list_continuation(line: &str) -> Option<ListContinuation> {
    let line = line.strip_suffix('\n').unwrap_or(line);
    let line = line.strip_suffix('\r').unwrap_or(line);
    let bytes = line.as_bytes();

    // Block-quote prefix: up to three spaces, `>`, an optional space; repeated.
    let mut pos = 0;
    loop {
        let mut p = pos;
        let mut spaces = 0;
        while p < bytes.len() && bytes[p] == b' ' && spaces < 3 {
            p += 1;
            spaces += 1;
        }
        if p < bytes.len() && bytes[p] == b'>' {
            p += 1;
            if p < bytes.len() && bytes[p] == b' ' {
                p += 1;
            }
            pos = p;
        } else {
            break;
        }
    }
    let quote_prefix = &line[..pos];
    let indent_end = pos
        + bytes[pos..]
            .iter()
            .take_while(|&&b| b == b' ' || b == b'\t')
            .count();
    let indent = &line[pos..indent_end];
    let rest = &line[indent_end..];
    if is_thematic_break(rest) {
        return None;
    }

    // The marker and the text after it.
    let (next_marker, after_marker) =
        if let Some(c) = rest.chars().next().filter(|c| matches!(c, '-' | '*' | '+')) {
            (c.to_string(), &rest[1..])
        } else {
            let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
            if digits == 0 || digits > 9 {
                return None;
            }
            let delim = *rest.as_bytes().get(digits)?;
            if delim != b'.' && delim != b')' {
                return None;
            }
            let n: u64 = rest[..digits].parse().ok()?;
            let next = n.checked_add(1)?;
            let width = if rest.starts_with('0') { digits } else { 0 };
            (
                format!("{next:0width$}{}", delim as char),
                &rest[digits + 1..],
            )
        };
    let spacing_len = after_marker
        .bytes()
        .take_while(|&b| b == b' ' || b == b'\t')
        .count();
    if spacing_len == 0 && !after_marker.is_empty() {
        return None;
    }
    if spacing_len == 0 {
        // A bare marker ("-", "1.") at the end of the line is not treated as a list item.
        return None;
    }
    let spacing = &after_marker[..spacing_len];
    let content = &after_marker[spacing_len..];

    // Task box.
    let (task, body) = match content.get(..3) {
        Some("[ ]" | "[x]" | "[X]")
            if content[3..].is_empty() || content[3..].starts_with([' ', '\t']) =>
        {
            (true, &content[3..])
        }
        _ => (false, content),
    };

    if is_blank(body) {
        return Some(ListContinuation::EndList {
            marker: pos..line.len(),
        });
    }
    let spacing = if spacing.len() <= 4 { spacing } else { " " };
    let mut marker = format!("{quote_prefix}{indent}{next_marker}{spacing}");
    if task {
        marker.push_str("[ ] ");
    }
    Some(ListContinuation::Continue(marker))
}

/// A CommonMark thematic break: three or more of the same `-`, `*` or `_`, optionally separated by spaces or tabs.
fn is_thematic_break(s: &str) -> bool {
    let s = s.trim_end();
    let Some(first) = s.chars().next().filter(|c| matches!(c, '-' | '*' | '_')) else {
        return false;
    };
    let mut count = 0;
    for c in s.chars() {
        if c == first {
            count += 1;
        } else if c != ' ' && c != '\t' {
            return false;
        }
    }
    count >= 3
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thematic_breaks() {
        assert!(is_thematic_break("---"));
        assert!(is_thematic_break("* * *"));
        assert!(is_thematic_break("___  "));
        assert!(!is_thematic_break("--"));
        assert!(!is_thematic_break("- item"));
        assert!(!is_thematic_break("**bold**"));
    }

    #[test]
    fn entry_url_parsing() {
        let id = "0190f5c2-7b1e-7c3a-9d2e-1f2a3b4c5d6e";
        assert!(parse_entry_url(&format!("cb://entry/{id}")).is_some());
        assert!(parse_entry_url(&format!("CB://Entry/{id}?x=1")).is_some());
        assert!(parse_entry_url(&format!("cb://doc/{id}")).is_none());
        assert!(parse_entry_url("cb://entry/not-a-uuid").is_none());
        assert!(parse_entry_url("cb:").is_none());
    }

    #[test]
    fn item_keys() {
        assert_eq!(
            item_key("@seneca-letters-13").as_deref(),
            Some("seneca-letters-13")
        );
        assert_eq!(item_key("see @doe99, p. 33").as_deref(), Some("doe99"));
        assert_eq!(item_key("-@smith04").as_deref(), Some("smith04"));
        assert_eq!(item_key("@key.").as_deref(), Some("key"));
        assert_eq!(item_key("@{Some Key}").as_deref(), Some("Some Key"));
        assert_eq!(item_key("mail a@b.com"), None);
        assert_eq!(item_key("@"), None);
        assert_eq!(item_key("no key"), None);
    }
}
