//! The capture grammar (§1 F1, §4.2): what the CaptureBar recognizes while the user types, shown live as chips under
//! the field. Parsing never changes the typed text.

use std::collections::HashSet;
use std::ops::Range;
use std::sync::LazyLock;

use cb_types::EntryKind;
use regex::Regex;
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

use crate::fold::{casefold, is_apostrophe};
use crate::lang::Lang;

/// The result of [`parse_capture`]: the text exactly as typed plus everything the grammar recognized in it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParsedCapture {
    /// The raw input, unchanged (the grammar never mutates what the user typed).
    pub text: String,
    /// Kind set by the grammar (a leading `?`, `!` or `>`, or a quoted span with an attribution); `None` when the
    /// grammar says nothing (heuristics and the model decide later).
    pub kind: Option<EntryKind>,
    /// Byte range in `text` of the quoted span of a Quote.
    pub quote_span: Option<Range<usize>>,
    /// Stated author from the attribution (`— Author[, Work][, locator]`).
    pub author: Option<String>,
    /// Stated work from the attribution.
    pub work: Option<String>,
    /// Stated locator from the attribution (page, chapter, letter number...).
    pub locator: Option<String>,
    /// `#tag` and `#multi-word-tag` found outside quotes, NFC-normalized and lowercased (`#private` is not a tag; it
    /// sets `private`).
    pub tags: Vec<String>,
    /// `#private` was present anywhere in the text, inside quotes too: privacy fails safe (§0.3).
    pub private: bool,
    /// One chip per recognized element, for the live chip row under the field.
    pub chips: Vec<CaptureChip>,
}

/// One recognized element of a capture, shown as a chip.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CaptureChip {
    /// Display text of the chip.
    pub label: String,
    /// Byte range in the raw input that produced the chip.
    pub span: Range<usize>,
    pub kind: ChipKind,
}

/// What a [`CaptureChip`] stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChipKind {
    Kind,
    Author,
    Work,
    Locator,
    Tag,
    Private,
}

/// Parses a capture. Never mutates `raw`. Grammar:
///   leading `?` -> Question, `!` -> Observation, `>` -> Excerpt;
///   a quoted span (“…”, "…", ‘…’) followed by a dash (— | -- | ~) and `Author[, Work][, locator]` -> Quote;
///   `#tag` and `#multi-word-tag` outside quotes -> tags; `#private` -> private.
///
/// Details:
/// - The marker may follow leading whitespace. It wins over a quote attribution for the kind (an Excerpt can carry
///   an attribution too).
/// - Quotes: “…”, "…", ‘…’, and also „…“ and «…». The dash may be `—`, `–`, `―`, `--`, `~` or `-`, before or after a
///   line break ("…”\n— Seneca"). `quote_span` is the quoted words without the quotation marks.
/// - Attribution: `Author`, `Author, Work`, `Author, Work locator` ("Letters 13", "Meditations Book 4"),
///   `Author, locator` ("p. 12"), `Author, Work, locator`, or `Author (Work, locator)`. It runs to the end of the
///   line or the first tag, and is at most 300 bytes long. The author is stored as user-stated, so it must look like
///   a name: at most eight words, capitalized words and particles such as "da" or "von", and no pronoun or function
///   word ("I", "not", "to"; capitalized "Will" and "May" can be given names). When the quotation opens the capture
///   the author may also be a short description that starts with a name ("Seneca the younger", "Japanese
///   proverb", at most five words). So prose such as `"stop" - and then he left` or `"Ship it" ~ maybe tomorrow` is
///   not an attribution.
/// - Tags: `#` at the start or after whitespace, an opening bracket or an opening quote mark, then letters, digits,
///   combining marks, joiners, `-` and `_` (at least one letter). Tags are NFC-normalized, lowercased and
///   de-duplicated; `#private` (any case) sets `private` instead, wherever it appears (inside quotes too).
/// - Chips are ordered by their position in the text.
#[must_use]
pub fn parse_capture(raw: &str) -> ParsedCapture {
    let mut out = ParsedCapture {
        text: raw.to_owned(),
        ..ParsedCapture::default()
    };
    let mut chips: Vec<CaptureChip> = Vec::new();

    // Leading kind marker.
    let lead = raw.len() - raw.trim_start().len();
    let marker = raw[lead..].chars().next().and_then(|c| match c {
        '?' => Some(EntryKind::Question),
        '!' => Some(EntryKind::Observation),
        '>' => Some(EntryKind::Excerpt),
        _ => None,
    });
    if let Some(k) = marker {
        chips.push(CaptureChip {
            label: kind_label(k).to_owned(),
            span: lead..lead + 1,
            kind: ChipKind::Kind,
        });
    }
    let body_start = if marker.is_some() { lead + 1 } else { lead };

    // Quote with attribution.
    let attribution = find_attribution(raw, body_start);
    let mut excluded = quote_regions(raw);
    if let Some(a) = &attribution {
        excluded.push(a.quote.clone());
        out.quote_span = Some(a.inner.clone());
        if marker.is_none() {
            chips.push(CaptureChip {
                label: kind_label(EntryKind::Quote).to_owned(),
                span: a.quote.start..a.dash.end,
                kind: ChipKind::Kind,
            });
        }
        for (field, kind, target) in [
            (Some(&a.author), ChipKind::Author, &mut out.author),
            (a.work.as_ref(), ChipKind::Work, &mut out.work),
            (a.locator.as_ref(), ChipKind::Locator, &mut out.locator),
        ] {
            if let Some(span) = field {
                let value = raw[span.clone()].to_owned();
                chips.push(CaptureChip {
                    label: value.clone(),
                    span: span.clone(),
                    kind,
                });
                *target = Some(value);
            }
        }
    }
    out.kind = marker.or(attribution.as_ref().map(|_| EntryKind::Quote));

    // Tags. `#private` counts wherever it appears, quotations included: a mis-detected quotation must never make a
    // private entry public (§0.3).
    let excluded = merge_ranges(excluded);
    let mut seen: HashSet<String> = HashSet::new();
    for (span, tag) in find_tags(raw) {
        if tag == "private" {
            if !out.private {
                out.private = true;
                chips.push(CaptureChip {
                    label: "Private".to_owned(),
                    span,
                    kind: ChipKind::Private,
                });
            }
        } else if in_ranges(&excluded, span.start) {
            continue;
        } else if seen.insert(tag.clone()) {
            chips.push(CaptureChip {
                label: format!("#{tag}"),
                span,
                kind: ChipKind::Tag,
            });
            out.tags.push(tag);
        }
    }

    chips.sort_by_key(|c| (c.span.start, c.span.end));
    out.chips = chips;
    out
}

