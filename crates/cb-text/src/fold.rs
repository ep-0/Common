//! Character folding shared by the public modules: case folding, ASCII folding (with a small Greek and Cyrillic
//! transliteration) and apostrophe handling.

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// Characters used as an apostrophe in running text (ASCII, typographic, modifier letter, and the left single
/// quotation mark that autocorrect sometimes puts in front of elisions such as "‘tis").
pub(crate) fn is_apostrophe(c: char) -> bool {
    matches!(c, '\'' | '\u{2019}' | '\u{02BC}' | '\u{2018}')
}

/// Full-ish case folding: `to_lowercase` plus the folds where lowercase and casefold differ for the languages the app
/// supports (German sharp s, Greek final sigma).
pub(crate) fn casefold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            'ß' | 'ẞ' => out.push_str("ss"),
            'ς' => out.push('σ'),
            _ => out.extend(c.to_lowercase()),
        }
    }
    out
}

/// Lowercases each `char` to a single `char` when its lowercase form is one `char`, and keeps it otherwise, so the
/// result has exactly as many `char`s as the input (byte offsets can then be mapped by `char` index).
pub(crate) fn lower_same_len(s: &str) -> String {
    s.chars()
        .map(|c| {
            let mut lower = c.to_lowercase();
            match (lower.next(), lower.next()) {
                (Some(l), None) => l,
                _ => c,
            }
        })
        .collect()
}

/// Lowercase, ASCII-only form of `s`: transliterates Greek and Cyrillic letters, folds ligatures and letters such as
/// `ß`, `æ`, `ø`, removes diacritics (NFKD without combining marks) and drops everything else that is not ASCII.
pub(crate) fn ascii_fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        for lc in c.to_lowercase() {
            if lc.is_ascii() {
                out.push(lc);
            } else if let Some(t) = transliterate(lc) {
                out.push_str(t);
            } else {
                for d in lc.nfkd() {
                    if d.is_ascii() {
                        out.push(d.to_ascii_lowercase());
                    } else if is_combining_mark(d) {
                        // Diacritics are dropped.
                    } else if let Some(t) = transliterate(d) {
                        out.push_str(t);
                    }
                }
            }
        }
    }
    out
}

/// Transliteration of single lowercase letters that NFKD does not reduce to ASCII.
fn transliterate(c: char) -> Option<&'static str> {
    Some(match c {
        // Latin letters without a decomposition.
        'ß' => "ss",
        'æ' => "ae",
        'œ' => "oe",
        'ø' => "o",
        'đ' | 'ð' => "d",
        'þ' => "th",
        'ł' => "l",
        'ı' => "i",
        'ŋ' => "n",
        'ħ' => "h",
        'ŧ' => "t",
        'ĸ' => "k",
        // Greek.
        'α' => "a",
        'β' => "b",
        'γ' => "g",
        'δ' => "d",
        'ε' => "e",
        'ζ' => "z",
        'η' => "e",
        'θ' => "th",
        'ι' => "i",
        'κ' => "k",
        'λ' => "l",
        'μ' => "m",
        'ν' => "n",
        'ξ' => "x",
        'ο' => "o",
        'π' => "p",
        'ρ' => "r",
        'σ' | 'ς' => "s",
        'τ' => "t",
        'υ' => "y",
        'φ' => "ph",
        'χ' => "ch",
        'ψ' => "ps",
        'ω' => "o",
        // Cyrillic (Russian and Ukrainian), before NFKD so that й and ё keep their own letters.
        'а' => "a",
        'б' => "b",
        'в' => "v",
        'г' | 'ґ' => "g",
        'д' => "d",
        'е' | 'ё' | 'э' => "e",
        'є' => "ye",
        'ж' => "zh",
        'з' => "z",
        'и' | 'і' => "i",
        'ї' => "yi",
        'й' | 'ы' => "y",
        'к' => "k",
        'л' => "l",
        'м' => "m",
        'н' => "n",
        'о' => "o",
        'п' => "p",
        'р' => "r",
        'с' => "s",
        'т' => "t",
        'у' => "u",
        'ф' => "f",
        'х' => "kh",
        'ц' => "ts",
        'ч' => "ch",
        'ш' => "sh",
        'щ' => "shch",
        'ъ' | 'ь' => "",
        'ю' => "yu",
        'я' => "ya",
        _ => return None,
    })
}

/// Replaces accented Latin vowels (and `ç`, `ñ`) with their base letter; used by the light stemmers.
pub(crate) fn strip_accents(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.nfd() {
        if !is_combining_mark(c) {
            out.push(c);
        }
    }
    out.nfc().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn casefold_handles_sharp_s_and_final_sigma() {
        assert_eq!(casefold("Straße"), "strasse");
        assert_eq!(casefold("ΛΌΓΟΣ λόγος"), "λόγοσ λόγοσ");
        assert_eq!(casefold("ÉCOLE"), "école");
    }

    #[test]
    fn lower_same_len_keeps_char_count() {
        let s = "İstanbul DON’T";
        assert_eq!(lower_same_len(s).chars().count(), s.chars().count());
        assert_eq!(lower_same_len("DON’T"), "don’t");
    }

    #[test]
    fn ascii_fold_table() {
        assert_eq!(ascii_fold("Émile Zola"), "emile zola");
        assert_eq!(ascii_fold("Søren Kierkegaard"), "soren kierkegaard");
        assert_eq!(ascii_fold("Straße"), "strasse");
        assert_eq!(ascii_fold("Œuvres"), "oeuvres");
        assert_eq!(ascii_fold("Πλάτων"), "platon");
        assert_eq!(ascii_fold("Ἀριστοτέλης"), "aristoteles");
        assert_eq!(ascii_fold("Толстой"), "tolstoy");
        assert_eq!(ascii_fold("Достоевский"), "dostoevskiy");
        assert_eq!(ascii_fold("ﬁne"), "fine");
        assert_eq!(ascii_fold("漢字"), "");
    }

    #[test]
    fn strip_accents_table() {
        assert_eq!(strip_accents("canción"), "cancion");
        assert_eq!(strip_accents("perché"), "perche");
        assert_eq!(strip_accents("Grüße"), "Gruße");
    }
}
