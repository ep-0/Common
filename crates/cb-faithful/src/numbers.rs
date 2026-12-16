//! Numbers in running text: where they are (protected terms) and what they are worth (presence in a rewrite).
//!
//! A number is compared by value, so "1,000" = "1000" = "one thousand", German "1.000" = "1000", French "3 000" =
//! "3000", "-5" != "5", "2nd" = "second" and "twenty-third" = "23rd" (ordinals and cardinals never match each
//! other). Number words are English only.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use crate::lexicon::is_english;
use crate::norm::{is_dash, is_inline_space, lex_key};

/// The value of a number.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum NumValue {
    /// A cardinal in canonical decimal form: "-5", "1000", "3.5".
    Cardinal(String),
    /// An ordinal: "3rd", "third", "3e".
    Ordinal(u64),
}

/// Which spans [`number_spans`] reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Scope {
    /// Numbers worth protecting: not "one", "first", "second" or "zero" on their own ("no one", "at first").
    Protect,
    /// Every number (what a rewrite contains).
    All,
}

/// One number in a text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NumSpan {
    pub(crate) range: Range<usize>,
    /// `None` for words with a digit that are not plain numbers ("1990s", "3pm", "B12").
    pub(crate) value: Option<NumValue>,
}

/// English cardinal words below a hundred.
const CARDINALS: [(&str, u64); 28] = [
    ("zero", 0),
    ("one", 1),
    ("two", 2),
    ("three", 3),
    ("four", 4),
    ("five", 5),
    ("six", 6),
    ("seven", 7),
    ("eight", 8),
    ("nine", 9),
    ("ten", 10),
    ("eleven", 11),
    ("twelve", 12),
    ("thirteen", 13),
    ("fourteen", 14),
    ("fifteen", 15),
    ("sixteen", 16),
    ("seventeen", 17),
    ("eighteen", 18),
    ("nineteen", 19),
    ("twenty", 20),
    ("thirty", 30),
    ("forty", 40),
    ("fifty", 50),
    ("sixty", 60),
    ("seventy", 70),
    ("eighty", 80),
    ("ninety", 90),
];

/// English ordinal words.
const ORDINALS: [(&str, u64); 29] = [
    ("first", 1),
    ("second", 2),
    ("third", 3),
    ("fourth", 4),
    ("fifth", 5),
    ("sixth", 6),
    ("seventh", 7),
    ("eighth", 8),
    ("ninth", 9),
    ("tenth", 10),
    ("eleventh", 11),
    ("twelfth", 12),
    ("thirteenth", 13),
    ("fourteenth", 14),
    ("fifteenth", 15),
    ("sixteenth", 16),
    ("seventeenth", 17),
    ("eighteenth", 18),
    ("nineteenth", 19),
    ("twentieth", 20),
    ("thirtieth", 30),
    ("fortieth", 40),
    ("fiftieth", 50),
    ("sixtieth", 60),
    ("seventieth", 70),
    ("eightieth", 80),
    ("ninetieth", 90),
    ("hundredth", 100),
    ("thousandth", 1000),
];

/// English multipliers.
const SCALES: [(&str, u64); 6] = [
    ("hundred", 100),
    ("thousand", 1_000),
    ("million", 1_000_000),
    ("billion", 1_000_000_000),
    ("trillion", 1_000_000_000_000),
    ("dozen", 12),
];

/// One English number word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Word {
    Cardinal(u64),
    Ordinal(u64),
    Scale(u64),
    /// "a" before a multiplier ("a hundred").
    A,
    /// "and" inside a number ("two hundred and five").
    And,
}

fn english_word(key: &str) -> Option<Word> {
    let find = |table: &[(&str, u64)]| table.iter().find(|(w, _)| *w == key).map(|&(_, v)| v);
    if let Some(v) = find(&CARDINALS) {
        return Some(Word::Cardinal(v));
    }
    if let Some(v) = find(&ORDINALS) {
        return Some(Word::Ordinal(v));
    }
    if let Some(v) = find(&SCALES) {
        return Some(Word::Scale(v));
    }
    match key {
        "a" => Some(Word::A),
        "and" => Some(Word::And),
        _ => None,
    }
}

/// True for a word with a digit.
pub(crate) fn has_digit(word: &str) -> bool {
    word.chars().any(char::is_numeric)
}