fn kind_label(k: EntryKind) -> &'static str {
    match k {
        EntryKind::Thought => "Thought",
        EntryKind::Quote => "Quote",
        EntryKind::Excerpt => "Excerpt",
        EntryKind::Question => "Question",
        EntryKind::Observation => "Observation",
        EntryKind::Reference => "Reference",
        EntryKind::Insight => "Insight",
    }
}

// -------------------------------------------------------------------------------------------------------------------
// Quotes
// -------------------------------------------------------------------------------------------------------------------

/// Most opening quotes examined for an attribution, and closing candidates per opening (keeps typing input with
/// thousands of quote marks linear).
const MAX_OPENINGS: usize = 64;
const MAX_CLOSINGS: usize = 16;
/// Longest attribution (`Author, Work locator` up to the end of the line or the first tag), in bytes: anything
/// longer is prose.
const MAX_ATTRIBUTION: usize = 300;

fn prev_char(s: &str, at: usize) -> Option<char> {
    s[..at].chars().next_back()
}

/// Whether the quote mark `c` at `at` opens a quotation. Straight double quotes and ‘ open only when they do not
/// follow a letter or digit (so `6"` and `it‘s` are not openings).
fn is_opening(raw: &str, at: usize, c: char) -> bool {
    match c {
        '\u{201C}' | '\u{201E}' | '\u{00AB}' => true,
        '"' | '\u{2018}' => prev_char(raw, at).is_none_or(|p| !p.is_alphanumeric()),
        _ => false,
    }
}

