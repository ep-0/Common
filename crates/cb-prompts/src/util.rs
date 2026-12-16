//! Small, pure text helpers shared by the prompt builders and the validators.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::ops::Range;

use cb_text::tokens;

/// The languages with stopword lists and faithfulness lexicons (§4.9), in tie-break order for [`guess_lang`].
pub(crate) const LEXICON_LANGS: [&str; 7] = ["en", "de", "fr", "es", "it", "pt", "nl"];

/// Quotation marks that may wrap a quotation or a title (double and guillemet forms).
const DOUBLE_QUOTES: [char; 8] = [
    '"', '\u{201C}', '\u{201D}', '\u{201E}', '\u{201F}', '\u{00AB}', '\u{00BB}', '\u{2033}',
];
/// Single quotation marks; stripped only in pairs, because `’` is also an apostrophe.
const SINGLE_QUOTES: [char; 5] = ['\'', '\u{2018}', '\u{2019}', '\u{2039}', '\u{203A}'];
/// Dashes that introduce an attribution.
pub(crate) const DASHES: [char; 5] = ['\u{2014}', '\u{2013}', '\u{2015}', '-', '~'];

/// `<tag>\n{text}\n</tag>`, with any closing tag of the same name inside `text` broken, so data cannot end its own
/// block early (§8.2 rule 5).
pub(crate) fn data_block(tag: &str, text: &str) -> String {
    format!("<{tag}>\n{}\n</{tag}>", neutralize(text, tag))
}

/// `<tag>{text}</tag>` on one line (whitespace collapsed).
pub(crate) fn inline_block(tag: &str, text: &str) -> String {
    format!("<{tag}>{}</{tag}>", neutralize(&one_line(text), tag))
}

/// Replaces every `</tag` (ASCII case-insensitive) in `text` with `<\/tag`; everything else is copied unchanged.
pub(crate) fn neutralize<'a>(text: &'a str, tag: &str) -> Cow<'a, str> {
    let needle = format!("</{}", tag.to_ascii_lowercase());
    // ASCII lowercasing keeps every byte offset, so offsets found in `lower` index `text`.
    let lower = text.to_ascii_lowercase();
    if !lower.contains(&needle) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len() + 8);
    let mut last = 0;
    for (i, _) in lower.match_indices(&needle) {
        out.push_str(&text[last..i]);
        out.push_str("<\\/");
        last = i + 2;
    }
    out.push_str(&text[last..]);
    Cow::Owned(out)
}

/// Collapses every run of whitespace (newlines included) to one space and trims.
pub(crate) fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Number of whitespace-separated words.
pub(crate) fn word_count(s: &str) -> usize {
    s.split_whitespace().count()
}

/// The prefix of `s` that ends with its `n`th whitespace-separated word (all of `s`, trimmed, when it has fewer).
pub(crate) fn word_prefix(s: &str, n: usize) -> &str {
    if n == 0 {
        return "";
    }
    let mut words = 0;
    let mut in_word = false;
    for (i, c) in s.char_indices() {
        if c.is_whitespace() {
            if in_word {
                in_word = false;
                if words == n {
                    return &s[..i];
                }
            }
        } else if !in_word {
            in_word = true;
            words += 1;
        }
    }
    s.trim_end()
}

/// Clips `s` (already one line) to at most `max` characters, cutting at the last word boundary that fits (or mid-word
/// when one word is longer than `max`), without trailing punctuation-only remnants. Appends `…` when `ellipsis`.
pub(crate) fn clip(s: &str, max: usize, ellipsis: bool) -> String {
    if s.chars().count() <= max {
        return s.to_owned();
    }
    let budget = if ellipsis { max.saturating_sub(1) } else { max };
    let cut = s.char_indices().nth(budget).map_or(s.len(), |(i, _)| i);
    let head = &s[..cut];
    let at_boundary = s[cut..].starts_with(char::is_whitespace);
    let head = if at_boundary {
        head
    } else {
        match head.rfind(char::is_whitespace) {
            Some(ws) if ws > 0 => &head[..ws],
            _ => head,
        }
    };
    let head =
        head.trim_end_matches(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | ':' | '-'));
    if ellipsis {
        format!("{head}\u{2026}")
    } else {
        head.to_owned()
    }
}

