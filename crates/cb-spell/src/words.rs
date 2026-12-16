//! Word segmentation for [`Speller::check_paragraph`](crate::Speller::check_paragraph) and the skip rules.
//!
//! A paragraph is split into UAX #29 word segments (unicode-segmentation). Segments joined by a single hyphen form
//! one candidate ("well-known"), so the dictionary sees the compound first and only its failing parts are flagged.
//!
//! Never checked:
//! - fenced code blocks (```` ``` ```` or `~~~`; an unclosed fence runs to the end of the paragraph) and inline code
//!   spans (matching backtick runs, as in CommonMark);
//! - URLs (`scheme://...`, `www....`, `mailto:...`), e-mail addresses, Markdown link destinations `](...)`, HTML
//!   tags (without attributes, or with at least one `name=value` attribute), comments and entities;
//! - a paragraph that is a Pandoc YAML metadata block (a `---` line, `key:` lines, a closing `---` or `...` line);
//! - Pandoc citations: bracketed `[see @key, p. 3]` and bare `@key`;
//! - `#tags` (a `#` directly followed by a word character and not preceded by one; "# Heading" is checked);
//! - words containing a digit ("2nd", "mp3") or an inner underscore (identifiers; `_emphasis_` is trimmed and
//!   checked). In a hyphenated compound only the parts written in lower case without digits are still checked:
//!   "wrod-1990s" flags "wrod", while "COVID-19", "SARS-CoV-2" and "GPT-4" are names and are skipped whole;
//! - words in scripts written without spaces (Han, Kana, Thai, Lao, Khmer, Myanmar), which UAX #29 cannot split into
//!   words.
//!
//! Indented code blocks are not detected: a block indented by four spaces is just as often a list continuation.
//!
//! Blocks split at a blank line. A fenced code block or an HTML comment that contains a blank line reaches
//! `check_paragraph` in pieces when the caller splits text at blank lines. The caller is expected to pass only prose
//! blocks (see `Speller::check_paragraph`), but the first and last pieces are recognized here as well:
//! - a fence with an info string opens a block that runs to the end of the paragraph when it is not closed;
//! - when the paragraph's first fence is a bare fence on its last line, it is read as the closing fence of a block
//!   that began before a blank line, so everything above it is skipped;
//! - an HTML comment opened at the start of a line and not closed runs to the end of the paragraph;
//! - a `-->` that ends its line, with no `<!--` before it in the paragraph, closes a comment that began before a
//!   blank line, so everything up to it is skipped.
//!
//! A middle piece holds no marker at all and cannot be recognized without the rest of the document.

use std::borrow::Cow;
use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;
use unicode_segmentation::UnicodeSegmentation;

/// A word to look up: its byte range in the paragraph and whether a `.` directly follows it (abbreviations such as
/// "etc." are looked up with the dot too).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Candidate {
    pub(crate) range: Range<usize>,
    pub(crate) dot_follows: bool,
}

/// Calls `f` for every word of `paragraph` that the skip rules leave to the dictionary, in text order.
pub(crate) fn for_each_candidate(paragraph: &str, mut f: impl FnMut(Candidate)) {
    let skips = skip_regions(paragraph);
    let mut next_skip = 0;
    // The start of the first skip region that overlaps `range`. Skip regions are sorted and disjoint, and segments are
    // asked about in text order.
    let mut skip_start = |range: Range<usize>| {
        while skips.get(next_skip).is_some_and(|s| s.end <= range.start) {
            next_skip += 1;
        }
        skips
            .get(next_skip)
            .filter(|s| s.start < range.end)
            .map(|s| s.start)
    };

    // The current run of word segments joined by single hyphens, and whether a hyphen just followed it. A skip region
    // ends the run, so "teh-https://x.org" still checks "teh"; one that starts inside a segment leaves the word before
    // it ("docs.https://x.org" checks "docs").
    let mut group: Option<Range<usize>> = None;
    let mut hyphen_pending = false;
    for (start, segment) in paragraph.split_word_bound_indices() {
        let end = start + segment.len();
        if is_word_segment(segment) {
            let (word_end, cut) = match skip_start(start..end) {
                None => (end, false),
                Some(s) => {
                    let before = &paragraph[start..s.max(start)];
                    let word =
                        before.trim_end_matches(|c: char| !(c.is_alphanumeric() || c == '_'));
                    (start + word.len(), true)
                }
            };
            if word_end > start {
                match group.as_mut() {
                    Some(g) if hyphen_pending => g.end = word_end,
                    _ => {
                        if let Some(g) = group.replace(start..word_end) {
                            emit_candidates(paragraph, g, &mut f);
                        }
                    }
                }
                hyphen_pending = false;
            }
            if cut {
                if let Some(g) = group.take() {
                    emit_candidates(paragraph, g, &mut f);
                }
                hyphen_pending = false;
            }
        } else if is_hyphen(segment)
            && group.is_some()
            && !hyphen_pending
            && skip_start(start..end).is_none()
        {
            hyphen_pending = true;
        } else {
            if let Some(g) = group.take() {
                emit_candidates(paragraph, g, &mut f);
            }
            hyphen_pending = false;
        }
    }
    if let Some(g) = group {
        emit_candidates(paragraph, g, &mut f);
    }
}

