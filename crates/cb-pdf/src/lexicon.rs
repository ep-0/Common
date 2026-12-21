//! The words of a book, to tell whether the end of a line divides a word: the hidden words of a scan often divide one
//! without a hyphen ("knowl" and "edge."), and only the rest of the book can say that "knowledge" is a word and "knowl"
//! is not.

use std::collections::HashSet;

/// Every word of some texts, in small letters, and those of them that stand somewhere other than at a line's end.
#[derive(Debug, Default)]
pub struct Lexicon {
    words: HashSet<String>,
    inline: HashSet<String>,
}

impl Lexicon {
    /// The words of these texts.
    pub fn of<'a>(texts: impl IntoIterator<Item = &'a str>) -> Lexicon {
        let mut lexicon = Lexicon::default();
        for text in texts {
            lexicon.add(text);
        }
        lexicon
    }

    fn add(&mut self, text: &str) {
        let text = text.to_lowercase();
        let mut start: Option<usize> = None;
        for (i, c) in text.char_indices().chain([(text.len(), ' ')]) {
            match (c.is_alphanumeric(), start) {
                (true, None) => start = Some(i),
                (false, Some(from)) => {
                    let word = &text[from..i];
                    if c != '\n' || i == text.len() {
                        self.inline.insert(word.to_owned());
                    }
                    self.words.insert(word.to_owned());
                    start = None;
                }
                _ => {}
            }
        }
    }

    /// Whether the word (in small letters) stands whole somewhere.
    pub fn has(&self, word: &str) -> bool {
        self.words.contains(word)
    }

    /// Whether it stands somewhere other than at the end of a line.
    pub fn has_inline(&self, word: &str) -> bool {
        self.inline.contains(word)
    }
}

/// What tells whether a word (in small letters) is one, when the end of a line may divide it: the words of a book, a
/// dictionary, or both.
pub trait Words {
    /// Whether it is a word.
    fn has(&self, word: &str) -> bool;
    /// Whether it is a word of its own, not only the first part of one divided at the end of a line.
    fn has_inline(&self, word: &str) -> bool;
}

impl Words for Lexicon {
    fn has(&self, word: &str) -> bool {
        self.words.contains(word)
    }

    fn has_inline(&self, word: &str) -> bool {
        self.inline.contains(word)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_at_the_ends_of_lines_are_told_apart() {
        let lexicon = Lexicon::of(["All knowledge is\nknowl\nedge, Know-", "how. The end"]);
        assert!(lexicon.has("knowledge") && lexicon.has_inline("knowledge"));
        assert!(lexicon.has("knowl") && !lexicon.has_inline("knowl"));
        assert!(lexicon.has("is") && !lexicon.has_inline("is"));
        assert!(lexicon.has_inline("end") && lexicon.has_inline("know"));
        assert!(!lexicon.has("all knowledge"));
    }
}