/// The numbers of `text`: words with a digit (with a leading minus sign, digit groups separated by spaces, and in
/// English a following "hundred" / "thousand" / "million"...), and in English runs of number words ("three", "two
/// hundred and five", "twenty-two", "a dozen", "third").
pub(crate) fn number_spans(text: &str, lang: &str, scope: Scope) -> Vec<NumSpan> {
    let english = is_english(lang);
    let words: Vec<(usize, &str)> = text.unicode_word_indices().collect();
    let gap = |a: usize, b: usize| &text[words[a].0 + words[a].1.len()..words[b].0];
    let joined = |a: usize, b: usize| {
        let g = gap(a, b);
        !g.is_empty()
            && g.chars().all(|c| is_inline_space(c) || is_dash(c))
            && g.chars().filter(|&c| is_dash(c)).count() <= 1
    };
    let keys: Vec<String> = words.iter().map(|(_, w)| lex_key(w)).collect();
    let word_of = |k: usize| {
        if english {
            english_word(&keys[k])
        } else {
            None
        }
    };
    let mut out = Vec::new();
    let mut k = 0;
    while k < words.len() {
        let (start, w) = words[k];
        if has_digit(w) {
            // Digit groups: "3 000" (a no-break or thin space anywhere; a plain space outside English).
            let mut last = k;
            let mut digits = String::from(w);
            if is_group_head(w) {
                while last + 1 < words.len()
                    && is_group(words[last + 1].1)
                    && is_group_space(gap(last, last + 1), english)
                    && words[last].1.bytes().all(|b| b.is_ascii_digit())
                {
                    last += 1;
                    digits.push_str(words[last].1);
                }
            }
            let negative =
                has_sign(text, start) && !(k > 0 && has_digit(words[k - 1].1) && joined(k - 1, k));
            let mut value = digit_value(&digits, lang);
            // "2 million", "1.5 thousand".
            if english && matches!(value, Some(NumValue::Cardinal(_))) {
                while last + 1 < words.len()
                    && joined(last, last + 1)
                    && let Some(Word::Scale(s)) = word_of(last + 1)
                {
                    last += 1;
                    value = value.and_then(|v| scale_value(&v, s));
                }
            }
            let begin = if negative {
                sign_start(text, start)
            } else {
                start
            };
            if negative {
                value = value.map(negate);
            }
            out.push(NumSpan {
                range: begin..words[last].0 + words[last].1.len(),
                value,
            });
            k = last + 1;
            continue;
        }
        let Some(first) = word_of(k) else {
            k += 1;
            continue;
        };
        // A run of number words; "a" only before a multiplier, "and" only after one, an ordinal ends the run.
        let starts_run = match first {
            Word::A => {
                k + 1 < words.len()
                    && joined(k, k + 1)
                    && matches!(word_of(k + 1), Some(Word::Scale(_)))
            }
            Word::And => false,
            Word::Cardinal(_) | Word::Ordinal(_) | Word::Scale(_) => true,
        };
        if !starts_run {
            k += 1;
            continue;
        }
        let mut run = vec![first];
        let mut last = k;
        while !matches!(run.last(), Some(Word::Ordinal(_)))
            && last + 1 < words.len()
            && joined(last, last + 1)
        {
            let Some(next) = word_of(last + 1) else { break };
            let ok = match next {
                Word::A => false,
                Word::And => {
                    matches!(run.last(), Some(Word::Scale(_)))
                        && last + 2 < words.len()
                        && joined(last + 1, last + 2)
                        && matches!(
                            word_of(last + 2),
                            Some(Word::Cardinal(_) | Word::Ordinal(_))
                        )
                }
                Word::Cardinal(_) | Word::Ordinal(_) | Word::Scale(_) => true,
            };
            if !ok {
                break;
            }
            run.push(next);
            last += 1;
        }
        let ambiguous =
            run.len() == 1 && matches!(run[0], Word::Cardinal(0 | 1) | Word::Ordinal(1 | 2));
        if scope == Scope::All || !ambiguous {
            out.push(NumSpan {
                range: start..words[last].0 + words[last].1.len(),
                value: words_value(&run),
            });
        }
        k = last + 1;
    }
    out
}