/// Applies the per-word skip rules to a group of word segments and passes on what is left to check.
///
/// A group that is not checkable as a whole (a digit, an inner underscore or an unspaced script somewhere) is still
/// checked part by part when it is a hyphenated compound: each part written without digits and without capitals is a
/// candidate of its own ("wrod-1990s" yields "wrod"); parts with capitals are taken as names ("COVID-19", "GPT-4").
fn emit_candidates(paragraph: &str, group: Range<usize>, f: &mut impl FnMut(Candidate)) {
    let text = &paragraph[group.clone()];
    let trimmed = text.trim_matches('_');
    let start = group.start + (text.len() - text.trim_start_matches('_').len());
    if is_checkable(trimmed) {
        f(candidate_at(paragraph, start..start + trimmed.len()));
        return;
    }
    let mut part_start = start;
    let parts = trimmed
        .char_indices()
        .filter(|&(_, c)| is_hyphen_char(c))
        .map(|(i, c)| (start + i, start + i + c.len_utf8()))
        .chain(std::iter::once((
            start + trimmed.len(),
            start + trimmed.len(),
        )));
    for (sep_start, sep_end) in parts {
        let part = &paragraph[part_start..sep_start];
        let inner = part.trim_matches('_');
        if is_checkable(inner) && !inner.chars().any(char::is_uppercase) {
            let s = part_start + (part.len() - part.trim_start_matches('_').len());
            f(candidate_at(paragraph, s..s + inner.len()));
        }
        part_start = sep_end;
    }
}

fn candidate_at(paragraph: &str, range: Range<usize>) -> Candidate {
    let dot_follows = paragraph[range.end..].starts_with('.');
    Candidate { range, dot_follows }
}

/// A word is checked when it has a letter, no digit, no inner underscore and no character of an unspaced script.
fn is_checkable(word: &str) -> bool {
    let mut has_letter = false;
    for c in word.chars() {
        if c.is_numeric() || c == '_' || is_unspaced_script(c) {
            return false;
        }
        has_letter |= c.is_alphabetic();
    }
    has_letter
}

/// A UAX #29 segment that holds a word (as opposed to spaces, punctuation or symbols).
fn is_word_segment(segment: &str) -> bool {
    segment
        .chars()
        .next()
        .is_some_and(|c| c.is_alphanumeric() || c == '_')
}

fn is_hyphen(segment: &str) -> bool {
    matches!(segment, "-" | "\u{2010}" | "\u{2011}")
}

fn is_hyphen_char(c: char) -> bool {
    matches!(c, '-' | '\u{2010}' | '\u{2011}')
}

/// Scripts written without spaces between words: UAX #29 yields one segment per character (Han, Kana) or per run
/// (Thai, Lao, Khmer, Myanmar), so a word-based dictionary cannot judge them.
fn is_unspaced_script(c: char) -> bool {
    matches!(
        u32::from(c),
        0x0E00..=0x0EFF       // Thai, Lao
            | 0x1000..=0x109F // Myanmar
            | 0x1780..=0x17FF // Khmer
            | 0x3040..=0x30FF // Hiragana, Katakana
            | 0x31F0..=0x31FF // Katakana phonetic extensions
            | 0x3400..=0x4DBF // CJK extension A
            | 0x4E00..=0x9FFF // CJK unified ideographs
            | 0xF900..=0xFAFF // CJK compatibility ideographs
            | 0xFF66..=0xFF9F // halfwidth Katakana
            | 0x20000..=0x3FFFF // CJK extensions B and later
    )
}

