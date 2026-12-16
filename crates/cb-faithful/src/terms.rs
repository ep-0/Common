//! Protected terms: what a rewrite must keep (§8.5), and the test that a rewrite kept one.
//!
//! A protected term is returned as it is written in the original (a possessive `'s` dropped), so it reads well in
//! the rephrase prompt's `<must_keep>` list. [`term_present`] compares it with a rewrite after folding (case,
//! diacritics, typographic quotes and apostrophes, thousands separators, a possessive `'s`), word by word.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use cb_types::Entity;
use unicode_segmentation::UnicodeSegmentation;

use crate::lexicon::is_german;
use crate::norm::{
    fold, fold_word, fold_words, is_dash, is_double_quote, is_inline_space, is_line_break, lex_key,
    strip_possessive, word_spans,
};
use crate::numbers::{NumValue, Scope, has_digit, number_spans, term_value};

/// Numbers, quoted spans, URLs, `[@keys]`, capitalized names (sentence-initial capitals excluded unless the word is
/// capitalized elsewhere or is an analyzed entity), and analyzed entities.
///
/// Details:
/// - numbers are words with a digit ("1781", "3.14", "1,000", "1990s", "3rd"), with a leading minus sign ("-5") and
///   space-grouped digits ("3 000"); in English also runs of number words ("three", "two hundred and five",
///   "twenty-two", "a dozen", "2 million", "third"), except "one", "first" and "second" on their own ("no one",
///   "at first"). Numbers are compared by value (see `numbers`);
/// - quoted spans are the text inside double quotes of any style (`"…"`, `“…”`, `„…“`, `«…»`, `»…«`) and inside
///   single quotes that are not apostrophes (`‘…’`, `'…'`);
/// - URLs start with `http://`, `https://` or `www.`; trailing punctuation is not part of them;
/// - citation keys come from `cb_text::md::cite_keys` and are returned as `@key`;
/// - names are runs of capitalized words joined by a space or a hyphen ("Marcus Aurelius", "Jean-Paul Sartre"),
///   all-caps acronyms ("UNESCO") and words with an inner capital ("iPhone"). A capitalized stopword or the
///   pronoun "I" is never a name. In German, where every noun is capitalized, only acronyms, inner capitals and
///   entities count. A text that is mostly upper case has no capitalized names;
/// - entities count when their name occurs in the original.
///
/// Terms come in order of first appearance, without duplicates, and a term contained in a longer one (a name
/// inside a quoted span) is left out. Nothing inside a URL or a citation yields another term.
#[must_use]
pub fn protected_terms(original: &str, entities: &[Entity], lang: &str) -> Vec<String> {
    let mut found: Vec<Found> = Vec::new();
    let mut atomic: Vec<Range<usize>> = Vec::new();
    for r in url_spans(original) {
        found.push(Found::atomic(r.start, &original[r.clone()]));
        atomic.push(r);
    }
    for (key, r) in cb_text::md::cite_keys(original) {
        found.push(Found::atomic(r.start, &cite_term(&key)));
        atomic.push(r);
    }
    let free = |r: &Range<usize>| !atomic.iter().any(|a| a.start < r.end && r.start < a.end);
    for r in quoted_spans(original) {
        if free(&r) {
            found.push(Found::words(r.start, &original[r]));
        }
    }
    for span in number_spans(original, lang, Scope::Protect) {
        if free(&span.range) {
            found.push(Found::number(
                span.range.start,
                &original[span.range],
                span.value.as_ref(),
            ));
        }
    }
    for r in name_spans(original, lang) {
        if free(&r) {
            found.push(Found::words(r.start, &original[r]));
        }
    }
    for r in entity_spans(original, entities) {
        found.push(Found::words(r.start, &original[r]));
    }
    finish(found)
}

/// One candidate term.
struct Found {
    start: usize,
    text: String,
    /// Folded words (the identity of the term); for URLs and citation keys the lowercase text.
    key: Vec<String>,
    /// URLs and citation keys: compared as a whole, never contained in another term.
    atomic: bool,
}

impl Found {
    fn atomic(start: usize, text: &str) -> Self {
        Self {
            start,
            text: text.to_owned(),
            key: vec![text.to_lowercase()],
            atomic: true,
        }
    }

    fn words(start: usize, text: &str) -> Self {
        let text = text
            .trim()
            .trim_end_matches([',', ';'])
            .trim_end()
            .to_owned();
        Self {
            start,
            key: fold_words(&text),
            text,
            atomic: false,
        }
    }