/// The value of a whole term when it is one number ("1,000", "-5", "two hundred", "3rd").
pub(crate) fn term_value(term: &str, lang: &str) -> Option<NumValue> {
    let t = term.trim();
    let spans = number_spans(t, lang, Scope::All);
    match spans.as_slice() {
        [only] if only.range == (0..t.len()) => only.value.clone(),
        _ => None,
    }
}

/// A leading minus sign right before `start`, itself after a space, an opening bracket or the start of the text.
fn has_sign(text: &str, start: usize) -> bool {
    let mut before = text[..start].chars().rev();
    matches!(before.next(), Some('-' | '\u{2212}'))
        && before.next().is_none_or(|c| {
            c.is_whitespace() || matches!(c, '(' | '[' | '{' | '=' | '~' | '\u{2248}')
        })
}

fn sign_start(text: &str, start: usize) -> usize {
    text[..start]
        .char_indices()
        .next_back()
        .map_or(start, |(i, _)| i)
}

/// 1 to 3 ASCII digits: the first group of a space-grouped number.
fn is_group_head(digits: &str) -> bool {
    (1..=3).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit())
}

/// Exactly 3 ASCII digits (or 3 digits and a decimal part: "3 000,5").
fn is_group(word: &str) -> bool {
    let int = word.split([',', '.']).next().unwrap_or("");
    int.len() == 3
        && word
            .bytes()
            .all(|b| b.is_ascii_digit() || b == b',' || b == b'.')
        && word.bytes().take(3).all(|b| b.is_ascii_digit())
}

fn is_group_space(gap: &str, english: bool) -> bool {
    let mut chars = gap.chars();
    match (chars.next(), chars.next()) {
        (Some('\u{00A0}' | '\u{202F}' | '\u{2009}'), None) => true,
        (Some(' '), None) => !english,
        _ => false,
    }
}

/// The value of a word with digits: a plain number with the language's separators, or an ordinal ("3rd", "3e",
/// "3º").
fn digit_value(word: &str, lang: &str) -> Option<NumValue> {
    // A narrow no-break space is part of a word ("3\u{202F}000"): it groups digits.
    let joined: String;
    let word = if word.contains('\u{202F}') {
        joined = word.chars().filter(|&c| c != '\u{202F}').collect();
        joined.as_str()
    } else {
        word
    };
    let split = word
        .char_indices()
        .find(|&(_, c)| !(c.is_ascii_digit() || c == ',' || c == '.'))
        .map_or(word.len(), |(i, _)| i);
    let (num, suffix) = word.split_at(split);
    if suffix.is_empty() {
        return parse_digits(num, lang).map(|d| NumValue::Cardinal(d.canonical()));
    }
    const ORDINAL_SUFFIXES: [&str; 13] = [
        "st", "nd", "rd", "th", "e", "er", "re", "ère", "ème", "eme", "è", "º", "ª",
    ];
    if num.bytes().all(|b| b.is_ascii_digit())
        && ORDINAL_SUFFIXES.contains(&lex_key(suffix).as_str())
    {
        return num.parse::<u64>().ok().map(NumValue::Ordinal);
    }
    None
}

/// A decimal number as digits and a power of ten.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Decimal {
    mantissa: u128,
    /// Power of ten (negative: decimal places).
    exp: i32,
}

impl Decimal {
    fn canonical(self) -> String {
        let (mut m, mut e) = (self.mantissa, self.exp);
        while e < 0 && m % 10 == 0 && m != 0 {
            m /= 10;
            e += 1;
        }
        if m == 0 {
            return "0".to_owned();
        }
        let digits = m.to_string();
        if e >= 0 {
            let zeros = usize::try_from(e).unwrap_or(0);
            return format!("{digits}{}", "0".repeat(zeros));
        }
        let places = usize::try_from(-e).unwrap_or(0);
        if digits.len() > places {
            let (int, frac) = digits.split_at(digits.len() - places);
            format!("{int}.{frac}")
        } else {
            format!("0.{}{digits}", "0".repeat(places - digits.len()))
        }
    }
}