/// Separators inside a candidate: hyphens (compounds) and the UAX #29 MidLetter / MidNumLet characters other than
/// apostrophes. A candidate the dictionary rejects as a whole is checked part by part along them.
fn is_separator(c: char) -> bool {
    matches!(
        c,
        '-' | '\u{2010}'
            | '\u{2011}'
            | '.'
            | ':'
            | '\u{00B7}'
            | '\u{0387}'
            | '\u{055F}'
            | '\u{05F4}'
            | '\u{2024}'
            | '\u{2027}'
            | '\u{FE13}'
            | '\u{FE52}'
            | '\u{FE55}'
            | '\u{FF0E}'
            | '\u{FF1A}'
    )
}

/// Invisible characters that may sit inside a word (soft hyphen, zero-width space, word joiner, BOM); they are
/// removed before a lookup.
fn is_ignorable(c: char) -> bool {
    matches!(c, '\u{00AD}' | '\u{200B}' | '\u{2060}' | '\u{FEFF}')
}

/// `word` without [ignorable](is_ignorable) characters.
pub(crate) fn without_ignorables(word: &str) -> Cow<'_, str> {
    if word.contains(is_ignorable) {
        Cow::Owned(word.chars().filter(|c| !is_ignorable(*c)).collect())
    } else {
        Cow::Borrowed(word)
    }
}

/// Pushes the misspelled parts of the candidate `word` (byte ranges relative to `word`) onto `out` and returns how
/// many were pushed. The whole word is tried first (with a following dot, then without); when it is rejected and
/// contains [separators](is_separator), each part is tried on its own, so "well-knwon" flags only "knwon" and "e.g."
/// passes when "e" and "g" are words.
pub(crate) fn misspelled_parts(
    word: &str,
    dot_follows: bool,
    check: &impl Fn(&str) -> bool,
    out: &mut Vec<Range<usize>>,
) -> usize {
    if accepts(word, dot_follows, check) {
        return 0;
    }
    if !word.contains(is_separator) {
        out.push(0..word.len());
        return 1;
    }
    let mut flagged = 0;
    let mut part_start = 0;
    let separators = word
        .char_indices()
        .filter(|&(_, c)| is_separator(c))
        .map(|(i, c)| (i, i + c.len_utf8()))
        .chain(std::iter::once((word.len(), word.len())));
    for (sep_start, sep_end) in separators {
        let part = &word[part_start..sep_start];
        let last = sep_start == word.len();
        if part.contains(char::is_alphabetic) && !accepts(part, last && dot_follows, check) {
            out.push(part_start..sep_start);
            flagged += 1;
        }
        part_start = sep_end;
    }
    flagged
}

fn accepts(word: &str, dot_follows: bool, check: &impl Fn(&str) -> bool) -> bool {
    check(word) || (dot_follows && check(&format!("{word}.")))
}

// ---------------------------------------------------------------------------------------------------------------
// Skip regions
// ---------------------------------------------------------------------------------------------------------------

/// The alternatives of [`SKIP`]. `(?-u:\b)` is an ASCII word boundary: Unicode word boundaries would push the regex
/// off its lazy DFA on non-ASCII text.
const SKIP_PATTERNS: &[&str] = &[
    // URLs with a scheme, www. hosts and mailto: links.
    r"(?-u:\b)[A-Za-z][A-Za-z0-9+.\-]*://\S*",
    r"(?-u:\b)(?i:www)\.\S+",
    r"(?-u:\b)(?i:mailto):\S+",
    // E-mail addresses.
    r"[\w.+%\-]+@[\w\-]+(?:\.[\w\-]+)+",
    // Bracketed Pandoc citations: [@key], [see @key, p. 3; -@other]. A bracket whose `@` follows a letter (an
    // e-mail address in brackets) is not a citation.
    r"\[(?:[^\[\]\n]*[\s;\-])?-?@\w[^\[\]\n]*\]",
    // Bare citation keys (author-in-text citations) and @mentions.
    r"(?-u:\B)@\w[\w:.#$%&\-+?<>~/]*",
    // #tags, but not "# Heading".
    r"(?-u:\B)#\w[\w\-/]*",
    // Markdown link destinations with an optional title: ](url "title").
    r#"\]\((?:<[^>\n]*>|[^\s()]*(?:\([^\s()]*\)[^\s()]*)*)(?:\s+(?:"[^"\n]*"|'[^'\n]*'))?\)"#,
    // HTML tags and entities. A tag either has no attributes or has a `name=value` one: "x<y and z>w" is prose.
    // (Comments are found by `html_comments`: a lazy `<!--.*?-->` alternative rescans the rest of the paragraph for
    // every later match when a comment is not closed.)
    r"</?[A-Za-z][A-Za-z0-9\-]*\s*/?>",
    r"<[A-Za-z][A-Za-z0-9\-]*\s[^<>\n]*=[^<>\n]*>",
    r"&#?[A-Za-z0-9]+;",
];

