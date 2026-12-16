//! Character folding shared by the checks: case, diacritics, typographic quotes, apostrophes, dashes, ellipses and
//! spaces. Folding is used only for comparing; callers always report and return the original text.

use std::ops::Range;

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;
use unicode_segmentation::UnicodeSegmentation;

/// Characters used as an apostrophe (or a single quotation mark) in running text.
pub(crate) fn is_apostrophe(c: char) -> bool {
    matches!(
        c,
        '\'' | '\u{2018}'
            | '\u{2019}'
            | '\u{201A}'
            | '\u{201B}'
            | '\u{02BC}'
            | '\u{2032}'
            | '`'
            | '\u{00B4}'
    )
}

/// Double quotation marks of every common style.
pub(crate) fn is_double_quote(c: char) -> bool {
    matches!(
        c,
        '"' | '\u{201C}'
            | '\u{201D}'
            | '\u{201E}'
            | '\u{201F}'
            | '\u{00AB}'
            | '\u{00BB}'
            | '\u{2033}'
            | '\u{301D}'
            | '\u{301E}'
            | '\u{FF02}'
    )
}

/// Hyphens, dashes and the minus sign.
pub(crate) fn is_dash(c: char) -> bool {
    matches!(
        c,
        '-' | '\u{2010}'
            ..='\u{2015}'
                | '\u{2212}'
                | '\u{2E3A}'
                | '\u{2E3B}'
                | '\u{FE58}'
                | '\u{FE63}'
                | '\u{FF0D}'
    )
}

/// Invisible characters that never change the meaning (soft hyphen, zero-width spaces and joiners, BOM).
pub(crate) fn is_ignorable(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}' | '\u{200B}'..='\u{200D}' | '\u{2060}' | '\u{FEFF}'
    )
}

/// Folds one `char` and hands the result (zero or more `char`s) to `push`: invisible characters vanish, apostrophes
/// become `'`, double quotes `"`, dashes `-`, the ellipsis `...`, whitespace a space; everything else is lowercased
/// and loses its diacritics.
pub(crate) fn fold_char(c: char, mut push: impl FnMut(char)) {
    if is_ignorable(c) {
        return;
    }
    if is_apostrophe(c) {
        push('\'');
    } else if is_double_quote(c) {
        push('"');
    } else if is_dash(c) {
        push('-');
    } else if c == '\u{2026}' {
        push('.');
        push('.');
        push('.');
    } else if c.is_whitespace() {
        push(' ');
    } else {
        for d in c.to_lowercase().nfd() {
            if !is_combining_mark(d) {
                push(d);
            }
        }
    }
}

/// [`fold_char`] over a whole string, with runs of whitespace collapsed to one space and the ends trimmed.
pub(crate) fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        fold_char(c, |d| {
            if d == ' ' && (out.is_empty() || out.ends_with(' ')) {
                return;
            }
            out.push(d);
        });
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

/// One word folded for comparison: [`fold`], then an English-style possessive `'s` is dropped and a number written
/// with thousands separators (`1,000,000`) loses them.
pub(crate) fn fold_word(word: &str) -> String {
    let mut w = fold(word);
    if w.chars().count() > 2 && w.ends_with("'s") {
        w.truncate(w.len() - 2);
    }
    if w.ends_with('\'') {
        w.pop();
    }
    if is_grouped_number(&w) {
        w.retain(|c| c != ',');
    }
    w
}

/// The folded words of `text` (unicode-segmentation word bounds, then [`fold_word`]); empty results are dropped.
pub(crate) fn fold_words(text: &str) -> Vec<String> {
    text.unicode_words()
        .map(fold_word)
        .filter(|w| !w.is_empty())
        .collect()
}

/// The words of `text` (unicode-segmentation word bounds) with their byte ranges in `text` and their
/// [`fold_word`] form; words that fold to nothing are dropped.
pub(crate) fn word_spans(text: &str) -> Vec<(Range<usize>, String)> {
    text.unicode_word_indices()
        .map(|(start, w)| (start..start + w.len(), fold_word(w)))
        .filter(|(_, f)| !f.is_empty())
        .collect()
}

/// Line and paragraph breaks.
pub(crate) fn is_line_break(c: char) -> bool {
    matches!(
        c,
        '\n' | '\r' | '\u{0B}' | '\u{0C}' | '\u{85}' | '\u{2028}' | '\u{2029}'
    )
}