/// Digits with `,` and `.` separators. English groups thousands with `,` and other languages with `.`; a separator
/// used as the other one ("3,5" in German, "1.000" in English) is a decimal point. Both kinds: the last one is the
/// decimal point. `None` for malformed groupings.
fn parse_digits(s: &str, lang: &str) -> Option<Decimal> {
    if s.is_empty() || !s.bytes().any(|b| b.is_ascii_digit()) {
        return None;
    }
    let group_sep = if is_english(lang) { ',' } else { '.' };
    let commas = s.matches(',').count();
    let dots = s.matches('.').count();
    let (group, decimal) = match (commas, dots) {
        (0, 0) => (None, None),
        (_, 0) | (0, _) => {
            let sep = if commas > 0 { ',' } else { '.' };
            let count = commas + dots;
            if valid_groups(s, sep) && (count > 1 || sep == group_sep) {
                (Some(sep), None)
            } else if count == 1 {
                (None, Some(sep))
            } else {
                return None;
            }
        }
        _ => {
            let last_comma = s.rfind(',')?;
            let last_dot = s.rfind('.')?;
            let (g, d) = if last_comma > last_dot {
                ('.', ',')
            } else {
                (',', '.')
            };
            if s.matches(d).count() != 1 {
                return None;
            }
            let int = s.split(d).next()?;
            if !valid_groups(int, g) {
                return None;
            }
            (Some(g), Some(d))
        }
    };
    let cleaned: String = s.chars().filter(|&c| Some(c) != group).collect();
    let (int, frac) = match decimal {
        Some(d) => cleaned.split_once(d)?,
        None => (cleaned.as_str(), ""),
    };
    if int.is_empty() && frac.is_empty() {
        return None;
    }
    if !(int.bytes().all(|b| b.is_ascii_digit()) && frac.bytes().all(|b| b.is_ascii_digit())) {
        return None;
    }
    let all = format!("{int}{frac}");
    let significant = all.trim_start_matches('0');
    if significant.len() > 30 {
        return None;
    }
    let mantissa: u128 = if significant.is_empty() {
        0
    } else {
        significant.parse().ok()?
    };
    let exp = -i32::try_from(frac.len()).ok()?;
    Some(Decimal { mantissa, exp })
}

/// `1,000` / `12,345,678` (with `sep`): 1 to 3 digits, then groups of exactly 3.
fn valid_groups(s: &str, sep: char) -> bool {
    let int = s
        .split(if sep == ',' { '.' } else { ',' })
        .next()
        .unwrap_or(s);
    let mut groups = int.split(sep);
    groups
        .next()
        .is_some_and(|g| (1..=3).contains(&g.len()) && g.bytes().all(|b| b.is_ascii_digit()))
        && groups.all(|g| g.len() == 3 && g.bytes().all(|b| b.is_ascii_digit()))
}

/// `value` times an English multiplier.
fn scale_value(value: &NumValue, scale: u64) -> Option<NumValue> {
    let NumValue::Cardinal(s) = value else {
        return None;
    };
    let d = parse_digits(s.trim_start_matches('-'), "en")?;
    // Every multiplier is a power of ten except "dozen".
    let scaled = if !scale.is_multiple_of(10) {
        Decimal {
            mantissa: d.mantissa.checked_mul(u128::from(scale))?,
            exp: d.exp,
        }
    } else {
        let zeros = i32::try_from(scale.ilog10()).ok()?;
        Decimal {
            mantissa: d.mantissa,
            exp: d.exp + zeros,
        }
    };
    let canonical = scaled.canonical();
    Some(NumValue::Cardinal(if s.starts_with('-') {
        format!("-{canonical}")
    } else {
        canonical
    }))
}

fn negate(value: NumValue) -> NumValue {
    match value {
        NumValue::Cardinal(s) if s != "0" && !s.starts_with('-') => {
            NumValue::Cardinal(format!("-{s}"))
        }
        other => other,
    }
}