/// Every regex-based skip rule as one alternation. `None` only if the pattern failed to compile, which a unit test
/// rules out; spell checking then still works, without those skip rules.
static SKIP: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(&SKIP_PATTERNS.join("|")).ok());

/// Byte ranges of `paragraph` that are never spell checked, sorted and disjoint.
pub(crate) fn skip_regions(paragraph: &str) -> Vec<Range<usize>> {
    let mut regions = Vec::new();
    if is_metadata_block(paragraph) {
        regions.push(0..paragraph.len());
        return regions;
    }
    // Fenced blocks first (sorted), then the code spans between them.
    let mut code = Vec::new();
    if paragraph.contains(['`', '~']) {
        fenced_code(paragraph, &mut code);
    }
    if paragraph.contains('`') {
        // Code spans are looked for only outside fenced blocks, so a backtick inside a block never pairs with one
        // outside it.
        let mut from = 0;
        for i in 0..code.len() {
            let fence = code[i].clone();
            code_spans(&paragraph[from..fence.start], from, &mut code);
            from = fence.end;
        }
        code_spans(&paragraph[from..], from, &mut code);
    }
    code.sort_unstable_by_key(|r| r.start);
    if paragraph.contains("--") {
        html_comments(paragraph, &code, &mut regions);
    }
    regions.append(&mut code);
    if may_need_regex(paragraph)
        && let Some(re) = SKIP.as_ref()
    {
        regions.extend(
            re.find_iter(paragraph)
                .map(|m| url_start(paragraph, m.start(), m.end())..m.end()),
        );
    }
    merge(regions)
}

/// Where a skip-rule match really starts. A URL scheme may contain `-` and `.` ("x-devonthink-item://"), so prose
/// glued to a web URL ("teh-https://...", "docs.https://...") matches as part of the scheme: the match then starts at
/// the web scheme, and the prose before it is checked.
fn url_start(paragraph: &str, start: usize, end: usize) -> usize {
    let text = &paragraph[start..end];
    let Some(colon) = text.find("://") else {
        return start;
    };
    let scheme = &text[..colon];
    if !scheme
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    {
        return start;
    }
    match scheme.rfind(['-', '.']) {
        Some(i) if is_web_scheme(&scheme[i + 1..]) => start + i + 1,
        _ => start,
    }
}

fn is_web_scheme(scheme: &str) -> bool {
    ["http", "https", "ftp", "ftps", "sftp", "file", "ws", "wss"]
        .iter()
        .any(|s| scheme.eq_ignore_ascii_case(s))
}

/// A paragraph that is a Pandoc YAML metadata block: a `---` line, a first `key:` line, and a closing `---` or `...`
/// line. Pandoc reads such a block anywhere in a document (after a blank line), front matter included.
fn is_metadata_block(paragraph: &str) -> bool {
    if !paragraph.starts_with("---") {
        return false;
    }
    let mut lines = paragraph
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.is_empty());
    if lines.next() != Some("---") {
        return false;
    }
    let Some(first) = lines.next() else {
        return false;
    };
    matches!(lines.next_back(), Some("---" | "...")) && is_yaml_key_line(first)
}

/// `key:` or `key: value`, the key starting the line.
fn is_yaml_key_line(line: &str) -> bool {
    let Some((key, rest)) = line.split_once(':') else {
        return false;
    };
    !key.is_empty()
        && key.starts_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | '"' | '\''))
        && key
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | ' ' | '"' | '\'' | '.'))
        && (rest.is_empty() || rest.starts_with(char::is_whitespace))
}