/// Closing candidates `(start, len)` in `raw[from..]` for the quotation opened by `c`, in order, at most `max`. For ‘
/// every ’ that is not followed by a letter is a candidate (the others are apostrophes); for the other marks only
/// the first closing mark is.
///
/// Whether a closing exists after a position is monotone: when there is none after `from`, there is none after any
/// later position either, so callers skip every later opening of the same mark (keeping their scans linear).
fn closing_candidates(raw: &str, from: usize, c: char, max: usize) -> Vec<(usize, usize)> {
    let rest = &raw[from..];
    let first = |pred: &dyn Fn(char) -> bool| -> Vec<(usize, usize)> {
        rest.char_indices()
            .find(|&(_, d)| pred(d))
            .map(|(i, d)| (from + i, d.len_utf8()))
            .into_iter()
            .collect()
    };
    match c {
        '"' => first(&|d| d == '"'),
        '\u{201C}' => first(&|d| d == '\u{201D}' || d == '"'),
        '\u{201E}' => first(&|d| d == '\u{201C}' || d == '\u{201D}'),
        '\u{00AB}' => first(&|d| d == '\u{00BB}'),
        '\u{2018}' => {
            let mut out = Vec::new();
            let mut iter = rest.char_indices().peekable();
            while let Some((i, d)) = iter.next() {
                if d == '\u{2019}' && iter.peek().is_none_or(|&(_, n)| !n.is_alphabetic()) {
                    out.push((from + i, d.len_utf8()));
                    if out.len() >= max {
                        break;
                    }
                }
            }
            out
        }
        _ => Vec::new(),
    }
}

/// Closing candidates for an attribution (at most [`MAX_CLOSINGS`]).
fn closings(raw: &str, from: usize, c: char) -> Vec<(usize, usize)> {
    closing_candidates(raw, from, c, MAX_CLOSINGS)
}

/// The first closing of the quotation opened by `c`.
fn first_closing(raw: &str, from: usize, c: char) -> Option<(usize, usize)> {
    closing_candidates(raw, from, c, 1).first().copied()
}

/// Every properly closed quotation (marks included), scanning left to right; quotes inside a quotation are part of
/// it. Linear: once a mark has no closing, its later openings are skipped without scanning.
pub(crate) fn quote_regions(raw: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut unclosed: Vec<char> = Vec::new();
    let mut pos = 0;
    while pos < raw.len() {
        let Some((i, c)) = raw[pos..]
            .char_indices()
            .find(|&(i, c)| !unclosed.contains(&c) && is_opening(raw, pos + i, c))
        else {
            break;
        };
        let open = pos + i;
        let from = open + c.len_utf8();
        match first_closing(raw, from, c) {
            Some((close, len)) => {
                out.push(open..close + len);
                pos = close + len;
            }
            None => {
                unclosed.push(c);
                pos = from;
            }
        }
    }
    out
}

/// Sorts ranges and merges overlapping ones, for [`in_ranges`].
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

/// Whether `at` lies in one of `ranges` (sorted and disjoint, as [`merge_ranges`] returns them).
fn in_ranges(ranges: &[Range<usize>], at: usize) -> bool {
    let i = ranges.partition_point(|r| r.end <= at);
    ranges.get(i).is_some_and(|r| r.start <= at)
}

/// A recognized `"quote" — Author, Work locator`.
#[derive(Clone, Debug)]
struct Attribution {
    /// The quotation, marks included.
    quote: Range<usize>,
    /// The quoted words (trimmed, marks excluded).
    inner: Range<usize>,
    dash: Range<usize>,
    author: Range<usize>,
    work: Option<Range<usize>>,
    locator: Option<Range<usize>>,
}

fn find_attribution(raw: &str, body_start: usize) -> Option<Attribution> {
    // Where the capture's content starts (after the marker and whitespace).
    let content_start = raw
        .get(body_start..)
        .map_or(raw.len(), |s| body_start + (s.len() - s.trim_start().len()));
    let mut openings = 0;
    let mut unclosed: Vec<char> = Vec::new();
    for (i, c) in raw.char_indices() {
        if unclosed.contains(&c) || !is_opening(raw, i, c) {
            continue;
        }
        openings += 1;
        if openings > MAX_OPENINGS {
            return None;
        }
        let from = i + c.len_utf8();
        let candidates = closings(raw, from, c);
        if candidates.is_empty() {
            unclosed.push(c);
            continue;
        }
        // Lenient author rules when the quotation opens the capture.
        let at_start = i == content_start;
        for (close, len) in candidates {
            let inner = trim_range(raw, from..close);
            if inner.is_empty() {
                continue;
            }
            if let Some((dash, author, work, locator)) =
                parse_dash_attribution(raw, close + len, at_start)
            {
                return Some(Attribution {
                    quote: i..close + len,
                    inner,
                    dash,
                    author,
                    work,
                    locator,
                });
            }
        }
    }
    None
}

type AttrParts = (
    Range<usize>,
    Range<usize>,
    Option<Range<usize>>,
    Option<Range<usize>>,
);

