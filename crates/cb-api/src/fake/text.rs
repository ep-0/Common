//! Small text helpers for FakeCore: word counts, titles, search terms, citation-key bases, file names, sentence
//! ranges and a deterministic pseudo-random source. Pure functions only.
//!
//! FakeCore keeps its own copy of the citation-key rules (§4.2 `cb_text::cite::base_key`) so it works whatever the
//! state of cb-text; the keys follow the same shape: ASCII-folded, lowercase, `[a-z][a-z0-9-]*`, at most 40 characters.

use uuid::Uuid;

/// Words that never make a citation key or a suggestion match.
const STOPWORDS: &[&str] = &[
    "a", "about", "after", "all", "an", "and", "any", "are", "as", "at", "be", "because", "been",
    "but", "by", "can", "do", "does", "for", "from", "had", "has", "have", "he", "her", "his",
    "how", "i", "if", "in", "into", "is", "it", "its", "me", "more", "most", "my", "no", "not",
    "of", "on", "one", "only", "or", "our", "out", "over", "same", "she", "so", "some", "such",
    "than", "that", "the", "their", "them", "then", "there", "they", "this", "to", "too", "very",
    "was", "we", "were", "what", "when", "which", "who", "why", "will", "with", "you", "your",
];

/// Maximum length of a citation key (§4.2).
const KEY_MAX: usize = 40;

/// Lowercase for case-insensitive comparison and sorting.
pub(super) fn casefold(s: &str) -> String {
    s.to_lowercase()
}

/// Whitespace-separated words.
pub(super) fn word_count(s: &str) -> u32 {
    u32::try_from(s.split_whitespace().count()).unwrap_or(u32::MAX)
}

/// Lowercase alphanumeric terms (apostrophes inside words kept).
pub(super) fn terms(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric() && c != '\'' && c != '’')
        .map(|w| w.trim_matches(|c| c == '\'' || c == '’'))
        .filter(|w| !w.is_empty())
        .map(casefold)
        .collect()
}

/// Terms worth matching on: no stopwords, at least three characters.
pub(super) fn content_terms(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in terms(s) {
        if t.chars().count() >= 3 && !STOPWORDS.contains(&t.as_str()) && !out.contains(&t) {
            out.push(t);
        }
    }
    out
}

/// A short title from the first non-empty line: at most eight words, without Markdown markers, quotation marks or
/// trailing punctuation.
pub(super) fn title_from(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    let line = line.trim_start_matches(|c: char| {
        matches!(c, '#' | '>' | '-' | '*' | '"' | '\'' | '“' | '‘' | '«') || c.is_whitespace()
    });
    let words: Vec<&str> = line.split_whitespace().collect();
    let mut title = words.iter().take(8).copied().collect::<Vec<_>>().join(" ");
    let trimmed_len = title
        .trim_end_matches(|c: char| c.is_ascii_punctuation() || matches!(c, '”' | '’' | '»' | '…'))
        .len();
    title.truncate(trimmed_len);
    if title.is_empty() {
        return "Untitled note".to_owned();
    }
    if words.len() > 8 {
        title.push('…');
    }
    title
}

/// The base of a citation key: author surname, then the work's first significant word (or the title's first two
/// content words), then the locator's digits or the year; absent parts skipped; "note" when nothing is left.
pub(super) fn base_key(
    author: Option<&str>,
    work: Option<&str>,
    locator: Option<&str>,
    year: Option<i32>,
    title: &str,
) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(surname) =
        author.and_then(|a| a.split_whitespace().rev().map(slug).find(|s| !s.is_empty()))
    {
        parts.push(surname);
    }
    match work.filter(|w| !w.trim().is_empty()) {
        Some(w) => parts.extend(significant(w, 1)),
        None => parts.extend(significant(title, 2)),
    }
    let digits = locator.map(digit_runs).filter(|d| !d.is_empty());
    if let Some(d) = digits {
        parts.push(d);
    } else if let Some(y) = year {
        parts.push(y.unsigned_abs().to_string());
    }
    finish_key(&parts.join("-"))
}