/// The value of a run of English number words.
fn words_value(run: &[Word]) -> Option<NumValue> {
    let (mut total, mut current) = (0u64, 0u64);
    let mut ordinal = false;
    for (i, w) in run.iter().enumerate() {
        match *w {
            Word::A => current = current.max(1),
            Word::And => {}
            Word::Cardinal(v) | Word::Ordinal(v) => {
                ordinal = matches!(w, Word::Ordinal(_));
                if v >= 100 {
                    // "hundredth", "thousandth".
                    current = current.max(1).checked_mul(v)?;
                } else if v >= 10 && (10..100).contains(&current) && i > 0 {
                    // "nineteen eighty-four" = 1984.
                    current = current.checked_mul(100)?.checked_add(v)?;
                } else {
                    current = current.checked_add(v)?;
                }
            }
            Word::Scale(s) if s == 100 || s == 12 => current = current.max(1).checked_mul(s)?,
            Word::Scale(s) => {
                total = total.checked_add(current.max(1).checked_mul(s)?)?;
                current = 0;
            }
        }
    }
    let value = total.checked_add(current)?;
    Some(if ordinal {
        NumValue::Ordinal(value)
    } else {
        NumValue::Cardinal(value.to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(text: &str, lang: &str, scope: Scope) -> Vec<(String, Option<NumValue>)> {
        number_spans(text, lang, scope)
            .into_iter()
            .map(|s| (text[s.range].to_owned(), s.value))
            .collect()
    }

    fn card(s: &str) -> Option<NumValue> {
        Some(NumValue::Cardinal(s.to_owned()))
    }

    #[test]
    fn digits_with_separators_per_language() {
        assert_eq!(term_value("1,000", "en"), card("1000"));
        assert_eq!(term_value("1000", "en"), card("1000"));
        assert_eq!(term_value("12,345,678.90", "en"), card("12345678.9"));
        assert_eq!(term_value("3.50", "en"), card("3.5"));
        assert_eq!(term_value("1.000", "de"), card("1000"));
        assert_eq!(term_value("3,5", "de"), card("3.5"));
        assert_eq!(term_value("1.234.567,5", "de"), card("1234567.5"));
        assert_eq!(term_value("3 000", "fr"), card("3000"));
        assert_eq!(term_value("3\u{202F}000", "en"), card("3000"));
        assert_eq!(term_value("0.05", "en"), card("0.05"));
        assert_eq!(term_value("007", "en"), card("7"));
        assert_eq!(term_value("1,00,000", "en"), None);
        assert_eq!(term_value("1990s", "en"), None);
    }

    #[test]
    fn signs_and_ranges() {
        assert_eq!(
            values("fell to -5 degrees", "en", Scope::Protect),
            vec![("-5".to_owned(), card("-5"))]
        );
        assert_eq!(term_value("\u{2212}5", "en"), card("-5"));
        assert_eq!(
            values("pages 10-15 and 10 - 15", "en", Scope::Protect),
            vec![
                ("10".to_owned(), card("10")),
                ("15".to_owned(), card("15")),
                ("10".to_owned(), card("10")),
                ("15".to_owned(), card("15"))
            ]
        );
    }

    #[test]
    fn english_number_words() {
        assert_eq!(term_value("two hundred", "en"), card("200"));
        assert_eq!(term_value("two hundred and five", "en"), card("205"));
        assert_eq!(term_value("twenty-two", "en"), card("22"));
        assert_eq!(term_value("a dozen", "en"), card("12"));
        assert_eq!(term_value("two dozen", "en"), card("24"));
        assert_eq!(term_value("ten thousand", "en"), card("10000"));
        assert_eq!(
            term_value("three million four hundred thousand", "en"),
            card("3400000")
        );
        assert_eq!(term_value("nineteen eighty-four", "en"), card("1984"));
        assert_eq!(term_value("2 million", "en"), card("2000000"));
        assert_eq!(term_value("1.5 thousand", "en"), card("1500"));
        assert_eq!(term_value("third", "en"), Some(NumValue::Ordinal(3)));
        assert_eq!(
            term_value("twenty-third", "en"),
            Some(NumValue::Ordinal(23))
        );
        assert_eq!(term_value("23rd", "en"), Some(NumValue::Ordinal(23)));
        assert_eq!(term_value("2nd", "en"), term_value("second", "en"));
        assert_eq!(term_value("3e", "fr"), Some(NumValue::Ordinal(3)));
        assert_eq!(term_value("drei", "de"), None);
    }

    #[test]
    fn protected_scope_skips_ambiguous_words() {
        assert_eq!(values("No one came first.", "en", Scope::Protect), vec![]);
        assert_eq!(values("No one came first.", "en", Scope::All).len(), 2);
        assert_eq!(
            values(
                "one hundred and one nights, a second time, the third day",
                "en",
                Scope::Protect
            ),
            vec![
                ("one hundred and one".to_owned(), card("101")),
                ("third".to_owned(), Some(NumValue::Ordinal(3)))
            ]
        );
        assert_eq!(values("a cat and a dog", "en", Scope::All), vec![]);
    }
}