/// After a closing quote at `pos`: optional whitespace, a dash, then `Author[, Work][, locator]` up to the end of the
/// line or the first tag.
fn parse_dash_attribution(raw: &str, pos: usize, lenient: bool) -> Option<AttrParts> {
    let after_ws = pos + (raw[pos..].len() - raw[pos..].trim_start().len());
    let rest = &raw[after_ws..];
    let dash_len = ["\u{2014}", "\u{2013}", "\u{2015}", "--", "~", "-"]
        .iter()
        .find(|d| rest.starts_with(*d))
        .map(|d| d.len())?;
    // On the next line a lone hyphen is a list bullet, not an attribution dash.
    if dash_len == 1 && rest.starts_with('-') && raw[pos..after_ws].contains('\n') {
        return None;
    }
    let dash = after_ws..after_ws + dash_len;
    let mut start = dash.end;
    start += raw[start..].len() - raw[start..].trim_start_matches([' ', '\t']).len();
    // Only a bounded window is examined, so each candidate costs O(MAX_ATTRIBUTION) however long the line is.
    let window_end = raw.floor_char_boundary(start.saturating_add(MAX_ATTRIBUTION));
    let line_end = raw[start..window_end].find(['\n', '\r']).map(|i| start + i);
    // The attribution stops at the first tag (an attribution starts with a letter, so a tag cannot open it).
    let tag = find_tags(&raw[start..line_end.unwrap_or(window_end)])
        .first()
        .map(|(span, _)| start + span.start);
    let end = match (tag, line_end) {
        (Some(t), _) => t,
        (None, Some(l)) => l,
        (None, None) if window_end == raw.len() => window_end,
        // Longer than any attribution: prose.
        (None, None) => return None,
    };
    let attr = trim_range_with(raw, start..end, |c| {
        c.is_whitespace() || matches!(c, '.' | ',' | ';' | ':')
    });
    let (author, work, locator) = read_source(raw, attr, lenient)?;
    Some((dash, author, work, locator))
}

type SourceParts = (Range<usize>, Option<Range<usize>>, Option<Range<usize>>);

/// `Author[, Work][, locator]` or `Author (Work, locator)` at `attr`, when its first part can be a name.
pub(crate) fn read_source(raw: &str, attr: Range<usize>, lenient: bool) -> Option<SourceParts> {
    let text = &raw[attr.clone()];
    if !text.starts_with(char::is_alphabetic) {
        return None;
    }

    // `Author (Work, locator)` or `Author, Work, locator`.
    let (author, rest_parts): (Range<usize>, Vec<Range<usize>>) =
        match (text.find('('), text.ends_with(')')) {
            (Some(p), true) => {
                let author = trim_range(raw, attr.start..attr.start + p);
                let inner = attr.start + p + 1..attr.end - 1;
                (author, split_commas(raw, inner))
            }
            _ => {
                let mut parts = split_commas(raw, attr.clone());
                let author = parts.remove(0);
                (author, parts)
            }
        };
    if !is_author(&raw[author.clone()], lenient) {
        return None;
    }
    let rest_parts: Vec<Range<usize>> = rest_parts.into_iter().filter(|r| !r.is_empty()).collect();
    let (work, locator) = match rest_parts.as_slice() {
        [] => (None, None),
        [only] => {
            if is_locator(&raw[only.clone()]) {
                (None, Some(only.clone()))
            } else {
                split_trailing_locator(raw, only.clone())
            }
        }
        [first, .., last] => (Some(first.clone()), Some(rest_parts[1].start..last.end)),
    };
    Some((author, work, locator))
}

/// Splits `range` of `raw` at commas, trimming each part.
fn split_commas(raw: &str, range: Range<usize>) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut start = range.start;
    for (i, c) in raw[range.clone()].char_indices() {
        if c == ',' {
            out.push(trim_range(raw, start..range.start + i));
            start = range.start + i + 1;
        }
    }
    out.push(trim_range(raw, start..range.end));
    out
}

pub(crate) fn trim_range(raw: &str, r: Range<usize>) -> Range<usize> {
    trim_range_with(raw, r, char::is_whitespace)
}

fn trim_range_with(raw: &str, r: Range<usize>, pred: impl Fn(char) -> bool) -> Range<usize> {
    let s = &raw[r.clone()];
    let start = r.start + (s.len() - s.trim_start_matches(&pred).len());
    let end = start + s[start - r.start..].trim_end_matches(&pred).len();
    start..end
}