/// The first sentence of `s` (trimmed): up to the first `.`, `!`, `?` or `…` followed by whitespace or the end, or
/// up to the first line break, whichever comes first. Initials ("M.") and a few abbreviations do not end a sentence.
pub(crate) fn first_sentence(s: &str) -> &str {
    let s = s.trim();
    let mut chars = s.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if c == '\n' {
            return s[..i].trim_end();
        }
        if !matches!(c, '.' | '!' | '?' | '\u{2026}') {
            continue;
        }
        let end = i + c.len_utf8();
        let next = chars.peek().map(|&(_, n)| n);
        let boundary = next.is_none_or(char::is_whitespace);
        if !boundary {
            continue;
        }
        if c == '.' && is_abbreviation(&s[..i]) {
            continue;
        }
        // Keep closing quotes or brackets that follow the terminator out of it: "...end." is the sentence.
        return &s[..end];
    }
    s
}

/// True when the word ending at the end of `before` is an initial or a common abbreviation (so a following `.` does
/// not end a sentence).
fn is_abbreviation(before: &str) -> bool {
    let word = before
        .rsplit(|c: char| c.is_whitespace() || c == '(')
        .next()
        .unwrap_or("");
    let letters = word.chars().filter(|c| c.is_alphabetic()).count();
    if letters == 1 && word.chars().next().is_some_and(char::is_uppercase) {
        return true;
    }
    matches!(
        word.to_lowercase().as_str(),
        "e.g"
            | "i.e"
            | "cf"
            | "vs"
            | "mr"
            | "mrs"
            | "ms"
            | "dr"
            | "st"
            | "prof"
            | "etc"
            | "p"
            | "pp"
            | "ch"
            | "vol"
    )
}

/// The byte range of `s` without surrounding whitespace and outer quotation marks: double quotes and guillemets on
/// either side, single quotes only as a matched pair (a final `’` is often an apostrophe).
pub(crate) fn unquoted_range(s: &str) -> Range<usize> {
    let mut start = 0;
    let mut end = s.len();
    loop {
        let inner = &s[start..end];
        let trimmed_start = inner.len() - inner.trim_start().len();
        let trimmed_end = inner.trim_end().len();
        let (a, b) = (start + trimmed_start, start + trimmed_end);
        if a >= b {
            return a..a;
        }
        let inner = &s[a..b];
        let first = inner.chars().next();
        let last = inner.chars().next_back();
        let (Some(first), Some(last)) = (first, last) else {
            return a..b;
        };
        let lead = DOUBLE_QUOTES.contains(&first);
        let tail = DOUBLE_QUOTES.contains(&last);
        let pair = inner.chars().count() >= 2
            && SINGLE_QUOTES.contains(&first)
            && SINGLE_QUOTES.contains(&last);
        if !(lead || tail || pair) {
            return a..b;
        }
        start = if lead || pair {
            a + first.len_utf8()
        } else {
            a
        };
        end = if tail || pair { b - last.len_utf8() } else { b };
        if start >= end {
            return start..start;
        }
    }
}

/// The trimmed text between a double quotation mark (or guillemet) at the very start and one at the very end of `s`,
/// when `s` is wrapped as a whole: no other double quotation mark inside (`"a" and "b"` is not wrapped). `None`
/// otherwise.
pub(crate) fn wrapped_inner(s: &str) -> Option<&str> {
    let mut chars = s.chars();
    let first = chars.next()?;
    let last = chars.next_back()?;
    if !(DOUBLE_QUOTES.contains(&first) && DOUBLE_QUOTES.contains(&last)) {
        return None;
    }
    let inner = &s[first.len_utf8()..s.len() - last.len_utf8()];
    if inner.contains(DOUBLE_QUOTES) {
        return None;
    }
    Some(inner.trim())
}