/// ASCII-folded lowercase letters and digits of one word.
fn slug(word: &str) -> String {
    let mut out = String::new();
    for c in word.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            out.push(c);
        } else if let Some(folded) = fold(c) {
            out.push_str(folded);
        }
    }
    out
}

/// The first `n` words of `s` that are not stopwords, as slugs.
fn significant(s: &str, n: usize) -> Vec<String> {
    s.split_whitespace()
        .map(slug)
        .filter(|w| !w.is_empty() && !STOPWORDS.contains(&w.as_str()))
        .take(n)
        .collect()
}

/// Digit runs joined with '-' ("4.3" -> "4-3", "Letter 13" -> "13").
fn digit_runs(s: &str) -> String {
    s.split(|c: char| !c.is_ascii_digit())
        .filter(|run| !run.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

/// Normalizes to `[a-z][a-z0-9-]*`, at most 40 characters; "note" (or "note-" + digits) when no letter leads.
fn finish_key(raw: &str) -> String {
    let mut out = String::new();
    for c in raw.chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let mut key = out.trim_matches('-').to_owned();
    if !key.starts_with(|c: char| c.is_ascii_lowercase()) {
        key = if key.is_empty() {
            "note".to_owned()
        } else {
            format!("note-{key}")
        };
    }
    key.truncate(KEY_MAX);
    let trimmed_len = key.trim_end_matches('-').len();
    key.truncate(trimmed_len);
    key
}

/// ASCII folding for the common Latin letters with diacritics (input is already lowercase).
fn fold(c: char) -> Option<&'static str> {
    Some(match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => "a",
        'ç' | 'ć' | 'č' => "c",
        'ď' | 'đ' | 'ð' => "d",
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'ě' => "e",
        'ì' | 'í' | 'î' | 'ï' | 'ī' | 'į' => "i",
        'ł' => "l",
        'ñ' | 'ń' | 'ň' => "n",
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ő' => "o",
        'ŕ' | 'ř' => "r",
        'ś' | 'š' | 'ş' => "s",
        'ß' => "ss",
        'ť' | 'ţ' => "t",
        'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' => "u",
        'ý' | 'ÿ' => "y",
        'ź' | 'ż' | 'ž' => "z",
        'æ' => "ae",
        'œ' => "oe",
        'þ' => "th",
        _ => return None,
    })
}

/// A file or folder name with the characters Windows forbids removed, and the trailing dots and spaces Windows drops;
/// `None` when nothing is left or only dots are (`.`, `..`).
pub(super) fn sanitize_file_name(name: &str) -> Option<String> {
    let cleaned: String = name
        .chars()
        .filter(|c| {
            !matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') && !c.is_control()
        })
        .collect();
    let cleaned = cleaned.trim_start().trim_end_matches(['.', ' ']).trim_end();
    (!cleaned.is_empty() && !cleaned.chars().all(|c| c == '.')).then(|| cleaned.to_owned())
}

/// Byte ranges of the sentences in `text` (ending at `.`, `!`, `?` or `…` followed by whitespace or the end),
/// leading whitespace excluded. Every range falls on char boundaries.
pub(super) fn sentences(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    let mut iter = text.char_indices().peekable();
    while let Some((i, c)) = iter.next() {
        if start.is_none() {
            if c.is_whitespace() {
                continue;
            }
            start = Some(i);
        }
        let ends = matches!(c, '.' | '!' | '?' | '…')
            && iter.peek().is_none_or(|(_, next)| next.is_whitespace());
        if ends && let Some(s) = start.take() {
            out.push((s, i + c.len_utf8()));
        }
    }
    if let Some(s) = start {
        let end = text.trim_end().len();
        if end > s {
            out.push((s, end));
        }
    }
    out
}