/// Lowercase name particles ("Leonardo da Vinci", "Simone de Beauvoir").
const NAME_PARTICLES: &[&str] = &[
    "da", "dal", "dalla", "de", "dei", "degli", "del", "della", "dello", "dem", "den", "der",
    "des", "di", "do", "dos", "das", "du", "la", "las", "le", "los", "van", "von", "vom", "zum",
    "zur", "op", "y", "bin", "ibn", "al", "of", "the", "and", "à", "zu", "ten", "ter",
];

/// English stopwords that are also common given names, so capitalized they can be part of a name ("Will Durant",
/// "May Sarton").
const NAME_LIKE_STOPWORDS: &[&str] = &["will", "may"];

/// Subject pronouns of the other supported languages: capitalized, they open a sentence ("Je ne sais pas"), never a
/// name.
const PRONOUNS: &[&str] = &[
    "je", "ich", "yo", "io", "eu", "ik", "nous", "wir", "noi", "wij",
];

/// The stopwords of every supported language: a lowercase one is never part of a name.
static ALL_STOPWORDS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    Lang::ALL
        .iter()
        .flat_map(|l| l.stopwords().iter().copied())
        .collect()
});

/// How one word of a candidate author reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NameWord {
    /// Capitalized ("Seneca", "W.", "d'Alembert").
    Capitalized,
    /// A name particle in any case ("da", "von", "The").
    Particle,
    /// Lowercase, but not a function word ("younger", "proverb").
    Lower,
    /// A pronoun or function word ("I", "not", "to", "Me"): never part of a name.
    Function,
    /// Does not start with a letter ("1st", "(the").
    Other,
}

/// Initials such as "W." or "J.R.R.".
fn is_initials(w: &str) -> bool {
    w.ends_with('.')
        && w.split('.')
            .filter(|p| !p.is_empty())
            .all(|p| p.chars().count() == 1 && p.starts_with(char::is_alphabetic))
}

fn name_word(w: &str) -> NameWord {
    let Some(first) = w.chars().next().filter(|c| c.is_alphabetic()) else {
        return NameWord::Other;
    };
    let bare: String = w
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase()
        .chars()
        .map(|c| if is_apostrophe(c) { '\'' } else { c })
        .collect();
    if NAME_PARTICLES.contains(&bare.as_str()) {
        return NameWord::Particle;
    }
    if first.is_uppercase() {
        let function = !is_initials(w)
            && ((Lang::En.stopword_set().contains(bare.as_str())
                && !NAME_LIKE_STOPWORDS.contains(&bare.as_str()))
                || PRONOUNS.contains(&bare.as_str()));
        return if function {
            NameWord::Function
        } else {
            NameWord::Capitalized
        };
    }
    if ALL_STOPWORDS.contains(bare.as_str()) {
        return NameWord::Function;
    }
    // An elided particle before a capitalized name ("d'Alembert", "dell'Acqua").
    let mut chars = w.chars().skip_while(|c| !is_apostrophe(*c));
    if chars.next().is_some() && chars.next().is_some_and(char::is_uppercase) {
        return NameWord::Capitalized;
    }
    NameWord::Lower
}

/// Whether the text after an attribution dash can be the user-stated author (it becomes `AuthorBasis::UserStated`
/// and feeds the permanent cite key, so prose must not pass, §0.1).
///
/// A name is at most eight words, starts with a letter, has a capitalized word, and every word is capitalized or a
/// particle; pronouns and function words ("I", "not", "to") never pass. In the lenient position (a quotation that
/// opens the capture) a short description that starts with a name also passes: at most five words, the first one
/// capitalized (or a particle before a capitalized word), the others lowercase words that are not function words
/// ("Seneca the younger", "Japanese proverb").
fn is_author(s: &str, lenient: bool) -> bool {
    let words: Vec<&str> = s.split_whitespace().collect();
    if words.is_empty() || words.len() > 8 || !s.starts_with(char::is_alphabetic) {
        return false;
    }
    let kinds: Vec<NameWord> = words.iter().map(|w| name_word(w)).collect();
    if kinds.contains(&NameWord::Function) {
        return false;
    }
    if kinds.contains(&NameWord::Capitalized) && !kinds.contains(&NameWord::Lower) {
        return true;
    }
    let opens_with_name = matches!(
        kinds.as_slice(),
        [NameWord::Capitalized, ..] | [NameWord::Particle, NameWord::Capitalized, ..]
    );
    lenient && words.len() <= 5 && opens_with_name
}