/// True when `s` ends with sentence-final punctuation (`.`, `!`, `?`, `…`), closing quotes and brackets aside.
pub(crate) fn ends_sentence(s: &str) -> bool {
    s.trim_end()
        .trim_end_matches(|c: char| {
            DOUBLE_QUOTES.contains(&c) || SINGLE_QUOTES.contains(&c) || matches!(c, ')' | ']')
        })
        .ends_with(['.', '!', '?', '\u{2026}'])
}

/// `s` (one line) with a final period added when it does not already end a sentence; empty stays empty.
pub(crate) fn as_sentence(s: &str) -> String {
    let s = one_line(s);
    if s.is_empty() || ends_sentence(&s) {
        s
    } else {
        format!("{}.", s.trim_end_matches([',', ';', ':']))
    }
}

/// The sentences of `s` in order (each trimmed, via [`first_sentence`]), at most `max`.
pub(crate) fn sentences(s: &str, max: usize) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = s.trim();
    while !rest.is_empty() && out.len() < max {
        let first = first_sentence(rest);
        if first.is_empty() {
            break;
        }
        out.push(first);
        // `first` is a prefix of `rest` (both trimmed from the same start).
        rest = rest[first.len()..].trim_start();
    }
    out
}

/// Removes quotation marks anywhere in `s` (titles carry none).
pub(crate) fn without_double_quotes(s: &str) -> String {
    s.chars().filter(|c| !DOUBLE_QUOTES.contains(c)).collect()
}

/// The most likely of the seven lexicon languages, by stopword hits (ties and no hits: English).
pub(crate) fn guess_lang(text: &str) -> &'static str {
    let words: Vec<String> = tokens::words(text)
        .into_iter()
        .map(str::to_lowercase)
        .collect();
    let mut best = ("en", 0usize);
    for lang in LEXICON_LANGS {
        let stops = tokens::stopwords(lang);
        let hits = words.iter().filter(|w| stops.contains(&w.as_str())).count();
        if hits > best.1 {
            best = (lang, hits);
        }
    }
    best.0
}

/// `lang` when it has a lexicon, else the language guessed from `text`.
pub(crate) fn lexicon_lang<'a>(lang: &'a str, text: &str) -> &'a str {
    if LEXICON_LANGS.contains(&lang) {
        lang
    } else {
        guess_lang(text)
    }
}

/// The set of content words (lowercase, stopwords removed, lightly stemmed) of `text`.
pub(crate) fn content_set(text: &str, lang: &str) -> BTreeSet<String> {
    tokens::content_words(text, lang).into_iter().collect()
}

/// Jaccard similarity of two sets (1.0 for two empty sets).
pub(crate) fn jaccard(a: &BTreeSet<String>, b: &BTreeSet<String>) -> f32 {
    let union = a.union(b).count();
    if union == 0 {
        return 1.0;
    }
    let inter = a.intersection(b).count();
    inter as f32 / union as f32
}

/// Drops a trailing `<guide>…</guide>` (and the blank line before it) from a user turn's sent text, so prompts that
/// quote a dialogue show what the author wrote, not the app's notes.
pub(crate) fn strip_guide(text: &str) -> &str {
    let trimmed = text.trim_end();
    if !trimmed.ends_with("</guide>") {
        return text;
    }
    match trimmed.rfind("<guide>") {
        Some(i) => trimmed[..i].trim_end(),
        None => text,
    }
}