    /// A number: a plain word keeps its folded form as its identity (so a number inside a quoted span is contained
    /// in it); a signed, grouped or multi-word number ("-5", "3 000", "two hundred") is identified by its value.
    fn number(start: usize, text: &str, value: Option<&NumValue>) -> Self {
        let mut f = Self::words(start, text);
        let plain =
            f.text.unicode_words().count() == 1 && f.text.starts_with(char::is_alphanumeric);
        if !plain {
            match value {
                Some(NumValue::Cardinal(c)) => f.key = vec![format!("#{c}")],
                Some(NumValue::Ordinal(n)) => f.key = vec![format!("#{n}.")],
                None => {}
            }
        }
        f
    }
}

/// Orders the candidates, drops duplicates (the first occurrence wins) and terms contained in a longer one.
fn finish(mut found: Vec<Found>) -> Vec<String> {
    found.retain(|f| !f.key.is_empty() && !f.text.is_empty());
    found.sort_by_key(|f| f.start);
    let mut seen: HashSet<Vec<String>> = HashSet::new();
    found.retain(|f| seen.insert(f.key.clone()));
    // Where each word occurs in the multi-word terms, to find the terms contained in a longer one.
    let mut index: HashMap<&str, Vec<(usize, usize)>> = HashMap::new();
    for (t, f) in found.iter().enumerate() {
        if f.atomic || f.key.len() < 2 {
            continue;
        }
        for (p, w) in f.key.iter().enumerate() {
            index.entry(w.as_str()).or_default().push((t, p));
        }
    }
    let contained = |t: usize| {
        let key = &found[t].key;
        !found[t].atomic
            && index.get(key[0].as_str()).is_some_and(|occurrences| {
                occurrences.iter().any(|&(u, p)| {
                    let longer = &found[u].key;
                    u != t && longer.len() > key.len() && longer[p..].starts_with(key)
                })
            })
    };
    let keep: Vec<bool> = (0..found.len()).map(|t| !contained(t)).collect();
    drop(index);
    found
        .into_iter()
        .zip(keep)
        .filter_map(|(f, k)| k.then_some(f.text))
        .collect()
}

fn cite_term(key: &str) -> String {
    if key.chars().any(char::is_whitespace) {
        format!("@{{{key}}}")
    } else {
        format!("@{key}")
    }
}

// ---------------------------------------------------------------------------------------------------------------
// URLs
// ---------------------------------------------------------------------------------------------------------------

/// Byte ranges of `http://`, `https://` and `www.` URLs, without trailing punctuation.
pub(crate) fn url_spans(text: &str) -> Vec<Range<usize>> {
    const PREFIXES: [&str; 3] = ["https://", "http://", "www."];
    // ASCII lowercasing keeps every byte offset.
    let lower = text.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut i = 0;
    while i < text.len() {
        let Some((start, prefix)) = PREFIXES
            .iter()
            .filter_map(|p| lower[i..].find(p).map(|off| (i + off, p.len())))
            .min_by_key(|&(start, _)| start)
        else {
            break;
        };
        let boundary = text[..start]
            .chars()
            .next_back()
            .is_none_or(|c| !(c.is_alphanumeric() || matches!(c, '/' | '.' | '@' | '-' | '_')));
        let len = text[start..]
            .find(|c: char| {
                c.is_whitespace()
                    || c.is_control()
                    || matches!(c, '<' | '>' | '`' | '|')
                    || is_double_quote(c)
                    || matches!(c, '\u{2018}' | '\u{2019}')
            })
            .unwrap_or(text.len() - start);
        let end = trim_url_end(text, start, start + len);
        if boundary && end > start + prefix {
            out.push(start..end);
            i = end;
        } else {
            // Every prefix starts with an ASCII letter, so the next byte is a char boundary.
            i = start + 1;
        }
    }
    out
}

/// Drops trailing sentence punctuation and unbalanced closing brackets from a URL candidate.
fn trim_url_end(text: &str, start: usize, mut end: usize) -> usize {
    while let Some(c) = text[start..end].chars().next_back() {
        let url = &text[start..end];
        let unbalanced = |open: char, close: char| {
            c == close && url.matches(close).count() > url.matches(open).count()
        };
        if matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '*')
            || unbalanced('(', ')')
            || unbalanced('[', ']')
            || unbalanced('{', '}')
        {
            end -= c.len_utf8();
        } else {
            break;
        }
    }
    end
}

// ---------------------------------------------------------------------------------------------------------------
// Quoted spans
// ---------------------------------------------------------------------------------------------------------------