static LOCATOR_LABEL: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^(?:p|pp|pg|page|pages|ch|chap|chapter|sec|sect|section|§|§§|vol|volume|book|bk|letter|ep|epist|epistle|line|lines|l|ll|no|nr|n|fr|frag|fragment|para|par|¶|verse|v|vv|act|sc|scene|canto|part|pt|s|bd|kap|cap|t|tome|livre|lib|liber|art|aph|essay|note|fol|f|ff)\.?$",
    )
    .ok()
});

/// A locator number: digits (with an optional letter, "514a") or roman numerals, joined by `.`, `:`, `,`, `-`, `–`.
static LOCATOR_NUMBER: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r"^(?:\d+[a-z]?|[ivxlcdm]+|[IVXLCDM]+)(?:[.:,\-–](?:\d+[a-z]?|[ivxlcdm]+|[IVXLCDM]+))*\.?$",
    )
    .ok()
});

/// A label glued to its number ("p.12", "ch.3").
static LOCATOR_GLUED: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:p|pp|ch|chap|sec|vol|bk|ep|l|ll|no|nr|fr|v|vv|sc|pt|s|f)\.\d+(?:[.:,\-–]\d+)*\.?$").ok()
});

fn re_match(re: &LazyLock<Option<Regex>>, s: &str) -> bool {
    re.as_ref().is_some_and(|r| r.is_match(s))
}

fn is_label(s: &str) -> bool {
    re_match(&LOCATOR_LABEL, s)
}

/// A number usable on its own: it has a digit or a separator (a bare roman numeral such as the "V" of "Henry V"
/// needs a label in front).
fn is_bare_number(s: &str) -> bool {
    re_match(&LOCATOR_NUMBER, s)
        && s.trim_end_matches('.')
            .contains(|c: char| c.is_ascii_digit() || ".:,-–".contains(c))
}

fn is_locator(s: &str) -> bool {
    let words: Vec<&str> = s.split_whitespace().collect();
    match words.as_slice() {
        [one] => is_bare_number(one) || re_match(&LOCATOR_GLUED, one),
        [label, number] => is_label(label) && re_match(&LOCATOR_NUMBER, number),
        _ => false,
    }
}

/// "Letters 13" -> ("Letters", "13"); "Meditations Book 4" -> ("Meditations", "Book 4"); "Henry V" -> ("Henry V",
/// none).
fn split_trailing_locator(
    raw: &str,
    r: Range<usize>,
) -> (Option<Range<usize>>, Option<Range<usize>>) {
    let s = &raw[r.clone()];
    let words: Vec<Range<usize>> = s
        .split_whitespace()
        .map(|w| {
            let start = w.as_ptr() as usize - s.as_ptr() as usize;
            r.start + start..r.start + start + w.len()
        })
        .collect();
    let n = words.len();
    let word = |i: usize| &raw[words[i].clone()];
    let whole = (Some(r.clone()), None);
    if n < 2 {
        return whole;
    }
    let last = word(n - 1);
    let locator_start = if n >= 3 && is_label(word(n - 2)) && re_match(&LOCATOR_NUMBER, last) {
        n - 2
    } else if is_bare_number(last) || re_match(&LOCATOR_GLUED, last) {
        n - 1
    } else {
        return whole;
    };
    let work = trim_range_with(raw, r.start..words[locator_start].start, |c| {
        c.is_whitespace() || c == ','
    });
    if work.is_empty() {
        return (None, Some(r));
    }
    (Some(work), Some(words[locator_start].start..r.end))
}

// -------------------------------------------------------------------------------------------------------------------
// Tags
// -------------------------------------------------------------------------------------------------------------------

const ZWNJ: char = '\u{200C}';
const ZWJ: char = '\u{200D}';

/// Letters, digits, combining marks (so a decomposed "café" or a Devanagari virama stays inside the tag), joiners,
/// `-` and `_`.
fn is_tag_char(c: char) -> bool {
    c.is_alphanumeric() || is_combining_mark(c) || matches!(c, '_' | '-' | ZWNJ | ZWJ)
}

/// What may come right before the `#` of a tag: whitespace, an opening bracket or an opening quote mark.
fn opens_tag(prev: char) -> bool {
    prev.is_whitespace()
        || matches!(
            prev,
            '(' | '['
                | '{'
                | '"'
                | '\''
                | '\u{201C}'
                | '\u{2018}'
                | '\u{201E}'
                | '\u{00AB}'
                | '\u{2039}'
        )
}

