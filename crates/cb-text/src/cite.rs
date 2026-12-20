//! Citation-key bases (§4.2). cb-store makes them unique and stores each key once; cb-docs never generates keys.

use std::collections::HashSet;
use std::sync::LazyLock;

use unicode_segmentation::UnicodeSegmentation;

use crate::fold::{ascii_fold, is_apostrophe};
use crate::lang::Lang;

/// Longest key base, in bytes (all ASCII).
const MAX_LEN: usize = 40;

/// The base of a stable citation key (cb-store adds "-2", "-3", ... on collision and stores it once): ASCII-folded,
/// lowercase, `[a-z][a-z0-9-]*`, at most 40 characters: author surname, then the work's first significant word (or
/// the title's first two content words), then the locator's digits or the year; absent parts are skipped; "note"
/// if nothing is left. ("Seneca", "Letters", "13") -> "seneca-letters-13". Pandoc-compatible.
///
/// Details:
/// - The surname is the part before a comma ("Beauvoir, Simone de"), else the last name word, ignoring suffixes
///   such as "Jr." and anything after "and", "&", ";" or "et al." (the first author counts). A comma followed only
///   by suffixes does not invert the name ("Martin Luther King, Jr." -> "king").
/// - Greek and Cyrillic letters are transliterated; other scripts without an ASCII form are dropped.
/// - The work's first significant word skips leading articles and short prepositions ("On the Shortness of Life" ->
///   "shortness"), elided ones included ("L'Étranger" -> "etranger", "Dell'arte" -> "arte"); the title's content
///   words skip stopwords (falling back to its first words).
/// - The locator's digit groups are joined with `-` ("pp. 12–14" -> "12-14"); without digits the year is used.
/// - A base that would start with a digit gets a `note-` prefix ("1984" -> "note-1984").
#[must_use]
pub fn base_key(
    author: Option<&str>,
    work: Option<&str>,
    locator: Option<&str>,
    year: Option<i32>,
    title: &str,
) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(s) = author.and_then(surname) {
        parts.push(s);
    }
    match work.and_then(first_significant_word) {
        Some(w) => parts.push(w),
        None => parts.extend(title_words(title, 2)),
    }
    // The numbers in a web address say nothing.
    let digits = locator.filter(|l| !l.contains("://")).map(locator_digits).unwrap_or_default();
    if !digits.is_empty() {
        parts.push(digits);
    } else if let Some(y) = year {
        parts.push(y.unsigned_abs().to_string());
    }
    let joined = slug(&parts.join("-"));
    if joined.is_empty() {
        return "note".to_owned();
    }
    let key = if joined.starts_with(|c: char| c.is_ascii_lowercase()) {
        joined
    } else {
        format!("note-{joined}")
    };
    truncate_key(&key)
}

/// Cuts a key to [`MAX_LEN`] bytes without leaving a trailing `-`.
fn truncate_key(key: &str) -> String {
    let cut = &key[..key.len().min(MAX_LEN)];
    cut.trim_end_matches('-').to_owned()
}