/// How an opening quotation mark is closed.
#[derive(Clone, Copy)]
struct Closing {
    marks: &'static [char],
    /// The closing mark may also be an apostrophe: it must not be followed by a letter or digit.
    word_final: bool,
}

/// The closing rule for `c` when it opens a quotation here (`prev` and `next` are the neighbouring chars).
fn opening(c: char, prev: Option<char>, next: Option<char>) -> Option<Closing> {
    let attached = next.is_some_and(|n| !n.is_whitespace());
    let closing = |marks: &'static [char], word_final: bool| Some(Closing { marks, word_final });
    match c {
        // A straight double quote right after a digit is an inch mark.
        '"' if attached && !prev.is_some_and(|p| p.is_ascii_digit()) => closing(&['"'], false),
        '\u{201C}' => closing(&['\u{201D}', '"'], false),
        '\u{201E}' => closing(&['\u{201C}', '\u{201D}', '"'], false),
        '\u{00AB}' => closing(&['\u{00BB}'], false),
        '\u{00BB}' => closing(&['\u{00AB}'], false),
        '\u{2039}' => closing(&['\u{203A}'], false),
        '\u{203A}' => closing(&['\u{2039}'], false),
        '\u{300C}' => closing(&['\u{300D}'], false),
        '\u{300E}' => closing(&['\u{300F}'], false),
        '\u{2018}' if attached => closing(&['\u{2019}'], true),
        '\u{201A}' if attached => closing(&['\u{2018}', '\u{2019}'], true),
        '\'' if next.is_some_and(char::is_alphanumeric)
            && prev.is_none_or(|p| {
                p.is_whitespace() || matches!(p, '(' | '[' | '{') || is_dash(p)
            }) =>
        {
            closing(&['\''], true)
        }
        _ => None,
    }
}

/// Byte ranges of the contents of quotations (without the marks). A quotation ends within its paragraph.
fn quoted_spans(text: &str) -> Vec<Range<usize>> {
    const MAX_CHARS: usize = 2000;
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let (pos, c) = chars[i];
        let prev = i.checked_sub(1).map(|p| chars[p].1);
        let next = chars.get(i + 1).map(|&(_, n)| n);
        if let Some(rule) = opening(c, prev, next)
            && let Some(close) = find_closing(&chars, i + 1, rule, MAX_CHARS)
        {
            let start = pos + c.len_utf8();
            let end = chars[close].0;
            let inner = &text[start..end];
            let lead = inner.len() - inner.trim_start().len();
            let trimmed = inner.trim();
            if trimmed.chars().filter(|c| c.is_alphanumeric()).count() >= 2 {
                out.push(start + lead..start + lead + trimmed.len());
            }
            i = close + 1;
            continue;
        }
        i += 1;
    }
    out
}

fn find_closing(chars: &[(usize, char)], from: usize, rule: Closing, max: usize) -> Option<usize> {
    let mut newline_seen = false;
    for j in from..chars.len().min(from + max) {
        let c = chars[j].1;
        if c == '\n' {
            if newline_seen {
                return None;
            }
            newline_seen = true;
            continue;
        }
        if !c.is_whitespace() {
            newline_seen = false;
        }
        if !rule.marks.contains(&c) {
            continue;
        }
        let prev = chars[j - 1].1;
        let next = chars.get(j + 1).map(|&(_, n)| n);
        if rule.word_final && (next.is_some_and(char::is_alphanumeric) || prev.is_whitespace()) {
            continue;
        }
        if j > from {
            return Some(j);
        }
    }
    None
}

// ---------------------------------------------------------------------------------------------------------------
// Names
// ---------------------------------------------------------------------------------------------------------------

/// Words after which a period does not end a sentence.
const ABBREVIATIONS: [&str; 16] = [
    "mr", "mrs", "ms", "dr", "st", "prof", "sr", "jr", "vs", "cf", "e.g", "i.e", "fr", "hr", "bzw",
    "vgl",
];

