//! Tokenization shared by the faithfulness gate, ranking and search (§4.2). `lang` is a language tag such as "en",
//! "de" or "en_US"; languages without data fall back to English word lists.
//!
//! Supported languages: English, German, French, Spanish, Italian, Portuguese and Dutch (the faithfulness gate's
//! lexicons, §4.9).

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use crate::fold::{is_apostrophe, lower_same_len};
use crate::lang::Lang;

/// Words by unicode-segmentation word bounds (punctuation and whitespace excluded), borrowed from `text`.
#[must_use]
pub fn words(text: &str) -> Vec<&str> {
    text.unicode_words().collect()
}

/// Content words: lowercase, stopwords removed, light stemming.
///
/// Contractions are expanded first (so "don't" yields neither "don" nor "t"), apostrophes are compared in their
/// ASCII form, and English possessives lose their `'s`. Numbers are content words.
#[must_use]
pub fn content_words(text: &str, lang: &str) -> Vec<String> {
    let l = Lang::from_tag(lang);
    let stops = l.stopword_set();
    let expanded = expand_contractions(text, lang);
    expanded
        .unicode_words()
        .filter_map(|w| {
            let lower: String = w
                .to_lowercase()
                .chars()
                .map(|c| if is_apostrophe(c) { '\'' } else { c })
                .collect();
            if stops.contains(lower.as_str()) {
                return None;
            }
            let stemmed = l.stem(&lower);
            (!stemmed.is_empty()).then_some(stemmed)
        })
        .collect()
}

/// Expands contractions: "don't" -> "do not", "isn't" -> "is not" (and the equivalents of each language).
///
/// - English: `n't`, `'re`, `'ve`, `'ll`, `'m`, `'d` and `'s` after pronouns ("it's", but not "Seneca's"), plus
///   "can't", "won't", "let's", "'tis" and friends.
/// - German: `'s` -> " es" after any word ("geht's"; the rare apostrophe genitive of a name expands too), and
///   preposition-article fusions ("zum" -> "zu dem").
/// - French: elisions ("n'est" -> "ne est", "qu'il" -> "que il", "s'il" -> "si il") and "au", "aux", "du".
/// - Spanish: "al", "del".
/// - Italian: elisions ("l'anima" -> "lo anima", "c'è" -> "ci è") and articulated prepositions ("della" -> "di la").
/// - Portuguese: preposition-article fusions ("do" -> "de o", "naquele" -> "em aquele") and "d'".
/// - Dutch: "'t", "'n", "z'n", "m'n", "zo'n", "da's" and friends.
///
/// Both apostrophes (`'` and `’`) are recognized. The case of the contracted word carries over ("Don't" -> "Do not",
/// "DON'T" -> "DO NOT"). Everything that is not part of a contraction is copied unchanged.
#[must_use]
pub fn expand_contractions(text: &str, lang: &str) -> String {
    let l = Lang::from_tag(lang);
    let mut out = String::with_capacity(text.len() + 16);
    let mut copied = 0;
    let mut iter = text.char_indices().peekable();
    let mut prev: Option<char> = None;
    while let Some((start, c)) = iter.next() {
        if !(c.is_alphabetic() || is_apostrophe(c)) {
            prev = Some(c);
            continue;
        }
        // A run of letters and apostrophes.
        let mut end = start + c.len_utf8();
        let mut last = c;
        while let Some(&(i, d)) = iter.peek() {
            if d.is_alphabetic() || is_apostrophe(d) {
                end = i + d.len_utf8();
                last = d;
                iter.next();
            } else {
                break;
            }
        }
        let run = &text[start..end];
        let after_alnum = prev.is_some_and(char::is_alphanumeric);
        prev = Some(last);
        if let Some((range, expansion)) = expand_run(run, l, after_alnum) {
            out.push_str(&text[copied..start + range.start]);
            out.push_str(&expansion);
            copied = start + range.end;
        }
    }
    out.push_str(&text[copied..]);
    out
}

/// The stopword list of a language.
#[must_use]
pub fn stopwords(lang: &str) -> &'static [&'static str] {
    Lang::from_tag(lang).stopwords()
}

/// Expands one run of letters and apostrophes. Returns the byte range within `run` that is replaced (leading or
/// trailing apostrophes that are quotation marks stay outside it) and its replacement.
fn expand_run(run: &str, l: Lang, after_alnum: bool) -> Option<(Range<usize>, String)> {
    if !l.has_plain_whole_words() && !run.contains(is_apostrophe) {
        return None;
    }
    // Forms that keep a leading or trailing apostrophe ("'t", "'tis", "po'") are looked up first, unless the run
    // follows a letter or digit ("1990's").
    if !after_alnum && let Some(found) = whole_word(run, l) {
        return found.map(|exp| (0..run.len(), exp));
    }
    let core_start = run.len() - run.trim_start_matches(is_apostrophe).len();
    let core_end = run.trim_end_matches(is_apostrophe).len();
    if core_start >= core_end {
        return None;
    }
    let core = &run[core_start..core_end];
    let exp = expand_core(core, l, 0, after_alnum)?;
    Some((core_start..core_end, exp))
}

/// Lowercase key of a word with ASCII apostrophes, with exactly as many `char`s as the word.
fn key_of(word: &str) -> String {
    lower_same_len(word)
        .chars()
        .map(|c| if is_apostrophe(c) { '\'' } else { c })
        .collect()
}

