//! Which parts of a text are in another language: a quotation from Kant in an English essay, say. Told by the small words
//! every sentence needs ("the", "und", "les"), of which each language has its own.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use crate::fold::is_apostrophe;
use crate::lang::Lang;

/// How many more small words of another language than of `lang` a part needs.
const LEAD: usize = 2;

/// The parts of `text` that are not in `lang` ("en", "en_US"). A part is a sentence, or what stands between quotation
/// marks; one without small words goes with the rest of the text. In doubt it is in `lang`.
#[must_use]
pub fn foreign_parts(text: &str, lang: &str) -> Vec<Range<usize>> {
    let lang = Lang::from_tag(lang);
    let parts: Vec<_> = parts(text).into_iter().map(|r| (is_foreign(&count(&text[r.clone()]), lang), r)).collect();
    let rest = parts.iter().all(|(foreign, _)| *foreign != Some(false)) && parts.iter().any(|(f, _)| *f == Some(true));
    let mut out: Vec<Range<usize>> = Vec::new();
    for (foreign, part) in parts {
        if !foreign.unwrap_or(rest) {
            continue;
        }
        match out.last_mut() {
            Some(last) if last.end == part.start => last.end = part.end,
            _ => out.push(part),
        }
    }
    out
}

/// Splits `text` after sentences and at quotation marks. The parts join up to the whole text.
fn parts(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        let end = i + c.len_utf8();
        let space_next = chars.peek().is_none_or(|(_, n)| n.is_whitespace());
        let cut = match c {
            '"' | '\u{201c}' | '\u{201d}' | '\u{201e}' | '\u{ab}' | '\u{bb}' | '(' | ')' | '\n' => true,
            '.' | '!' | '?' | ';' | ':' => space_next,
            _ => false,
        };
        if cut {
            out.push(start..end);
            start = end;
        }
    }
    out.push(start..text.len());
    out.retain(|r| !r.is_empty());
    out
}

/// How many of the words of `text` are small words of each language.
fn count(text: &str) -> [usize; Lang::ALL.len()] {
    let mut n = [0; Lang::ALL.len()];
    for word in text.unicode_words() {
        let word: String =
            word.chars().flat_map(char::to_lowercase).map(|c| if is_apostrophe(c) { '\'' } else { c }).collect();
        for (n, lang) in n.iter_mut().zip(Lang::ALL) {
            *n += usize::from(lang.stopword_set().contains(word.as_str()));
        }
    }
    n
}

/// Whether these counts are of another language than `lang`; `None` when there is nothing to tell by.
fn is_foreign(counts: &[usize; Lang::ALL.len()], lang: Lang) -> Option<bool> {
    let of = |l: Lang| counts[Lang::ALL.iter().position(|x| *x == l).unwrap_or(0)];
    let other = Lang::ALL.into_iter().filter(|l| *l != lang).map(of).max().unwrap_or(0);
    (other + of(lang) > 0).then(|| other >= of(lang) + LEAD)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn foreign(text: &str) -> Vec<&str> {
        foreign_parts(text, "en_US").into_iter().map(|r| text[r].trim()).collect()
    }

    #[test]
    fn whole_paragraphs_and_quotations_in_another_language() {
        let german = "Das Nichts nichtet. Die Sprache ist das Haus des Seins, und in ihrer Behausung wohnt der Mensch.";
        assert_eq!(foreign(german), [german]);
        assert_eq!(
            foreign("Pascal wrote \u{201c}le c\u{153}ur a ses raisons que la raison ne conna\u{ee}t point\u{201d} in his notes."),
            ["le c\u{153}ur a ses raisons que la raison ne conna\u{ee}t point\u{201d}"]
        );
        let spanish = "Yo soy yo y mi circunstancia, y si no la salvo a ella no me salvo yo.";
        assert_eq!(foreign(spanish), [spanish]);
    }

    #[test]
    fn english_is_never_taken_for_another_language() {
        for text in [
            "We speak of paying attention, as if it were a coin.",
            "He will die in the war. So was it an end?",
            "Dasein is in each case mine.",
            "No.",
            "To me, no man is an island; so on, and on.",
            "A child watching rain",
            "It is not wrong per se, nor is it wrong qua act.",
        ] {
            assert!(foreign(text).is_empty(), "{text}: {:?}", foreign(text));
        }
    }
}