/// Lowercase ASCII-ish attribute value: keeps letters, digits, `_` and `-`, maps anything else to `_`.
pub(crate) fn attr_value(s: &str) -> String {
    let v: String = s
        .trim()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    if v.is_empty() { "none".to_owned() } else { v }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_block_breaks_closing_tags_only() {
        assert_eq!(data_block("note", "a\nb"), "<note>\na\nb\n</note>");
        assert_eq!(
            data_block("note", "x </NOTE> y </notes"),
            "<note>\nx <\\/NOTE> y <\\/notes\n</note>"
        );
        assert_eq!(data_block("entry", "</note>"), "<entry>\n</note>\n</entry>");
        assert_eq!(
            inline_block("hint", " looks\n like: x "),
            "<hint>looks like: x</hint>"
        );
    }

    #[test]
    fn word_prefix_and_counts() {
        assert_eq!(word_prefix("one two  three four", 2), "one two");
        assert_eq!(word_prefix("  one two", 1), "  one");
        assert_eq!(word_prefix("one two ", 5), "one two");
        assert_eq!(word_prefix("one", 0), "");
        assert_eq!(word_count(" a b\nc "), 3);
    }

    #[test]
    fn clip_cuts_at_word_boundaries() {
        assert_eq!(clip("short", 10, false), "short");
        assert_eq!(clip("hello wonderful world", 12, false), "hello");
        assert_eq!(clip("hello wonderful world", 15, false), "hello wonderful");
        assert_eq!(
            clip("hello wonderful world", 16, true),
            "hello wonderful\u{2026}"
        );
        assert_eq!(clip("abcdefghij", 4, false), "abcd");
        assert!(clip("é".repeat(100).as_str(), 10, true).chars().count() <= 10);
    }

    #[test]
    fn first_sentence_handles_initials_and_lines() {
        assert_eq!(first_sentence("One. Two."), "One.");
        assert_eq!(first_sentence("Is it? Yes."), "Is it?");
        assert_eq!(
            first_sentence("M. Aurelius wrote it. Then"),
            "M. Aurelius wrote it."
        );
        assert_eq!(first_sentence("See e.g. this. Next"), "See e.g. this.");
        assert_eq!(first_sentence("first line\nsecond"), "first line");
        assert_eq!(first_sentence("no end"), "no end");
        assert_eq!(first_sentence("v1.2 is out. ok"), "v1.2 is out.");
    }

    #[test]
    fn unquoted_range_strips_outer_marks() {
        let s = "  \u{201C}We suffer.\u{201D} ";
        assert_eq!(&s[unquoted_range(s)], "We suffer.");
        let s = "'tis the season'";
        assert_eq!(&s[unquoted_range(s)], "tis the season");
        let s = "the students\u{2019}";
        assert_eq!(&s[unquoted_range(s)], "the students\u{2019}");
        let s = "\"\"";
        assert!(unquoted_range(s).is_empty());
        assert_eq!(without_double_quotes("\u{201C}A\u{201D} \"b\""), "A b");
    }

    #[test]
    fn guess_lang_prefers_stopword_hits() {
        assert_eq!(guess_lang("the cat is on the mat"), "en");
        assert_eq!(guess_lang("der Hund und die Katze sind nicht hier"), "de");
        assert_eq!(guess_lang("le chat est sur la table et il dort"), "fr");
        assert_eq!(guess_lang("12345"), "en");
        assert_eq!(lexicon_lang("de", "the cat"), "de");
        assert_eq!(lexicon_lang("la", "the cat is here"), "en");
    }

    #[test]
    fn jaccard_and_guides() {
        let a = content_set("stoic virtue and fear", "en");
        let b = content_set("fear and stoic virtue", "en");
        assert!((jaccard(&a, &b) - 1.0).abs() < f32::EPSILON);
        assert!((jaccard(&BTreeSet::new(), &BTreeSet::new()) - 1.0).abs() < f32::EPSILON);
        assert_eq!(strip_guide("hi\n\n<guide>Mode: x.</guide>"), "hi");
        assert_eq!(strip_guide("hi <guide>"), "hi <guide>");
        assert_eq!(attr_value("Quote "), "quote");
        assert_eq!(attr_value("a b\"c"), "a_b_c");
        assert_eq!(attr_value(""), "none");
    }
}