/// Whitespace other than a line or paragraph break (spaces, tabs, no-break spaces).
pub(crate) fn is_inline_space(c: char) -> bool {
    c.is_whitespace() && !is_line_break(c)
}

/// `word` without a trailing possessive `'s` (any apostrophe), for display.
pub(crate) fn strip_possessive(word: &str) -> &str {
    let mut chars = word.char_indices().rev();
    match (chars.next(), chars.next()) {
        (Some((_, 's' | 'S')), Some((i, a))) if is_apostrophe(a) && i > 0 => &word[..i],
        _ => word,
    }
}

/// `1,000` or `12,345,678.9`: digits in groups of three separated by commas, with an optional decimal part.
fn is_grouped_number(w: &str) -> bool {
    let (int, frac) = w.split_once('.').unwrap_or((w, ""));
    if !frac.chars().all(|c| c.is_ascii_digit()) || !int.contains(',') {
        return false;
    }
    let mut groups = int.split(',');
    let first_ok = groups
        .next()
        .is_some_and(|g| (1..=3).contains(&g.len()) && g.chars().all(|c| c.is_ascii_digit()));
    first_ok && groups.all(|g| g.len() == 3 && g.chars().all(|c| c.is_ascii_digit()))
}

/// Lowercase NFC form of a word with ASCII apostrophes (diacritics kept), for the lexicons: "né" and "ne" differ in
/// Italian, so the negation and hedge tables compare words this way rather than through [`fold`].
pub(crate) fn lex_key(word: &str) -> String {
    word.chars()
        .flat_map(char::to_lowercase)
        .map(|c| if is_apostrophe(c) { '\'' } else { c })
        .nfc()
        .collect()
}

/// True when `s` has at least one alphanumeric `char`.
pub(crate) fn has_alnum(s: &str) -> bool {
    s.chars().any(char::is_alphanumeric)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fold_maps_typography_case_and_diacritics() {
        assert_eq!(
            fold("  “Ça  va”—n’est-ce pas…  "),
            "\"ca va\"-n'est-ce pas..."
        );
        assert_eq!(fold("Schrödinger\u{00AD}s"), "schrodingers");
        assert_eq!(fold("A\u{0301}B"), "ab");
        assert_eq!(fold(""), "");
    }

    #[test]
    fn fold_word_drops_possessives_and_groupings() {
        assert_eq!(fold_word("Seneca’s"), "seneca");
        assert_eq!(fold_word("1,000,000"), "1000000");
        assert_eq!(fold_word("12,345.5"), "12345.5");
        assert_eq!(fold_word("3,5"), "3,5");
        assert_eq!(fold_word("1,00"), "1,00");
        assert_eq!(fold_word("it's"), "it");
        assert_eq!(fold_word("s"), "s");
    }

    #[test]
    fn lex_key_keeps_accents() {
        assert_eq!(lex_key("Né"), "né");
        assert_eq!(lex_key("NE\u{0301}"), "né");
        assert_eq!(lex_key("Don’t"), "don't");
    }

    #[test]
    fn word_spans_keep_byte_ranges() {
        let text = "“Kant’s” 1,781 pages";
        let spans = word_spans(text);
        let words: Vec<&str> = spans.iter().map(|(r, _)| &text[r.clone()]).collect();
        assert_eq!(words, vec!["Kant’s", "1,781", "pages"]);
        assert_eq!(spans[0].1, "kant");
        assert_eq!(spans[1].1, "1781");
    }

    #[test]
    fn possessives_are_stripped_for_display() {
        assert_eq!(strip_possessive("Kant’s"), "Kant");
        assert_eq!(strip_possessive("Hegel's"), "Hegel");
        assert_eq!(strip_possessive("'s"), "'s");
        assert_eq!(strip_possessive("Stoics"), "Stoics");
        assert!(is_inline_space('\u{a0}') && !is_inline_space('\n'));
    }

    #[test]
    fn fold_words_splits_on_word_bounds() {
        assert_eq!(
            fold_words("Kant’s “Critique”, 1,781 pages—really?"),
            vec!["kant", "critique", "1781", "pages", "really"]
        );
    }
}
