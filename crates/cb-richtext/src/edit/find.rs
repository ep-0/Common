//! Find and replace over the document. A match lies inside one block; what replaces it takes the formatting of its first
//! letter, and everything around it stays as it was.

use std::ops::Range;
use std::time::Instant;

use unicode_segmentation::GraphemeCursor;

use super::{EditIntent, Editor, Position, Selection, Step};
use crate::inline::ATOM_CHAR;
use crate::{BlockId, Inline, Style};

/// What counts as a match.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FindOptions {
    /// "Being" does not find "being".
    pub match_case: bool,
    /// "art" does not find "party".
    pub whole_words: bool,
}

/// Text as it is compared: quotes, dashes and the ellipsis as the keyboard has them if `marks`, and lower case unless
/// case matters.
/// `at` gives, for each byte that begins a letter of the original, where that letter was.
struct Folded {
    text: String,
    /// Pairs of (place in `text`, place in the original), one for each letter and one for the end.
    at: Vec<(usize, usize)>,
}

impl Folded {
    fn new(original: &str, match_case: bool, marks: bool) -> Self {
        let mut text = String::with_capacity(original.len());
        let mut at = Vec::with_capacity(original.len() + 1);
        for (i, c) in original.char_indices() {
            at.push((text.len(), i));
            let c = match c {
                c if !marks => c,
                '\u{2018}' | '\u{2019}' => '\'',
                '\u{201c}' | '\u{201d}' => '"',
                '\u{a0}' => ' ',
                '\u{2013}' | '\u{2014}' | '\u{2026}' => {
                    text.push_str(match c {
                        '\u{2013}' => "--",
                        '\u{2014}' => "---",
                        _ => "...",
                    });
                    continue;
                }
                c => c,
            };
            if match_case { text.push(c) } else { text.extend(c.to_lowercase()) }
        }
        at.push((text.len(), original.len()));
        Self { text, at }
    }

    /// The place in the original of a place in `text`, if a letter of the original begins there.
    fn original(&self, folded: usize) -> Option<usize> {
        self.at.binary_search_by_key(&folded, |&(f, _)| f).ok().map(|i| self.at[i].1)
    }
}

fn in_a_word(c: Option<char>) -> bool {
    c.is_some_and(char::is_alphanumeric)
}

/// Whether nothing is cut off at `at`: not the accent from its letter, nor half an emoji.
fn is_boundary(text: &str, at: usize) -> bool {
    GraphemeCursor::new(at, text.len(), true).is_boundary(text, 0).unwrap_or(true)
}

/// The places `query` is found in `text`, which never overlap. In `code` every character stands for itself, and so does a
/// mark that is looked for by itself: whoever replaces "--" does not mean the dashes that are right.
fn matches(text: &str, query: &str, how: FindOptions, code: bool) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let marks = !code && query.chars().any(char::is_alphanumeric);
    let query = Folded::new(query, how.match_case, marks).text;
    if query.is_empty() {
        return out;
    }
    let folded = Folded::new(text, how.match_case, marks);
    let mut from = 0;
    while let Some(i) = folded.text[from..].find(&query) {
        let start = from + i;
        let end = start + query.len();
        let found = folded.original(start).zip(folded.original(end)).map(|(s, e)| s..e).filter(|r| {
            let begins = !how.whole_words
                || !(in_a_word(text[..r.start].chars().next_back()) && in_a_word(text[r.start..].chars().next()));
            let ends = !how.whole_words
                || !(in_a_word(text[..r.end].chars().next_back()) && in_a_word(text[r.end..].chars().next()));
            // A footnote mark, a citation or a picture is not a letter, so none is ever part of what was found.
            let letters = !text[r.clone()].contains(ATOM_CHAR);
            letters && begins && ends && is_boundary(text, r.start) && is_boundary(text, r.end)
        });
        from = match found {
            Some(r) => {
                out.push(r);
                end
            }
            None => start + folded.text[start..].chars().next().map_or(1, char::len_utf8),
        };
    }
    out
}

impl Editor {
    /// Where `query` is found, in document order. Rules, tables and other blocks kept as they were written are not searched.
    pub fn find(&self, query: &str, how: FindOptions) -> Vec<(BlockId, Range<usize>)> {
        let searched = self.doc.blocks.iter().filter(|b| !b.kind.is_atomic());
        searched.flat_map(|b| matches(&b.inline.text, query, how, b.kind.is_code()).into_iter().map(|r| (b.id, r))).collect()
    }