/// Whole-word lookup: `None` when the word is not in the table, `Some(None)` when the table says to leave it alone,
/// `Some(Some(expansion))` otherwise.
fn whole_word(word: &str, l: Lang) -> Option<Option<String>> {
    let key = key_of(word);
    let rep = l.whole_word(&key)?;
    Some((rep != key).then(|| apply_case(rep, case_of(word))))
}

/// Byte offset in `s` of its `n`th `char` (or `s.len()`).
fn char_offset(s: &str, n: usize) -> usize {
    s.char_indices().nth(n).map_or(s.len(), |(i, _)| i)
}

/// Expands the core of a run (its apostrophe-trimmed letters). `glued` says the run follows a letter or digit
/// ("2do"): the core is then part of a longer word, so it is not looked up as a whole word (elisions and clitics
/// still apply).
fn expand_core(core: &str, l: Lang, depth: u8, glued: bool) -> Option<String> {
    if depth > 3 || core.is_empty() {
        return None;
    }
    if !(glued && depth == 0)
        && let Some(found) = whole_word(core, l)
    {
        return found;
    }
    let key = key_of(core);
    let style = case_of(core);
    // Elided prefixes: "n'est" -> "ne " + "est".
    for (prefix, rep) in l.elisions() {
        if !key.starts_with(prefix) || key.len() <= prefix.len() {
            continue;
        }
        let split = char_offset(core, prefix.chars().count());
        let rest = &core[split..];
        if !rest.starts_with(char::is_alphabetic) {
            continue;
        }
        let head = &core[..split];
        let head_style = if style == Case::Upper {
            Case::Upper
        } else {
            case_of(head)
        };
        let mut out = apply_case(rep, head_style);
        out.push_str(&expand_core(rest, l, depth + 1, false).unwrap_or_else(|| rest.to_owned()));
        return Some(out);
    }
    // Clitic suffixes: "don't" -> "do" + " not".
    for clitic in l.clitics() {
        if !key.ends_with(clitic.suffix) || key.len() <= clitic.suffix.len() {
            continue;
        }
        let stem_chars = key.chars().count() - clitic.suffix.chars().count();
        let stem_key: String = key.chars().take(stem_chars).collect();
        if !stem_key.chars().any(char::is_alphabetic) {
            continue;
        }
        if !clitic.stems.is_empty() && !clitic.stems.contains(&stem_key.as_str()) {
            continue;
        }
        let stem = &core[..char_offset(core, stem_chars)];
        let mut out = expand_core(stem, l, depth + 1, false).unwrap_or_else(|| stem.to_owned());
        if style == Case::Upper {
            out.push_str(&clitic.expansion.to_uppercase());
        } else {
            out.push_str(clitic.expansion);
        }
        return Some(out);
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Case {
    Lower,
    Title,
    Upper,
}

fn case_of(word: &str) -> Case {
    let mut letters = word.chars().filter(|c| c.is_alphabetic());
    let Some(first) = letters.next() else {
        return Case::Lower;
    };
    let mut count = 1;
    let mut all_upper = first.is_uppercase();
    for c in letters {
        count += 1;
        all_upper &= c.is_uppercase();
    }
    if all_upper && count >= 2 {
        Case::Upper
    } else if first.is_uppercase() {
        Case::Title
    } else {
        Case::Lower
    }
}

/// Applies a case style to the lowercase `rep`.
fn apply_case(rep: &str, case: Case) -> String {
    match case {
        Case::Upper => rep.to_uppercase(),
        Case::Title => {
            let mut chars = rep.chars();
            match chars.next() {
                Some(f) => f.to_uppercase().chain(chars).collect(),
                None => String::new(),
            }
        }
        Case::Lower => rep.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_uses_unicode_word_bounds() {
        assert_eq!(
            words("Don't panic — it's 3.14, ok?"),
            vec!["Don't", "panic", "it's", "3.14", "ok"]
        );
        assert_eq!(words("  "), Vec::<&str>::new());
        assert_eq!(words("l’homme"), vec!["l’homme"]);
    }

    #[test]
    fn words_borrow_from_input() {
        let text = String::from("alpha beta");
        let w = words(&text);
        let base = text.as_ptr() as usize;
        assert_eq!(w[1].as_ptr() as usize - base, 6);
    }

    #[test]
    fn stopwords_fall_back_to_english() {
        assert_eq!(stopwords("la"), stopwords("en"));
        assert!(stopwords("de").contains(&"nicht"));
        assert!(stopwords("en_GB").contains(&"the"));
    }

    #[test]
    fn content_words_removes_stopwords_and_stems() {
        assert_eq!(
            content_words("We suffer more often in imagination than in reality.", "en"),
            vec!["suffer", "often", "imagination", "reality"]
        );
        assert_eq!(
            content_words("I don't like Mondays", "en"),
            vec!["like", "monday"]
        );
        assert_eq!(
            content_words("Seneca's letters", "en"),
            vec!["seneca", "letter"]
        );
        assert_eq!(
            content_words("Die Häuser der Stadt", "de"),
            vec!["haus", "stadt"]
        );
        assert_eq!(
            content_words("L’homme n’est qu’un roseau", "fr"),
            vec!["homm", "roseau"]
        );
        assert_eq!(content_words("Chapter 13", "en"), vec!["chapter", "13"]);
    }

    #[test]
    fn expansion_keeps_surrounding_text() {
        assert_eq!(
            expand_contractions("“Don't,” she said.", "en"),
            "“Do not,” she said."
        );
        assert_eq!(
            expand_contractions("no contractions here", "en"),
            "no contractions here"
        );
        assert_eq!(expand_contractions("", "en"), "");
        assert_eq!(
            expand_contractions("'quoted' words", "en"),
            "'quoted' words"
        );
    }
}