/// All-caps words that are not names: note-taking shorthand, and common words written in capitals for emphasis.
/// (Any other all-caps stopword of 4 letters or more is not a name either.)
const NOT_ACRONYMS: [&str; 103] = [
    "ok",
    "okay",
    "imo",
    "imho",
    "til",
    "todo",
    "fyi",
    "nb",
    "ps",
    "pps",
    "btw",
    "tl",
    "dr",
    "tldr",
    "afaik",
    "asap",
    "fwiw",
    "iirc",
    "otoh",
    "tbh",
    "ymmv",
    "aka",
    "idk",
    "irl",
    "lol",
    "omg",
    "pls",
    "thx",
    "eod",
    "wip",
    "faq",
    "diy",
    "etc",
    "ie",
    "eg",
    "vs",
    "am",
    "pm",
    "re",
    "cc",
    "not",
    "no",
    "yes",
    "all",
    "any",
    "and",
    "but",
    "the",
    "too",
    "now",
    "so",
    "why",
    "how",
    "own",
    "one",
    "big",
    "bad",
    "very",
    "really",
    "never",
    "always",
    "must",
    "only",
    "still",
    "just",
    "more",
    "most",
    "much",
    "many",
    "also",
    "even",
    "ever",
    "every",
    "true",
    "false",
    "real",
    "important",
    "huge",
    "again",
    "today",
    "here",
    "there",
    "stop",
    "wait",
    "love",
    "hate",
    "need",
    "want",
    "read",
    "note",
    "done",
    "this",
    "that",
    "what",
    "first",
    "last",
    "best",
    "worst",
    "less",
    "least",
    "nothing",
    "everything",
    "nobody",
];

/// One word with what precedes it.
struct NameTok<'a> {
    range: Range<usize>,
    text: &'a str,
    /// First word of a sentence, a line, a parenthesis or a quotation.
    initial: bool,
    /// Separated from the previous word by spaces only (no line break) or by a single hyphen.
    joined: bool,
    /// Separated from the previous word by a single hyphen ("Jean-Paul").
    hyphenated: bool,
}

fn name_tokens(text: &str) -> Vec<NameTok<'_>> {
    let mut toks: Vec<NameTok<'_>> = Vec::new();
    let mut prev_end = 0;
    for (start, w) in text.unicode_word_indices() {
        let gap = &text[prev_end..start];
        let initial = toks
            .last()
            .is_none_or(|prev| gap_breaks_sentence(gap, prev.text));
        let hyphenated = !toks.is_empty() && (gap == "-" || gap == "\u{2010}");
        let joined =
            hyphenated || (!toks.is_empty() && !gap.is_empty() && gap.chars().all(is_inline_space));
        toks.push(NameTok {
            range: start..start + w.len(),
            text: w,
            initial,
            joined,
            hyphenated,
        });
        prev_end = start + w.len();
    }
    toks
}

/// True when the text between two words starts a new sentence (for capitalization purposes).
fn gap_breaks_sentence(gap: &str, prev_word: &str) -> bool {
    let abbreviation = prev_word.chars().filter(|c| c.is_alphabetic()).count() == 1
        || ABBREVIATIONS.contains(&lex_key(prev_word).as_str());
    if gap.chars().any(|c| {
        matches!(
            c,
            '!' | '?' | '\u{2026}' | ':' | '\u{00BF}' | '\u{00A1}' | '(' | '[' | '{'
        ) || is_line_break(c)
    }) {
        return true;
    }
    if gap.contains('.') && !abbreviation {
        return true;
    }
    // An opening quotation mark right before the word.
    gap.chars().next_back().is_some_and(|c| {
        is_double_quote(c) || matches!(c, '\u{2018}' | '\u{201A}' | '\u{2039}' | '\u{203A}' | '\'')
    })
}

/// Mostly upper case (shouting): capitals say nothing about names.
fn is_shouting(text: &str) -> bool {
    let (mut letters, mut upper) = (0usize, 0usize);
    for c in text.chars().filter(|c| c.is_alphabetic()) {
        letters += 1;
        upper += usize::from(c.is_uppercase());
    }
    letters >= 12 && upper * 10 > letters * 6
}

/// How a word may be a name.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Caps {
    /// Not a name candidate.
    None,
    /// "UNESCO", "iPhone", "McDonald": a name wherever it stands.
    Always,
    /// "Kant": a name unless it starts a sentence (then only if capitalized elsewhere).
    Title,
}

fn caps_of(word: &str, stops: &HashSet<String>, german: bool) -> Caps {
    let letters: Vec<char> = word.chars().filter(|c| c.is_alphabetic()).collect();
    if letters.len() < 2 {
        return Caps::None;
    }
    let key = lex_key(word);
    if key == "i" || key.starts_with("i'") {
        return Caps::None;
    }
    let has_lower = letters.iter().any(|c| c.is_lowercase());
    if !has_lower {
        let common =
            NOT_ACRONYMS.contains(&key.as_str()) || (letters.len() >= 4 && stops.contains(&key));
        return if common || has_digit(word) {
            Caps::None
        } else {
            Caps::Always
        };
    }
    let first_upper = word.chars().next().is_some_and(char::is_uppercase);
    if word.chars().skip(1).any(char::is_uppercase) {
        return Caps::Always;
    }
    let bare = strip_possessive(&key);
    if !first_upper || german || stops.contains(bare) || ABBREVIATIONS.contains(&bare) {
        return Caps::None;
    }
    Caps::Title
}