/// SplitMix64: a well-mixed hash of `z` (deterministic "randomness" for failures and sample data).
pub(super) fn mix(z: u64) -> u64 {
    let mut z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// A deterministic value in `[0, 1)` for `seed`.
pub(super) fn unit(seed: u64) -> f32 {
    // 24 random bits fit an f32 mantissa exactly.
    let bits = u32::try_from(mix(seed) >> 40).unwrap_or(0);
    bits as f32 / 16_777_216.0
}

/// Folds a UUID into a seed.
pub(super) fn seed_of(id: Uuid, salt: u64) -> u64 {
    let (hi, lo) = id.as_u64_pair();
    mix(hi ^ lo.rotate_left(17) ^ salt)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_key_table() {
        assert_eq!(
            base_key(Some("Seneca"), Some("Letters"), Some("13"), None, "x"),
            "seneca-letters-13"
        );
        assert_eq!(
            base_key(
                Some("Lucius Annaeus Seneca"),
                Some("Moral Letters to Lucilius"),
                Some("Letter 13"),
                None,
                "x"
            ),
            "seneca-moral-13"
        );
        assert_eq!(
            base_key(
                Some("Marcus Aurelius"),
                Some("Meditations"),
                Some("4.3"),
                None,
                ""
            ),
            "aurelius-meditations-4-3"
        );
        assert_eq!(
            base_key(None, None, None, None, "On the shortness of life"),
            "shortness-life"
        );
        assert_eq!(
            base_key(Some("Blaise Pascal"), None, None, Some(1670), "Pensées"),
            "pascal-pensees-1670"
        );
        assert_eq!(
            base_key(Some("Michel de Montaigne"), Some("Essais"), None, None, ""),
            "montaigne-essais"
        );
        assert_eq!(base_key(None, None, None, None, ""), "note");
        assert_eq!(base_key(None, None, Some("13"), None, "?!"), "note-13");
        assert_eq!(
            base_key(Some("Ærøskøbing Ñandú"), None, None, None, ""),
            "nandu"
        );
        assert_eq!(
            base_key(Some("Ærøskøbing Ñandú"), None, None, None, "x"),
            "nandu-x"
        );
        let long = base_key(
            Some("Supercalifragilisticexpialidocious"),
            Some("Antidisestablishmentarianism"),
            Some("12345"),
            None,
            "",
        );
        assert!(long.len() <= 40, "{long}");
        assert!(!long.ends_with('-'));
        for key in [long.as_str(), "seneca-letters-13"] {
            assert!(key.starts_with(|c: char| c.is_ascii_lowercase()));
            assert!(
                key.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
            );
        }
    }

    #[test]
    fn titles_and_terms() {
        assert_eq!(
            title_from("> “We suffer more often in imagination than in reality.”"),
            "We suffer more often in imagination than in…"
        );
        assert_eq!(title_from("Why do I keep notes?"), "Why do I keep notes");
        assert_eq!(title_from("   \n"), "Untitled note");
        assert_eq!(
            terms("Don't PANIC: the river, twice."),
            vec!["don't", "panic", "the", "river", "twice"]
        );
        assert_eq!(
            content_terms("The river and the river runs"),
            vec!["river".to_owned(), "runs".to_owned()]
        );
        assert_eq!(word_count("one  two\nthree"), 3);
    }

    #[test]
    fn sentences_fall_on_char_boundaries() {
        let text = "  Écrire est penser. Is it? Yes… and no";
        let ranges = sentences(text);
        let got: Vec<&str> = ranges.iter().map(|&(s, e)| &text[s..e]).collect();
        assert_eq!(got, vec!["Écrire est penser.", "Is it?", "Yes…", "and no"]);
    }

    #[test]
    fn file_names_and_randomness() {
        assert_eq!(
            sanitize_file_name(" What? A: draft. ").as_deref(),
            Some("What A draft")
        );
        assert_eq!(sanitize_file_name("<>|"), None);
        assert_eq!(sanitize_file_name(". ."), None, "only dots and spaces");
        assert_eq!(sanitize_file_name(".."), None);
        assert_eq!(sanitize_file_name("notes. . ").as_deref(), Some("notes"));
        assert_eq!(sanitize_file_name(".hidden").as_deref(), Some(".hidden"));
        let a = unit(1);
        assert!((0.0..1.0).contains(&a));
        assert_eq!(a, unit(1));
        assert_ne!(unit(1), unit(2));
    }
}