    /// Replaces one match, as one undo step, and puts the caret after it.
    pub fn replace_match(&mut self, (block, range): (BlockId, Range<usize>), with: &str, now: Instant) {
        self.history.barrier();
        self.run(EditIntent::Other, now, |ed, steps| {
            ed.replace_in(steps, block, range.clone(), with);
            ed.sel = Selection::caret(Position { block, offset: range.start + with.len() });
        });
        self.history.barrier();
    }

    /// Replaces every match as one undo step, and gives back how many there were. The caret stays by the word it was at.
    pub fn replace_all(&mut self, query: &str, how: FindOptions, with: &str, now: Instant) -> usize {
        let found = self.find(query, how);
        if found.is_empty() {
            return 0;
        }
        let caret = self.anchor_at(self.sel.head);
        self.history.barrier();
        self.run(EditIntent::Other, now, |ed, steps| {
            // From the end, so the places still to come are where they were.
            for (block, range) in found.iter().rev() {
                ed.replace_in(steps, *block, range.clone(), with);
            }
            ed.sel = Selection::caret(ed.resolve_anchor(caret));
        });
        self.history.barrier();
        found.len()
    }

    /// Puts `with` in place of `range` of `block`, in the style of the first letter it replaces (its link too).
    pub(super) fn replace_in(&mut self, steps: &mut Vec<Step>, block: BlockId, range: Range<usize>, with: &str) {
        let b = &self.doc.blocks[self.ix(block)];
        let first = b.inline.text[range.clone()].chars().next().map_or(0, char::len_utf8);
        let style = if b.kind.is_textual() { b.inline.style_at(range.start + first) } else { Style::plain() };
        let style = Style { atom: None, ..style };
        let with = Inline::styled(with, style);
        self.text_step(steps, block, range, with);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CASE: FindOptions = FindOptions { match_case: true, whole_words: false };
    const WORDS: FindOptions = FindOptions { match_case: false, whole_words: true };
    const ANY: FindOptions = FindOptions { match_case: false, whole_words: false };

    fn found(text: &str, query: &str, how: FindOptions) -> Vec<String> {
        matches(text, query, how, false).into_iter().map(|r| text[r].to_owned()).collect()
    }

    #[test]
    fn matches_follow_case_words_and_letters() {
        assert_eq!(found("Being and being", "being", ANY), ["Being", "being"]);
        assert_eq!(found("Being and being", "being", CASE), ["being"]);
        assert_eq!(found("ÜBER allem, über alles", "über", ANY), ["ÜBER", "über"]);
        assert_eq!(found("Art, a party, art", "art", WORDS), ["Art", "art"]);
        assert_eq!(found("aaaa", "aa", ANY), ["aa", "aa"], "they never overlap");
        // A query that is not a word itself is found all the same.
        assert_eq!(found("time? (time)", "?", WORDS), ["?"]);
        // Quotes as the editor and the keyboard write them.
        assert_eq!(found("It\u{2019}s a \u{201c}thing\u{201d}", "it's a \"thing\"", ANY).len(), 1);
        assert_eq!(found("It's a \"thing\"", "it\u{2019}s a \u{201c}thing\u{201d}", ANY).len(), 1);
        assert_eq!(found("so \u{2013} no\u{2026} a\u{2014}b", "so -- no...", ANY), ["so \u{2013} no\u{2026}"]);
        assert_eq!(found("a...", "a\u{2026}", ANY), ["a..."]);
        assert!(found("a\u{2014}b\u{2026}", "-", ANY).is_empty() && found("b\u{2026}", ".", ANY).is_empty());
        // Letters that get longer or shorter in lower case, before and in the match.
        assert_eq!(found("İİ \u{1e9e} time", "time", ANY), ["time"]);
        assert_eq!(found("İstanbul", "İ", ANY), ["İ"]);
        assert!(found("İstanbul", "i", ANY).is_empty(), "half a letter is no match");
        assert!(found("cafe\u{301}", "cafe", ANY).is_empty(), "an accent is never left behind");
        assert!(found("text", "", ANY).is_empty());
    }

    fn replaced(md: &str, query: &str, how: FindOptions, with: &str) -> String {
        let mut ed = Editor::from_markdown(md);
        ed.check_invariants = true;
        ed.replace_all(query, how, with, Instant::now());
        ed.to_markdown()
    }

    #[test]
    fn formatting_around_a_match_is_kept() {
        assert_eq!(replaced("a **bold word** here\n", "word", ANY, "claim"), "a **bold claim** here\n");
        // Half in bold: what replaces it is as its first letter was.
        assert_eq!(replaced("the **old wo**rd here\n", "word", ANY, "claim"), "the **old claim** here\n");
        assert_eq!(replaced("the wo**rd is** here\n", "word", ANY, "claim"), "the claim **is** here\n");
        assert_eq!(
            replaced("see [the text](https://example.org) now\n", "text", ANY, "book"),
            "see [the book](https://example.org) now\n"
        );
        assert_eq!(
            replaced("see [the text](https://example.org) now\n", "text now", ANY, "book"),
            "see [the book](https://example.org)\n"
        );
        assert_eq!(replaced("## On time\n\n- time\n\n> time\n", "time", ANY, "being"), "## On being\n\n- being\n\n> being\n");
        assert_eq!(replaced("cut **this** out\n", "this ", ANY, ""), "cut out\n");
        // What is put in is text, also when it looks like Markdown.
        let md = replaced("a word\n", "word", ANY, "*star* [x](y)");
        assert_eq!(Editor::from_markdown(&md).doc.blocks[0].text(), "a *star* [x](y)");
    }

    #[test]
    fn only_what_was_asked_for_is_replaced() {
        // A mark by itself is that mark and no other.
        assert_eq!(replaced("1914\u{2013}1918 -- the war\n", "--", ANY, "\u{2014}"), "1914\u{2013}1918 \u{2014} the war\n");
        assert_eq!(replaced("\u{2018}Being\u{2019} isn't\n", "'", ANY, "\u{2019}"), "\u{2018}Being\u{2019} isn\u{2019}t\n");
        let code = "so \u{2013} no\n\n```\nso -- no\n```\n";
        assert_eq!(replaced(code, "so \u{2013} no", ANY, "yes"), "yes\n\n```\nso -- no\n```\n");
        // The place of a footnote mark is no letter.
        let notes = "Time[^1] is short.\n\nTime[^2] flies.\n\n[^1]: First note.\n[^2]: Second note.\n";
        let mut ed = Editor::from_markdown(notes);
        let before = ed.to_markdown();
        assert_eq!(ed.replace_all(&format!("Time{ATOM_CHAR}"), ANY, "Hours", Instant::now()), 0);
        assert_eq!(ed.to_markdown(), before);
        assert_eq!(ed.replace_all("Time", ANY, "Hours", Instant::now()), 2);
        assert_eq!(ed.to_markdown(), before.replace("Time", "Hours"));
    }

    #[test]
    fn replacing_everything_is_one_undo_step() {
        let src = "# On time\n\nTime and **time** again, says [time](https://example.org/time).\n\nNo more.\n";
        let mut ed = Editor::from_markdown(src);
        let last = ed.doc.blocks[2].id;
        ed.set_selection(Selection::caret(Position { block: last, offset: 3 }));
        assert_eq!(ed.replace_all("time", ANY, "eternity", Instant::now()), 4);
        let md = ed.to_markdown();
        assert_eq!(md, "# On eternity\n\neternity and **eternity** again, says [eternity](https://example.org/time).\n\nNo more.\n");
        assert_eq!(ed.selection().head, Position { block: last, offset: 3 });
        assert!(ed.undo());
        assert_eq!(ed.to_markdown(), src);
        assert!(!ed.undo(), "there was only one step");
        assert!(ed.redo());
        assert_eq!(ed.to_markdown(), md);
        // A replacement that holds the query is not searched again.
        assert_eq!(replaced("a a a\n", "a", ANY, "aa"), "aa aa aa\n");
    }

    #[test]
    fn one_match_is_replaced_at_a_time() {
        let mut ed = Editor::from_markdown("one two one\n");
        let first = ed.find("one", ANY)[0].clone();
        ed.replace_match(first, "three", Instant::now());
        assert_eq!(ed.to_markdown(), "three two one\n");
        assert_eq!(ed.selection().head.offset, 5);
        assert!(ed.undo());
        assert_eq!(ed.to_markdown(), "one two one\n");
    }
}