/// Runs of name words (see [`protected_terms`]).
fn name_spans(text: &str, lang: &str) -> Vec<Range<usize>> {
    if is_shouting(text) {
        return Vec::new();
    }
    let german = is_german(lang);
    let stops: HashSet<String> = cb_text::tokens::stopwords(lang)
        .iter()
        .map(|w| lex_key(w))
        .collect();
    let toks = name_tokens(text);
    let caps: Vec<Caps> = toks
        .iter()
        .map(|t| caps_of(t.text, &stops, german))
        .collect();
    let elsewhere: HashSet<String> = toks
        .iter()
        .zip(&caps)
        .filter(|(t, c)| **c == Caps::Title && !t.initial)
        .map(|(t, _)| fold_word(t.text))
        .collect();
    let is_name = |k: usize| match caps[k] {
        Caps::None => false,
        Caps::Always => true,
        Caps::Title => !toks[k].initial || elsewhere.contains(&fold_word(toks[k].text)),
    };
    let mut out = Vec::new();
    let mut k = 0;
    while k < toks.len() {
        if !is_name(k) {
            k += 1;
            continue;
        }
        // A run ends after a possessive ("Kant's Critique" is two names).
        let possessive = |j: usize| strip_possessive(toks[j].text).len() < toks[j].text.len();
        let mut last = k;
        while last + 1 < toks.len()
            && toks[last + 1].joined
            && is_name(last + 1)
            && !possessive(last)
        {
            last += 1;
        }
        // A hyphenated first name joins even at the start of a sentence ("Jean-Paul Sartre").
        let mut first = k;
        while first > 0
            && toks[first].hyphenated
            && caps[first - 1] == Caps::Title
            && !possessive(first - 1)
        {
            first -= 1;
        }
        let start = toks[first].range.start;
        let end = toks[last].range.start + strip_possessive(toks[last].text).len();
        out.push(start..end);
        k = last + 1;
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------
// Entities
// ---------------------------------------------------------------------------------------------------------------

/// The first occurrence in `text` of each entity name (folded word sequence).
fn entity_spans(text: &str, entities: &[Entity]) -> Vec<Range<usize>> {
    let words = word_spans(text);
    let mut out = Vec::new();
    for e in entities {
        let key = fold_words(&e.name);
        if key.is_empty() || key.len() > words.len() {
            continue;
        }
        let hit = words
            .windows(key.len())
            .find(|w| w.iter().map(|(_, f)| f).eq(key.iter()));
        if let Some(w) = hit
            && let (Some(first), Some(last)) = (w.first(), w.last())
        {
            let last_text = &text[last.0.clone()];
            out.push(first.0.start..last.0.start + strip_possessive(last_text).len());
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------
// Presence in a rewrite
// ---------------------------------------------------------------------------------------------------------------

/// A rewrite prepared for [`term_present`].
pub(crate) struct TextView<'a> {
    raw: &'a str,
    lang: &'a str,
    folded: String,
    words: Vec<String>,
    cite_keys: HashSet<String>,
    /// Normalized URLs and URL-like tokens ("example.org/a").
    urls: HashSet<String>,
    numbers: HashSet<NumValue>,
}

impl<'a> TextView<'a> {
    pub(crate) fn new(raw: &'a str, lang: &'a str) -> Self {
        Self {
            raw,
            lang,
            folded: fold(raw),
            words: fold_words(raw),
            cite_keys: cb_text::md::cite_keys(raw)
                .into_iter()
                .map(|(k, _)| k)
                .collect(),
            urls: url_candidates(raw),
            numbers: number_spans(raw, lang, Scope::All)
                .into_iter()
                .filter_map(|s| s.value)
                .collect(),
        }
    }
}

/// True when the rewrite keeps `term`:
/// - a citation key as a citation of the same key (`[@key]`, or a bare `@key` that is not part of a longer key);
/// - a URL as the same URL, up to its scheme, a `www.`, the case of its host and a trailing slash;
/// - a number by value ("1,000" = "1000" = "one thousand", "2nd" = "second", "-5" != "5"; see `numbers`);
/// - everything else as the same sequence of folded words, where a word may gain or lose a plural or genitive "s" /
///   "es" ("Stoic" = "Stoics", "Hegel" = "Hegels").
pub(crate) fn term_present(term: &str, view: &TextView<'_>) -> bool {
    let t = term.trim();
    if t.is_empty() {
        return true;
    }
    if let Some(key) = t.strip_prefix('@') {
        return match key.strip_prefix('{').and_then(|k| k.strip_suffix('}')) {
            Some(braced) => view.cite_keys.contains(braced) || view.raw.contains(t),
            None => view.cite_keys.contains(key) || bare_cite_present(view.raw, key),
        };
    }
    if is_url(t) {
        return view.urls.contains(&normalize_url(t));
    }
    if let Some(value) = term_value(t, view.lang) {
        return view.numbers.contains(&value);
    }
    let words = fold_words(t);
    if words.is_empty() {
        return view.folded.contains(&fold(t));
    }
    contains_words(&view.words, &words)
}

fn is_url(t: &str) -> bool {
    let lower = t.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("www.")
}

/// `@key` in running text, not inside an e-mail address and not followed by more of a longer key.
fn bare_cite_present(raw: &str, key: &str) -> bool {
    const INNER: &str = ":.#$%&-+?<>~/";
    let needle = format!("@{key}");
    raw.match_indices(&needle).any(|(i, _)| {
        let before_ok = raw[..i]
            .chars()
            .next_back()
            .is_none_or(|c| !(c.is_alphanumeric() || c == '_' || c == '.'));
        let mut after = raw[i + needle.len()..].chars();
        let after_ok = match after.next() {
            None => true,
            Some(c) if c.is_alphanumeric() || c == '_' => false,
            Some(c) if INNER.contains(c) => !after.next().is_some_and(char::is_alphanumeric),
            Some(_) => true,
        };
        before_ok && after_ok
    })
}

/// A URL for comparison: no scheme, no `www.`, the host in lower case (the path keeps its case), no trailing slash.
fn normalize_url(url: &str) -> String {
    let mut rest = url.trim();
    for prefix in ["https://", "http://", "www."] {
        if rest
            .get(..prefix.len())
            .is_some_and(|p| p.eq_ignore_ascii_case(prefix))
        {
            rest = &rest[prefix.len()..];
        }
    }
    let split = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (host, path) = rest.split_at(split);
    let mut out = host.to_lowercase();
    out.push_str(path);
    while out.ends_with('/') {
        out.pop();
    }
    out
}

/// The URLs of a rewrite and its URL-like tokens (a host with a dot, with or without a path), normalized.
fn url_candidates(raw: &str) -> HashSet<String> {
    let mut out: HashSet<String> = url_spans(raw)
        .into_iter()
        .map(|r| normalize_url(&raw[r]))
        .collect();
    let separators = |c: char| {
        c.is_whitespace()
            || is_double_quote(c)
            || matches!(c, '<' | '>' | '`' | '|' | '\u{2018}' | '\u{2019}')
    };
    for token in raw.split(separators) {
        let token = token.trim_start_matches(['(', '[', '{', '\'', '*', '_']);
        let token = &token[..trim_url_end(token, 0, token.len())];
        if token.contains('.') && !token.contains('@') && !token.starts_with('.') {
            out.insert(normalize_url(token));
        }
    }
    out
}

fn contains_words(hay: &[String], needle: &[String]) -> bool {
    needle.len() <= hay.len()
        && hay
            .windows(needle.len())
            .any(|w| w.iter().zip(needle).all(|(a, b)| same_word(a, b)))
}

/// Equal, or equal up to a plural or genitive "s" / "es" on a word of three letters or more.
fn same_word(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let (short, long) = if a.len() < b.len() { (a, b) } else { (b, a) };
    if short.chars().count() < 3 || !short.chars().all(char::is_alphabetic) {
        return false;
    }
    long.strip_prefix(short)
        .is_some_and(|suffix| suffix == "s" || suffix == "es")
}

#[cfg(test)]
mod tests {
    use cb_types::EntityKind;

    use super::*;

    fn terms(text: &str) -> Vec<String> {
        protected_terms(text, &[], "en")
    }

    fn present(term: &str, rewrite: &str) -> bool {
        term_present(term, &TextView::new(rewrite, "en"))
    }

    #[test]
    fn numbers_urls_and_citation_keys() {
        assert_eq!(
            terms(
                "I think Kant published it in 1781 (see https://plato.stanford.edu/entries/kant/.) and [@kant1781, p. 33]."
            ),
            vec![
                "Kant",
                "1781",
                "https://plato.stanford.edu/entries/kant/",
                "@kant1781"
            ]
        );
        assert_eq!(
            terms("It cost 1,000 dollars, or 3.5%."),
            vec!["1,000", "3.5"]
        );
        assert_eq!(
            terms("Read www.example.org, then rest."),
            vec!["www.example.org"]
        );
        assert_eq!(
            terms("See https://en.wikipedia.org/wiki/Stoicism_(philosophy)."),
            vec!["https://en.wikipedia.org/wiki/Stoicism_(philosophy)"]
        );
    }

    #[test]
    fn english_number_words_and_compounds() {
        assert_eq!(terms("I made three mistakes."), vec!["three"]);
        assert_eq!(
            terms("two hundred pages and twenty-two days"),
            vec!["two hundred", "twenty-two"]
        );
        assert_eq!(terms("No one is one of a kind."), Vec::<String>::new());
        assert_eq!(
            terms("At first, the second try was my third."),
            vec!["third"]
        );
        assert_eq!(terms("a dozen eggs at -5 degrees"), vec!["a dozen", "-5"]);
        assert_eq!(
            terms("two cats and two hundred pages"),
            vec!["two", "two hundred"]
        );
        assert_eq!(
            protected_terms("Ich habe drei Fehler gemacht.", &[], "de"),
            Vec::<String>::new()
        );
    }

    #[test]
    fn quoted_spans_of_every_style() {
        assert_eq!(
            terms("He called it “the view from nowhere”, and smiled."),
            vec!["the view from nowhere"]
        );
        assert_eq!(terms("the so-called \"experts\" said"), vec!["experts"]);
        assert_eq!(
            terms("the 'thing in itself' again"),
            vec!["thing in itself"]
        );
        assert_eq!(terms("the ‘good life’ isn’t easy"), vec!["good life"]);
        assert_eq!(
            protected_terms("Il dit « la vie est belle » puis part.", &[], "fr"),
            vec!["la vie est belle"]
        );
        assert_eq!(
            protected_terms("Er sagte „das Leben ist kurz“ und ging.", &[], "de"),
            vec!["das Leben ist kurz"]
        );
        // Apostrophes are not quotation marks.
        assert_eq!(
            terms("It's the students' book, isn't it?"),
            Vec::<String>::new()
        );
        // A 12" record has no quotation.
        assert_eq!(terms("a 12\" record and more"), vec!["12"]);
    }

    #[test]
    fn names_skip_sentence_initial_capitals() {
        assert_eq!(terms("Habits compound slowly."), Vec::<String>::new());
        assert_eq!(terms("Freedom is overrated. Ask Sartre."), vec!["Sartre"]);
        assert_eq!(
            terms("I think Marcus Aurelius was right."),
            vec!["Marcus Aurelius"]
        );
        assert_eq!(
            terms("I read Kant’s Critique of Pure Reason."),
            vec!["Kant", "Critique", "Pure Reason"]
        );
        assert_eq!(
            terms("Jean-Paul Sartre wrote it, said Simone."),
            vec!["Jean-Paul Sartre", "Simone"]
        );
        // Capitalized elsewhere: the sentence-initial occurrence counts too.
        assert_eq!(
            terms("Kant was wrong. Later, Kant changed his mind."),
            vec!["Kant"]
        );
        assert_eq!(
            terms("Hegel thought so. Kant did not. Ask Hegel."),
            vec!["Hegel"]
        );
        // Stopwords, the pronoun and single letters are never names.
        assert_eq!(
            terms("Then I saw The Republic of plan B."),
            vec!["Republic"]
        );
        assert_eq!(
            terms("Dr. Johnson and St. Augustine"),
            vec!["Johnson", "Augustine"]
        );
        assert_eq!(terms("e.g. Hume"), vec!["Hume"]);
    }

    #[test]
    fn acronyms_and_inner_capitals_anywhere() {
        assert_eq!(
            terms("NASA and the iPhone changed it."),
            vec!["NASA", "iPhone"]
        );
        assert_eq!(terms("OK, fine."), Vec::<String>::new());
        assert_eq!(
            terms("I DO NOT AGREE WITH THIS AT ALL"),
            Vec::<String>::new()
        );
    }

    #[test]
    fn german_capitals_are_nouns() {
        assert_eq!(
            protected_terms("Die Freiheit ist bei Kant ein Postulat der UNO.", &[], "de"),
            vec!["UNO"]
        );
        let kant = Entity {
            name: "Kant".into(),
            kind: EntityKind::Person,
        };
        assert_eq!(
            protected_terms("Die Freiheit ist bei Kant ein Postulat.", &[kant], "de"),
            vec!["Kant"]
        );
    }

    #[test]
    fn entities_protect_sentence_initial_names_and_concepts() {
        let entities = [
            Entity {
                name: "Nietzsche".into(),
                kind: EntityKind::Person,
            },
            Entity {
                name: "eternal recurrence".into(),
                kind: EntityKind::Concept,
            },
            Entity {
                name: "Zarathustra".into(),
                kind: EntityKind::Work,
            },
        ];
        assert_eq!(
            protected_terms("Nietzsche’s eternal recurrence is a test.", &entities, "en"),
            vec!["Nietzsche", "eternal recurrence"]
        );
    }

    #[test]
    fn contained_terms_are_dropped() {
        assert_eq!(
            terms("He wrote “Kant died in 1804” on the wall."),
            vec!["Kant died in 1804"]
        );
        assert_eq!(terms("Kant, Kant and kant."), vec!["Kant"]);
    }

    #[test]
    fn presence_is_folded() {
        assert!(present("Kant", "kant's view"));
        assert!(present("Marcus Aurelius", "Marcus-Aurelius"));
        assert!(!present("Marcus Aurelius", "Aurelius, Marcus"));
        assert!(present("Schrödinger", "schrodinger"));
        assert!(present("1,000", "1000 dollars"));
        assert!(!present("1781", "1871"));
        assert!(present("three", "3 mistakes"));
        assert!(present("3", "three mistakes"));
        assert!(!present("3", "4 mistakes"));
        assert!(present("Stoic", "the Stoics"));
        assert!(present("Hegels", "Hegel"));
        assert!(!present("Kant", "Kantian"));
        assert!(present(
            "the view from nowhere",
            "a “view from nowhere”? The view from nowhere."
        ));
        assert!(present("@kant1781", "as argued [@kant1781]"));
        assert!(!present("@kant1781", "as argued [@hume1739]"));
        assert!(present("https://Example.org/a/", "see example.org/a"));
        assert!(!present("https://example.org/a", "see example.org/b"));
        assert!(present("", "anything"));
    }

    #[test]
    fn urls_and_citation_keys_must_be_the_same() {
        let kant = "https://plato.stanford.edu/entries/kant/";
        assert!(present(
            kant,
            "see (https://plato.stanford.edu/entries/kant)."
        ));
        assert!(present(
            kant,
            "see <http://www.Plato.Stanford.edu/entries/kant/>"
        ));
        assert!(!present(
            kant,
            "see https://plato.stanford.edu/entries/kant-moral/"
        ));
        assert!(!present(
            kant,
            "see https://plato.stanford.edu/entries/Kant/"
        ));
        assert!(present("@kant1781", "as @kant1781 argues"));
        assert!(present("@kant1781", "as @kant1781: argues"));
        assert!(!present("@kant1781", "the claim [@kant17810]"));
        assert!(!present("@kant1781", "as @kant1781b argues"));
        assert!(!present("@kant1781", "mail me@kant1781 now"));
        assert!(present("@{Kant 1781}", "the claim [@{Kant 1781}, p. 3]"));
    }

    #[test]
    fn numbers_are_compared_by_value() {
        assert!(present("two hundred", "200 pages"));
        assert!(present("200", "two hundred pages"));
        assert!(!present("two hundred", "a few pages"));
        assert!(present("2nd", "the second time"));
        assert!(!present("2nd", "the 2 times"));
        assert!(present("-5", "\u{2212}5 degrees"));
        assert!(!present("-5", "5 degrees"));
        assert!(present("a dozen", "12 eggs"));
        assert!(present("1990s", "the 1990s"));
        let de = |term: &str, rewrite: &str| term_present(term, &TextView::new(rewrite, "de"));
        assert!(de("1.000", "1000 Seiten"));
        assert!(de("3,5", "3,50 Euro"));
        assert!(!de("3,5", "35 Euro"));
        let fr = |term: &str, rewrite: &str| term_present(term, &TextView::new(rewrite, "fr"));
        assert!(fr("3 000", "3000 ans"));
        assert_eq!(
            protected_terms("Il y a 3 000 ans.", &[], "fr"),
            vec!["3 000"]
        );
    }
}