/// HTML comments outside `code` (sorted code spans and fenced blocks): `<!--` up to the next `-->`. An opener
/// without a closer runs to the end of the paragraph when it starts a line (an HTML block, which may span blank
/// lines) and is literal text otherwise. A `-->` that ends its line, before any opener, closes a comment that began
/// before a blank line: everything up to it is skipped. Linear in the paragraph's length.
fn html_comments(paragraph: &str, code: &[Range<usize>], out: &mut Vec<Range<usize>>) {
    let in_code = |at: usize| {
        let i = code.partition_point(|r| r.end <= at);
        code.get(i).is_some_and(|r| r.start <= at)
    };
    // The first `needle` at or after `from` that is not inside code.
    let find = |needle: &str, from: usize| {
        paragraph[from..]
            .match_indices(needle)
            .map(|(i, _)| from + i)
            .find(|&i| !in_code(i))
    };
    let mut from = 0;
    let first_open = find("<!--", 0);
    if let Some(close) = find("-->", 0)
        && first_open.is_none_or(|open| close < open)
        && line_rest_is_blank(paragraph, close + 3)
    {
        out.push(0..close + 3);
        from = close + 3;
    }
    while let Some(open) = find("<!--", from) {
        match find("-->", open + 4) {
            Some(close) => {
                out.push(open..close + 3);
                from = close + 3;
            }
            None => {
                if starts_line(paragraph, open) {
                    out.push(open..paragraph.len());
                }
                break;
            }
        }
    }
}

/// Only whitespace from `at` to the end of its line.
fn line_rest_is_blank(text: &str, at: usize) -> bool {
    let rest = &text[at..];
    rest[..rest.find('\n').unwrap_or(rest.len())]
        .trim()
        .is_empty()
}

/// At most three spaces between the start of its line and `at` (where a Markdown block may start).
fn starts_line(text: &str, at: usize) -> bool {
    let line_start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let indent = &text[line_start..at];
    indent.len() <= 3 && indent.bytes().all(|b| b == b' ')
}

/// Every [`SKIP_PATTERNS`] match contains one of these bytes or "www." in some letter case.
fn may_need_regex(paragraph: &str) -> bool {
    let bytes = paragraph.as_bytes();
    bytes
        .iter()
        .any(|b| matches!(b, b':' | b'@' | b'#' | b']' | b'<' | b'&'))
        || bytes
            .windows(4)
            .any(|w| w[3] == b'.' && w[..3].eq_ignore_ascii_case(b"www"))
}

/// Sorts `regions` and merges overlapping or touching ones.
fn merge(mut regions: Vec<Range<usize>>) -> Vec<Range<usize>> {
    regions.retain(|r| r.start < r.end);
    regions.sort_unstable_by_key(|r| r.start);
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(regions.len());
    for r in regions {
        match merged.last_mut() {
            Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
            _ => merged.push(r),
        }
    }
    merged
}

/// Fenced code blocks: a line indented by at most three spaces that starts with three or more backticks or tildes
/// opens a block (a backtick fence's info string may not contain a backtick); a line with at least as many of the
/// same character and nothing else closes it. An unclosed block runs to the end of the paragraph.
///
/// When the paragraph's first fence is a bare fence (no info string) on its last line, it is read as the closing
/// fence of a block that began before a blank line, and everything up to it is code (see the module notes).
fn fenced_code(paragraph: &str, out: &mut Vec<Range<usize>>) {
    // (fence byte, fence length, start of the opening line)
    let mut open: Option<(u8, usize, usize)> = None;
    let mut seen_fence = false;
    let mut offset = 0;
    for line in paragraph.split_inclusive('\n') {
        let line_start = offset;
        offset += line.len();
        let rest = line.trim_start_matches(' ');
        if line.len() - rest.len() > 3 {
            continue;
        }
        let Some(fence) = rest.bytes().next().filter(|b| matches!(b, b'`' | b'~')) else {
            continue;
        };
        let run = rest.bytes().take_while(|b| *b == fence).count();
        if run < 3 {
            continue;
        }
        let after = &rest[run..];
        let bare = after.trim().is_empty();
        match open {
            None if fence == b'`' && after.contains('`') => continue, // an inline code span, not a fence
            None if !seen_fence && bare && paragraph[offset..].trim().is_empty() => {
                out.push(0..offset);
            }
            None => open = Some((fence, run, line_start)),
            Some((open_fence, open_run, start)) => {
                if fence == open_fence && run >= open_run && bare {
                    out.push(start..offset);
                    open = None;
                }
            }
        }
        seen_fence = true;
    }
    if let Some((_, _, start)) = open {
        out.push(start..paragraph.len());
    }
}