/// Every `#tag`: its span (from `#` to the end of the tag) and its name, NFC-normalized and lowercased.
pub(crate) fn find_tags(raw: &str) -> Vec<(Range<usize>, String)> {
    let mut out = Vec::new();
    for (i, c) in raw.char_indices() {
        if c != '#' || !prev_char(raw, i).is_none_or(opens_tag) {
            continue;
        }
        let rest = &raw[i + 1..];
        let len = rest
            .char_indices()
            .find(|&(_, d)| !is_tag_char(d))
            .map_or(rest.len(), |(j, _)| j);
        let tag = rest[..len].trim_end_matches(['-', '_', ZWNJ, ZWJ]);
        if !tag.chars().any(char::is_alphabetic) {
            continue;
        }
        let name = tag.nfc().collect::<String>().to_lowercase();
        out.push((i..i + 1 + tag.len(), name));
    }
    out
}

// -------------------------------------------------------------------------------------------------------------------
// Heuristics
// -------------------------------------------------------------------------------------------------------------------

/// Local heuristics used before any model runs (quotation marks, attribution dash, "said", question mark...).
///
/// In order: the grammar's kind ([`parse_capture`]); Quote when the text (tags aside) is a quotation, optionally
/// followed by a short attribution, or when a quotation of three or more words comes with a speech verb ("said",
/// "wrote", "according to", and their equivalents in the supported languages); Question when it ends with `?` or
/// opens with `¿`; Reference for links, DOIs, ISBNs and "read:"/"see:"-style pointers; Observation for
/// "noticed"/"overheard"-style openings; Thought otherwise. Never Insight (dialogue harvest only).
#[must_use]
pub fn heuristic_kind(text: &str) -> EntryKind {
    let parsed = parse_capture(text);
    if let Some(k) = parsed.kind {
        return k;
    }
    // The text without its tags.
    let mut body = String::with_capacity(text.len());
    let mut last = 0;
    for chip in parsed
        .chips
        .iter()
        .filter(|c| matches!(c.kind, ChipKind::Tag | ChipKind::Private))
    {
        body.push_str(&text[last..chip.span.start]);
        last = chip.span.end;
    }
    body.push_str(&text[last..]);
    let body = body.trim();
    if body.is_empty() {
        return EntryKind::Thought;
    }
    if is_quotation(body) || is_reported_speech(body) {
        EntryKind::Quote
    } else if is_question(body) {
        EntryKind::Question
    } else if is_reference(body) {
        EntryKind::Reference
    } else if is_observation(body) {
        EntryKind::Observation
    } else {
        EntryKind::Thought
    }
}

pub(crate) fn word_count(s: &str) -> usize {
    s.split_whitespace()
        .filter(|w| w.chars().any(char::is_alphanumeric))
        .count()
}

/// The text opens with a quotation of two or more words and anything after it is punctuation or a short
/// attribution (eight words at most).
fn is_quotation(body: &str) -> bool {
    let Some(first) = body.chars().next() else {
        return false;
    };
    if !is_opening(body, 0, first) {
        return false;
    }
    let from = first.len_utf8();
    let Some(&(close, len)) = closings(body, from, first).last() else {
        return false;
    };
    word_count(&body[from..close]) >= 2 && word_count(&body[close + len..]) <= 8
}

static SPEECH_VERB: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(?:said|says|wrote|writes|asked|asks|remarked|replied|put it|according to|sagte|schrieb|a dit|écrit|dijo|escribió|disse|scrisse|zei|schreef)\b",
    )
    .ok()
});

fn is_reported_speech(body: &str) -> bool {
    re_match(&SPEECH_VERB, body)
        && quote_regions(body).iter().any(|r| {
            let s = &body[r.clone()];
            word_count(s) >= 3
        })
}

fn is_question(body: &str) -> bool {
    let end = body.trim_end_matches(|c: char| {
        c.is_whitespace() || matches!(c, ')' | ']' | '"' | '\u{201D}' | '\u{2019}' | '\u{00BB}')
    });
    end.ends_with(['?', '\u{FF1F}']) || body.starts_with('\u{00BF}')
}

