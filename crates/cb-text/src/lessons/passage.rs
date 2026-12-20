//! A passage from the book: its words, and where they are.

use cb_types::LessonPassage;

/// The marks a quotation may begin with, and the ones that end it.
const MARKS: [(char, &[char]); 6] = [
    ('"', &['"', '\u{201D}']),
    ('\u{201C}', &['\u{201D}', '"', '\u{201C}']),
    ('\u{201E}', &['\u{201C}', '\u{201D}', '"']),
    ('\u{AB}', &['\u{BB}']),
    ('\u{2018}', &['\u{2019}']),
    ('\'', &['\'']),
];

/// Words from the book in quotation marks, or marked as a quotation (`quoted`), and where they are. Anything else may be
/// the words of whoever wrote the lessons, and is never shown as the book's.
pub(super) fn passage(text: &str, quoted: bool) -> Option<LessonPassage> {
    let mark = text.chars().next()?;
    let (words, at) = match MARKS.iter().find(|(open, _)| *open == mark) {
        Some((_, ends)) => {
            let inner = &text[mark.len_utf8()..];
            match inner.rfind(|c| ends.contains(&c)) {
                Some(end) => (&inner[..end], place(inner[end..].trim_start_matches(|c| ends.contains(&c)))),
                None => in_brackets(inner).unwrap_or((inner, None)),
            }
        }
        None if quoted => in_brackets(text)
            .or_else(|| {
                let (words, last) = text.rsplit_once('\n')?;
                last.starts_with(['\u{2014}', '\u{2013}', '-']).then(|| (words, place(last)))
            })
            .unwrap_or((text, None)),
        None => return None,
    };
    let quote = words.trim();
    (!quote.is_empty()).then(|| LessonPassage { quote: quote.to_owned(), place: at })
}

/// "Words (where they are)".
fn in_brackets(text: &str) -> Option<(&str, Option<String>)> {
    let (words, at) = text.trim_end().strip_suffix(')')?.rsplit_once('(')?;
    (!words.trim().is_empty()).then(|| (words, place(at)))
}

/// "(paragraph 3)" without its brackets.
pub(super) fn place(text: &str) -> Option<String> {
    let before = |c: char| c.is_whitespace() || "([,;:.-\u{2013}\u{2014}".contains(c);
    let mut t = text.trim_start_matches(before).trim_end_matches([' ', '\n', '.', ',', ';']);
    while t.ends_with(')') && t.matches(')').count() > t.matches('(').count() {
        t = t[..t.len() - 1].trim_end();
    }
    let t = t.strip_suffix(']').filter(|t| !t.contains('[')).unwrap_or(t);
    Some(t.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|t| !t.is_empty())
}