/// Inline code spans in `text` (which starts at byte `base` of the paragraph): a backtick run is closed by the next
/// run of exactly the same length; an unclosed run is literal text.
///
/// Cost: an opener without a closer scans to the end of `text`, but two such openers never share a length (the first
/// would have closed on the second), so there are at most about `sqrt(2 * len)` of them.
fn code_spans(text: &str, base: usize, out: &mut Vec<Range<usize>>) {
    let bytes = text.as_bytes();
    let run_len = |at: usize| bytes[at..].iter().take_while(|b| **b == b'`').count();
    let mut i = 0;
    while let Some(found) = text[i..].find('`') {
        let start = i + found;
        let n = run_len(start);
        i = start + n;
        let mut j = i;
        let mut close = None;
        while let Some(found) = text[j..].find('`') {
            let s = j + found;
            let m = run_len(s);
            if m == n {
                close = Some(s + m);
                break;
            }
            j = s + m;
        }
        if let Some(end) = close {
            out.push(base + start..base + end);
            i = end;
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::single_range_in_vec_init,
    reason = "expected values are lists of byte ranges, some with one element"
)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    /// The candidate words of `p`, as text.
    fn words(p: &str) -> Vec<&str> {
        let mut out = Vec::new();
        for_each_candidate(p, |c| out.push(&p[c.range]));
        out
    }

    #[test]
    fn skip_regex_compiles() {
        assert!(SKIP.is_some(), "the skip-rule regex must compile");
    }

    #[test]
    fn plain_prose_yields_every_word() {
        assert_eq!(
            words("The commonplace book, kept daily; it grows."),
            ["The", "commonplace", "book", "kept", "daily", "it", "grows"]
        );
    }

    #[test]
    fn ranges_are_byte_ranges_in_the_paragraph() {
        let p = "Café naïve teh";
        let mut ranges = Vec::new();
        for_each_candidate(p, |c| ranges.push(c.range));
        assert_eq!(ranges, [0..5, 6..12, 13..16]);
        assert_eq!(&p[13..16], "teh");
    }

    #[test]
    fn apostrophes_stay_inside_words() {
        assert_eq!(
            words("don't won’t 'quoted' students’"),
            ["don't", "won’t", "quoted", "students"]
        );
    }

    #[test]
    fn hyphenated_compounds_are_one_candidate() {
        assert_eq!(
            words("a well-known, self‐evident co-op"),
            ["a", "well-known", "self‐evident", "co-op"]
        );
        // A dangling or doubled hyphen ends the compound.
        assert_eq!(words("pre- and post-war"), ["pre", "and", "post-war"]);
        assert_eq!(words("this--that"), ["this", "that"]);
    }

    #[test]
    fn dot_follows_is_reported() {
        let p = "See etc. and e.g. here";
        let mut out = Vec::new();
        for_each_candidate(p, |c| out.push((&p[c.range], c.dot_follows)));
        assert_eq!(
            out,
            [
                ("See", false),
                ("etc", true),
                ("and", false),
                ("e.g", true),
                ("here", false)
            ]
        );
    }

    #[test]
    fn inline_code_spans_are_skipped() {
        assert_eq!(words("call `teh_fn(x)` now"), ["call", "now"]);
        assert_eq!(words("a ``code with ` tick`` b"), ["a", "b"]);
        // An unclosed run is literal text, so the words after it are still checked.
        assert_eq!(words("a ` stray tick"), ["a", "stray", "tick"]);
        // Runs of different lengths do not pair.
        assert_eq!(words("x `` y ` z"), ["x", "y", "z"]);
    }

    #[test]
    fn fenced_code_blocks_are_skipped() {
        let p = "Before\n```rust\nlet teh = 1;\n```\nAfter";
        assert_eq!(words(p), ["Before", "After"]);
        let tilde = "Before\n~~~\nwrod\n~~~~\nAfter";
        assert_eq!(words(tilde), ["Before", "After"]);
        // An unclosed fence runs to the end of the paragraph.
        assert_eq!(words("Intro\n```\nwrod wrod"), ["Intro"]);
        // A backtick inside the block does not pair with one after it.
        assert_eq!(words("```\na ` b\n```\nkeep ` this"), ["keep", "this"]);
        // Inline triple backticks are a code span, not a fence.
        assert_eq!(words("```inline``` words"), ["words"]);
    }

    #[test]
    fn fenced_blocks_split_at_a_blank_line_are_skipped() {
        // The opening piece: an unclosed fence runs to the end.
        assert!(words("```rust\nfn main() {\n    let teh = 1;").is_empty());
        // The closing piece: a bare fence on the last line, with no fence before it, closes a block.
        assert!(words("    let wrod = 2;\n}\n```").is_empty());
        assert!(words("wrod\n~~~~\n").is_empty());
        // A bare fence after a complete block opens a new one.
        assert_eq!(words("```\nteh\n```\nprose here\n```"), ["prose", "here"]);
        // A bare fence that is not on the last line still opens a block.
        assert_eq!(words("prose\n```\nteh"), ["prose"]);
    }

    #[test]
    fn urls_and_emails_are_skipped() {
        assert_eq!(
            words(
                "See https://exmaple.org/pth?q=teh and www.exmaple.com/x or mailto:someone@x.org now"
            ),
            ["See", "and", "or", "now"]
        );
        assert_eq!(
            words("Write to jane.doe@exmaple.org today"),
            ["Write", "to", "today"]
        );
        assert_eq!(words("<https://exmaple.org> end"), ["end"]);
        // Sentence-initial capitals.
        assert_eq!(
            words("Www.exmaple.com and Https://exmaple.org ok"),
            ["and", "ok"]
        );
        // Prose glued to a web URL is checked; a custom scheme with hyphens is skipped whole.
        assert_eq!(
            words("see teh-https://exmaple.org and docs.http://x.org now"),
            ["see", "teh", "and", "docs", "now"]
        );
        assert_eq!(
            words("open x-devonthink-item://ABC-wrod today"),
            ["open", "today"]
        );
    }

    #[test]
    fn citations_are_skipped() {
        assert_eq!(
            words("As argued [@seneca-letters-13] here"),
            ["As", "argued", "here"]
        );
        assert_eq!(
            words("Thus [see @smith, p. 3; -@doe] ends"),
            ["Thus", "ends"]
        );
        assert_eq!(words("@senecaletters says so"), ["says", "so"]);
        // A bracket holding an e-mail address is prose: only the address is skipped.
        assert_eq!(words("[mail me at jo@exmaple.org]"), ["mail", "me", "at"]);
    }

    #[test]
    fn tags_are_skipped_but_headings_are_checked() {
        assert_eq!(
            words("A note #private #stoic/letters here"),
            ["A", "note", "here"]
        );
        assert_eq!(words("# Heading wrod"), ["Heading", "wrod"]);
        assert_eq!(words("C# is fine"), ["C", "is", "fine"]);
    }

    #[test]
    fn link_destinations_and_html_are_skipped() {
        assert_eq!(
            words("[the text](notes/wrod.md \"tiitle\") after"),
            ["the", "text", "after"]
        );
        assert_eq!(
            words("[wiki](https://en.wikipedia.org/wiki/Stoa_(phil)) x"),
            ["wiki", "x"]
        );
        assert_eq!(
            words("<span class=\"wrod\">kept</span> &mdash; <!-- teh\nhidden --> end"),
            ["kept", "end"]
        );
        assert_eq!(
            words("a<br/>b <kbd>Ctrl</kbd> <a href=x>c</a>"),
            ["a", "b", "Ctrl", "c"]
        );
        // Comparisons are not tags.
        assert_eq!(words("x<y and teh y>z"), ["x", "y", "and", "teh", "y", "z"]);
    }

    #[test]
    fn html_comments_split_at_a_blank_line_are_skipped() {
        // The opening piece: a comment that starts a line runs to the end of the paragraph.
        assert_eq!(words("Before\n<!-- a note\nwith teh"), ["Before"]);
        // An unclosed opener inside a line is literal text.
        assert_eq!(words("a <!-- b"), ["a", "b"]);
        // The closing piece: a `-->` ending its line closes the comment.
        assert_eq!(words("still teh note -->\nAfter it"), ["After", "it"]);
        // An arrow inside a line is prose.
        assert_eq!(words("A --> B"), ["A", "B"]);
        // Markers inside code are not comments.
        assert_eq!(
            words("use `<!--` to start\n```\n<!-- x\n```\nthen"),
            ["use", "to", "start", "then"]
        );
    }

    #[test]
    fn metadata_blocks_are_skipped() {
        assert!(words("---\ntitle: My Essay\ntags: [stoic, zettelkasten]\n---").is_empty());
        assert!(words("---\nauthor: \"Jo\"\nabstract: teh\n...").is_empty());
        // A thematic break followed by prose is not metadata.
        assert_eq!(words("---\nsome wrod\n---"), ["some", "wrod"]);
        assert_eq!(words("--- teh"), ["teh"]);
    }

    #[test]
    fn words_with_digits_or_inner_underscores_are_skipped() {
        // In a compound, the lower-case parts without digits are still checked.
        assert_eq!(
            words("the 2nd mp3 of COVID-19 in mid-1990s"),
            ["the", "of", "in", "mid"]
        );
        assert_eq!(words("an snake_case name"), ["an", "name"]);
        assert_eq!(
            words("_emphasis_ and __strong__"),
            ["emphasis", "and", "strong"]
        );
    }

    #[test]
    fn compounds_with_digits_check_their_lower_case_parts() {
        assert_eq!(words("a wrod-1990s style"), ["a", "wrod", "style"]);
        assert_eq!(words("re-run v2-teh x"), ["re-run", "teh", "x"]);
        // Parts with capitals are names: skipped with the number.
        assert_eq!(words("SARS-CoV-2 and GPT-4o"), ["and"]);
        assert_eq!(words("snake_case-wrod"), ["wrod"]);
        // Ranges and the following dot belong to the part.
        let p = "in the pre-1990s.";
        let mut out = Vec::new();
        for_each_candidate(p, |c| out.push((c.range, c.dot_follows)));
        assert_eq!(out, [(0..2, false), (3..6, false), (7..10, false)]);
    }

    #[test]
    fn unspaced_scripts_are_skipped() {
        assert_eq!(
            words("Kanji 漢字 and かな and ไทย end"),
            ["Kanji", "and", "and", "end"]
        );
        // Spaced non-Latin scripts are still words.
        assert_eq!(words("λόγος слово"), ["λόγος", "слово"]);
    }

    #[test]
    fn punctuation_and_symbols_yield_nothing() {
        assert!(words("").is_empty());
        assert!(words(" -- ... !!! 😀 — “ ” ").is_empty());
    }

    #[test]
    fn misspelled_parts_whole_then_parts() {
        let known: HashSet<&str> = ["well", "known", "e", "g", "etc.", "U", "S"]
            .into_iter()
            .collect();
        let check = |w: &str| known.contains(w);
        let mut out = Vec::new();

        assert_eq!(misspelled_parts("well-known", false, &check, &mut out), 0);
        assert_eq!(misspelled_parts("well-knwon", false, &check, &mut out), 1);
        assert_eq!(out, [5..10]);
        out.clear();

        // Without separators the whole word is flagged.
        assert_eq!(misspelled_parts("wrod", false, &check, &mut out), 1);
        assert_eq!(out, [0..4]);
        out.clear();

        // "etc" is only known with its dot.
        assert_eq!(misspelled_parts("etc", true, &check, &mut out), 0);
        assert_eq!(misspelled_parts("etc", false, &check, &mut out), 1);
        out.clear();

        // "e.g" passes part by part.
        assert_eq!(misspelled_parts("e.g", true, &check, &mut out), 0);
        assert_eq!(misspelled_parts("U.S", true, &check, &mut out), 0);

        // Both parts wrong: two ranges, relative to the word.
        assert_eq!(misspelled_parts("wrod-tset", false, &check, &mut out), 2);
        assert_eq!(out, [0..4, 5..9]);
    }

    #[test]
    fn ignorables_are_removed() {
        assert_eq!(without_ignorables("hy\u{AD}phen"), "hyphen");
        assert!(matches!(without_ignorables("plain"), Cow::Borrowed(_)));
    }

    #[test]
    fn merge_sorts_and_joins() {
        assert_eq!(merge(vec![5..8, 0..2, 1..3, 8..9, 12..12]), [0..3, 5..9]);
    }

    #[test]
    fn many_backtick_runs_finish_quickly() {
        // Unclosed openers of every length up to 200, then a long tail: each scans to the end once.
        let mut p: String = (1..=200).map(|n| "`".repeat(n) + " x ").collect();
        p.push_str(&"word ".repeat(20_000));
        let start = std::time::Instant::now();
        let regions = skip_regions(&p);
        assert!(regions.is_empty());
        assert!(start.elapsed() < std::time::Duration::from_secs(2));
    }

    #[test]
    fn unclosed_comments_finish_quickly() {
        // Every opener is inside a line, so none is closed or skipped, and each is looked at once.
        let p = "x <!-- @a ".repeat(20_000);
        let start = std::time::Instant::now();
        let regions = skip_regions(&p);
        assert_eq!(regions.len(), 20_000, "only the @a citations");
        assert!(start.elapsed() < std::time::Duration::from_secs(2));
    }
}