static URL: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?i)\b(?:https?://|www\.)\S+").ok());
static IDENTIFIER: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"(?i)\bdoi:\s*\S+|\b10\.\d{4,9}/\S+|\bisbn(?:-1[03])?:?\s*[\dxX][\d\s-]{8,}").ok()
});

const REFERENCE_OPENINGS: &[&str] = &[
    "read:",
    "to read",
    "read ",
    "see:",
    "see also",
    "watch:",
    "to watch",
    "listen:",
    "book:",
    "paper:",
    "article:",
    "check out",
    "look up",
    "look into",
    "recommended:",
];

fn is_reference(body: &str) -> bool {
    if re_match(&IDENTIFIER, body) {
        return true;
    }
    if let Some(re) = URL.as_ref()
        && re.is_match(body)
    {
        return word_count(&re.replace_all(body, " ")) <= 12;
    }
    let lower = body.to_lowercase();
    REFERENCE_OPENINGS.iter().any(|p| lower.starts_with(p))
}

const OBSERVATION_OPENINGS: &[&str] = &[
    "noticed",
    "i noticed",
    "today i noticed",
    "observed",
    "i observed",
    "overheard",
    "i overheard",
    "observation:",
    "i saw ",
    "today i saw",
    "saw ",
    "spotted",
    "i spotted",
];

fn is_observation(body: &str) -> bool {
    let lower = body.to_lowercase();
    OBSERVATION_OPENINGS.iter().any(|p| lower.starts_with(p))
}

// -------------------------------------------------------------------------------------------------------------------
// Duplicates
// -------------------------------------------------------------------------------------------------------------------

static PUNCT: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"^\p{P}$").ok());

fn is_punctuation(c: char) -> bool {
    let mut buf = [0u8; 4];
    re_match(&PUNCT, c.encode_utf8(&mut buf))
}

/// The duplicate-detection key: NFKC, casefold, collapse whitespace, strip punctuation. Its xxh3 hash is stored as
/// `entries.norm_hash` (§5.1).
///
/// Punctuation (Unicode category P) becomes a space, except an apostrophe or hyphen between two letters or digits,
/// which is removed ("don't" and "dont", "well-being" and "wellbeing" compare equal). Symbols and emoji are kept.
#[must_use]
pub fn normalize_for_dupe(text: &str) -> String {
    let nfkc: String = text.nfkc().collect();
    let folded: String = casefold(&nfkc).nfkc().collect();
    let chars: Vec<char> = folded.chars().collect();
    let mut out = String::with_capacity(folded.len());
    let mut pending_space = false;
    for (i, &c) in chars.iter().enumerate() {
        let separator = if c.is_whitespace() {
            true
        } else if is_punctuation(c) || c == '\u{02BC}' {
            let joiner = matches!(
                c,
                '\'' | '\u{2019}' | '\u{02BC}' | '-' | '\u{2010}' | '\u{2011}'
            ) && i > 0
                && chars[i - 1].is_alphanumeric()
                && chars.get(i + 1).is_some_and(|n| n.is_alphanumeric());
            if joiner {
                continue;
            }
            true
        } else {
            false
        };
        if separator {
            pending_space = !out.is_empty();
        } else {
            if pending_space {
                out.push(' ');
                pending_space = false;
            }
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locator_recognition() {
        for s in [
            "13",
            "p. 12",
            "pp. 12-14",
            "13.4",
            "2:14",
            "I.20",
            "Book IV",
            "ch.3",
            "514a",
            "§ 4",
        ] {
            assert!(is_locator(s), "{s}");
        }
        for s in ["Letters", "V", "Henry V", "Moral Letters", ""] {
            assert!(!is_locator(s), "{s}");
        }
    }

    #[test]
    fn regexes_compile() {
        for re in [
            &LOCATOR_LABEL,
            &LOCATOR_NUMBER,
            &LOCATOR_GLUED,
            &SPEECH_VERB,
            &URL,
            &IDENTIFIER,
            &PUNCT,
        ] {
            assert!(re.is_some());
        }
    }

    #[test]
    fn quote_regions_skip_apostrophes() {
        let s = "He said ‘it’s fine’ and “ok” #x";
        let regions: Vec<&str> = quote_regions(s).into_iter().map(|r| &s[r]).collect();
        assert_eq!(regions, vec!["‘it’s fine’", "“ok”"]);
    }

    #[test]
    fn trim_range_works_on_multibyte() {
        let s = "  “é”  ";
        let r = trim_range(s, 0..s.len());
        assert_eq!(&s[r], "“é”");
    }
}