/// ASCII-folds and reduces to `[a-z0-9-]`: whitespace, `-`, `_`, `.` and `/` become `-`, other characters are
/// dropped; runs of `-` collapse and edge dashes are trimmed.
fn slug(s: &str) -> String {
    let folded = ascii_fold(s);
    let mut out = String::with_capacity(folded.len());
    for c in folded.chars() {
        let mapped = match c {
            'a'..='z' | '0'..='9' => Some(c),
            c if c.is_ascii_whitespace() => Some('-'),
            '-' | '_' | '.' | '/' => Some('-'),
            _ => None,
        };
        if let Some(m) = mapped {
            if m == '-' && (out.is_empty() || out.ends_with('-')) {
                continue;
            }
            out.push(m);
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

/// Name suffixes that are never a surname.
const NAME_SUFFIXES: &[&str] = &["jr", "sr", "ii", "iii", "iv", "phd", "md", "esq"];

fn is_name_suffix(word: &str) -> bool {
    let bare = word
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase();
    NAME_SUFFIXES.contains(&bare.as_str())
}

/// The last word of a name that is not a suffix ("Martin Luther King Jr." -> "King").
fn last_name_word(name: &str) -> &str {
    name.split_whitespace()
        .rev()
        .find(|w| {
            !is_name_suffix(w)
                && w.trim_matches(|c: char| !c.is_alphanumeric())
                    .chars()
                    .any(char::is_alphabetic)
        })
        .unwrap_or("")
}

fn surname(author: &str) -> Option<String> {
    // First author only. ASCII lowercasing keeps byte offsets, and every separator is ASCII.
    let lower = author.to_ascii_lowercase();
    let end = [
        " and ", " & ", ";", " et al", " und ", " et ", " e ", " en ",
    ]
    .iter()
    .filter_map(|sep| lower.find(sep))
    .min()
    .unwrap_or(author.len());
    let first = author[..end].trim();
    // Parenthetical remarks ("Seneca (the Younger)") are not part of the name.
    let first = first.split('(').next().unwrap_or("").trim();
    let candidate = match first.split_once(',') {
        // "Martin Luther King, Jr.": only suffixes after the comma, so the name is not inverted.
        Some((before, after))
            if after.split(',').all(|part| {
                let mut words = part.split_whitespace().peekable();
                words.peek().is_some() && words.all(is_name_suffix)
            }) =>
        {
            last_name_word(before)
        }
        // "Beauvoir, Simone de" and "King, Martin Luther, Jr.": the surname comes first.
        Some((before, _)) => before.trim(),
        None => last_name_word(first),
    };
    let s = slug(&candidate.replace(['\'', '\u{2019}'], ""));
    (!s.is_empty()).then_some(s)
}

/// Articles and short prepositions skipped at the start of a work title, in the seven supported languages.
static TITLE_ARTICLES: &[&str] = &[
    "a", "an", "the", "on", "of", "to", "in", "for", "and", "at", "by", "from", "with", "about",
    "le", "la", "les", "l", "un", "une", "des", "du", "de", "d", "der", "die", "das", "dem", "den",
    "ein", "eine", "einen", "über", "el", "los", "las", "lo", "il", "gli", "i", "o", "os", "as",
    "um", "uma", "het", "een", "van", "von", "zu", "sur", "sobre", "sul", "della", "del",
];

static ARTICLE_SET: LazyLock<HashSet<&'static str>> =
    LazyLock::new(|| TITLE_ARTICLES.iter().copied().collect());

/// Stopwords for entry titles: English stopwords plus the articles above.
static TITLE_STOP_SET: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    Lang::En
        .stopwords()
        .iter()
        .chain(TITLE_ARTICLES)
        .copied()
        .collect()
});

/// Elided articles and article-preposition fusions of French, Italian and Portuguese titles (written without their
/// apostrophe). Word segmentation keeps "L'Étranger" as one word, so they are cut off before the word is used.
/// Elided pronouns and conjunctions ("J'accuse", "Qu'est-ce que...") are part of the word and stay.
const ELIDED_ARTICLES: &[&str] = &[
    "l", "d", "un", "gl", "all", "dall", "dell", "nell", "sull", "agl", "dagl", "degl", "negl",
    "sugl",
];

/// A word without a leading elided article ("L'Étranger" -> "Étranger", "Dell'arte" -> "arte").
fn strip_elided_article(word: &str) -> &str {
    let Some((i, apostrophe)) = word.char_indices().find(|&(_, c)| is_apostrophe(c)) else {
        return word;
    };
    let rest = &word[i + apostrophe.len_utf8()..];
    if rest.starts_with(char::is_alphabetic)
        && ELIDED_ARTICLES.contains(&word[..i].to_lowercase().as_str())
    {
        rest
    } else {
        word
    }
}

fn first_significant_word(work: &str) -> Option<String> {
    work.unicode_words()
        .map(strip_elided_article)
        .filter(|w| !ARTICLE_SET.contains(w.to_lowercase().as_str()))
        .map(slug)
        .find(|s| !s.is_empty())
}

fn title_words(title: &str, n: usize) -> Vec<String> {
    let words: Vec<&str> = title.unicode_words().map(strip_elided_article).collect();
    let content: Vec<String> = words
        .iter()
        .filter(|w| !TITLE_STOP_SET.contains(w.to_lowercase().replace('\u{2019}', "'").as_str()))
        .map(|w| slug(w))
        .filter(|s| !s.is_empty())
        .take(n)
        .collect();
    if !content.is_empty() {
        return content;
    }
    words
        .iter()
        .map(|w| slug(w))
        .filter(|s| !s.is_empty())
        .take(n)
        .collect()
}

/// The ASCII digit groups of a locator joined with `-`.
fn locator_digits(locator: &str) -> String {
    locator
        .split(|c: char| !c.is_ascii_digit())
        .filter(|g| !g.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

/// The cite keys in the label of a footnote. A note that cites a work has its key as the label
/// (`[^seneca-letters-13]`), one that cites several has all of them (`a+b`), and a second note with the same label gets
/// `.2` after it, so a note still says what it cites when it is moved to another essay. Numbers are no keys.
pub fn label_keys(label: &str) -> impl Iterator<Item = &str> {
    let base = match label.rsplit_once('.') {
        Some((base, n)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => base,
        _ => label,
    };
    base.split('+').filter(|k| k.starts_with(|c: char| c.is_ascii_lowercase()))
}

/// The key of the `n`th book cited with this base: `aristotle-metaphysics_b`, then `_b2`. Like the keys of readings
/// (`_r`) they have a `_`, which no key of a note has.
#[must_use]
pub fn book_key(base: &str, n: u32) -> String {
    if n <= 1 { format!("{base}_b") } else { format!("{base}_b{n}") }
}

/// Whether a key is that of a book read beside the essay.
#[must_use]
pub fn is_book_key(key: &str) -> bool {
    key.rsplit_once("_b").is_some_and(|(base, n)| !base.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn labels_say_what_a_note_cites() {
        let keys = |l| super::label_keys(l).collect::<Vec<_>>().join(" ");
        assert_eq!(keys("seneca-letters-13"), "seneca-letters-13");
        assert_eq!(keys("seneca-letters-13.2"), "seneca-letters-13");
        assert_eq!(keys("kant-critique+hume-treatise.12"), "kant-critique hume-treatise");
        assert_eq!(keys("12") + &keys("3.4") + &keys("*"), "");
    }

    #[test]
    fn the_keys_of_books_are_told_apart() {
        assert_eq!((super::book_key("plato-republic", 1), super::book_key("plato-republic", 2)), ("plato-republic_b".into(), "plato-republic_b2".into()));
        assert!(super::is_book_key("plato-republic_b") && super::is_book_key("plato-republic_b12"));
        assert!(!super::is_book_key("plato-republic_r") && !super::is_book_key("plato-republic") && !super::is_book_key("_b"));
        assert!(!super::is_book_key("plato-republic_bx"));
    }

    use super::*;

    #[test]
    fn slug_reduces_to_key_alphabet() {
        assert_eq!(slug("Merleau-Ponty"), "merleau-ponty");
        assert_eq!(slug("  a -- b  "), "a-b");
        assert_eq!(slug("Ça va?"), "ca-va");
        assert_eq!(slug("!!!"), "");
    }

    #[test]
    fn surname_rules() {
        assert_eq!(surname("Seneca").as_deref(), Some("seneca"));
        assert_eq!(surname("Marcus Aurelius").as_deref(), Some("aurelius"));
        assert_eq!(surname("Martin Luther King Jr.").as_deref(), Some("king"));
        assert_eq!(surname("Beauvoir, Simone de").as_deref(), Some("beauvoir"));
        assert_eq!(surname("Deleuze and Guattari").as_deref(), Some("deleuze"));
        assert_eq!(surname("Seneca (the Younger)").as_deref(), Some("seneca"));
        assert_eq!(surname("Flannery O'Connor").as_deref(), Some("oconnor"));
        assert_eq!(surname("   ").as_deref(), None);
    }

    #[test]
    fn locator_digit_groups() {
        assert_eq!(locator_digits("13"), "13");
        assert_eq!(locator_digits("pp. 12–14"), "12-14");
        assert_eq!(locator_digits("I.20"), "20");
        assert_eq!(locator_digits("Preface"), "");
    }
}
