//! Finding words in a book.

use std::ops::Range;

use crate::Book;

/// Every place the words stand, whatever the capitals: page and range in its text. `on` is told after each page and may
/// say stop (false). Line ends count as spaces, a word divided at the end of a line is found, and it does not matter
/// whether quotation marks are curly.
pub fn find(book: &Book, words: &str, on: &mut dyn FnMut(usize, Vec<Range<usize>>) -> bool) {
    let sought = Folded::of(words.trim(), Breaks::Kept).text;
    if sought.is_empty() {
        return;
    }
    for page in 0..book.pages() {
        if !on(page, places(&book.searched(page), &sought)) {
            return;
        }
    }
}

/// Where the words stand on one page, as [`find`] finds them there: for a page whose words came after the book was
/// searched.
pub fn find_on(book: &Book, words: &str, page: usize) -> Vec<Range<usize>> {
    let sought = Folded::of(words.trim(), Breaks::Kept).text;
    if sought.is_empty() || page >= book.pages() {
        return Vec::new();
    }
    places(&book.searched(page), &sought)
}

/// Where the words stand in a text.
fn places(text: &str, sought: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    for breaks in [Breaks::Mended, Breaks::Kept] {
        let folded = Folded::of(text, breaks);
        found.extend(folded.text.match_indices(sought).map(|(i, _)| {
            let end = i + sought.len() - 1;
            folded.from[i]..folded.to[end]
        }));
    }
    found.sort_by_key(|r| (r.start, r.end));
    found.dedup();
    found
}

/// What becomes of a hyphen at the end of a line.
#[derive(Clone, Copy, PartialEq)]
enum Breaks {
    Mended,
    Kept,
}

/// A text with the differences taken out that do not matter, and for each of its bytes the place it comes from.
struct Folded {
    text: String,
    from: Vec<usize>,
    to: Vec<usize>,
}

impl Folded {
    fn of(text: &str, breaks: Breaks) -> Folded {
        let mut f = Folded { text: String::with_capacity(text.len()), from: Vec::new(), to: Vec::new() };
        let mut chars = text.char_indices().peekable();
        while let Some((at, c)) = chars.next() {
            let end = at + c.len_utf8();
            match c {
                '-' | '\u{2010}' | '\u{AD}' if chars.peek().is_some_and(|(_, c)| *c == '\n') => {
                    chars.next();
                    if breaks == Breaks::Kept {
                        f.push("-", at, end);
                    }
                }
                '‘' | '’' => f.push("'", at, end),
                '“' | '”' => f.push("\"", at, end),
                '\u{2010}' | '\u{2011}' => f.push("-", at, end),
                c if c.is_whitespace() => {
                    if !f.text.ends_with(' ') {
                        f.push(" ", at, end);
                    }
                }
                c => match crate::glyphs::ligature(c) {
                    Some(letters) => f.push(letters, at, end),
                    None => c.to_lowercase().for_each(|low| f.push(low.encode_utf8(&mut [0; 4]), at, end)),
                },
            }
        }
        f
    }

    fn push(&mut self, letters: &str, from: usize, to: usize) {
        self.text.push_str(letters);
        self.from.resize(self.text.len(), from);
        self.to.resize(self.text.len(), to);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found<'a>(text: &'a str, words: &str) -> Vec<&'a str> {
        places(text, &Folded::of(words, Breaks::Kept).text).into_iter().map(|r| &text[r]).collect()
    }

    #[test]
    fn words_are_found_across_lines_and_capitals() {
        let text = "The Sub-\nstance of\nthings; a self-\nconscious “thing”. SUBSTANCE";
        assert_eq!(found(text, "substance"), ["Sub-\nstance", "SUBSTANCE"]);
        assert_eq!(found(text, "substance of things"), ["Sub-\nstance of\nthings"]);
        assert_eq!(found(text, "self-conscious"), ["self-\nconscious"]);
        assert_eq!(found(text, "\"thing\""), ["“thing”"]);
        assert!(found(text, "nothing").is_empty());
    }
}
