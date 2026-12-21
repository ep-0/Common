//! From a quotation in the essay back to its page: the book opens there, with the passage it was taken from in sight.

use std::cmp::Reverse;

use cb_types::BookMark;
use gpui_kit::Context;

use super::ReaderScreen;

/// What is asked to be shown, until the pages are there.
pub(super) struct Quoted {
    /// The words of the quotation as they stand in the essay.
    pub(super) words: String,
    /// The page as printed, from the footnote, for when no mark has the words.
    label: Option<String>,
}

/// Letters and digits only, in small letters: the essay and the book may differ in quotation marks, dashes and spaces.
fn bare(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// The letters and digits of the text as `bare` gives them, and where its words begin and end among them. An
/// apostrophe does not part a word ("don't").
fn bare_with_ends(text: &str) -> (String, Vec<usize>) {
    let mut letters = String::new();
    let mut ends = vec![0];
    for c in text.chars() {
        if c.is_alphanumeric() {
            letters.extend(c.to_lowercase());
        } else if !matches!(c, '\'' | '\u{2019}') && ends.last() != Some(&letters.len()) {
            ends.push(letters.len());
        }
    }
    if ends.last() != Some(&letters.len()) {
        ends.push(letters.len());
    }
    (letters, ends)
}

/// Whether the letters of a mark stand in a text's letters as whole words: beginning and ending where its words do, so
/// that "art" is not found in "the start".
fn stands_whole(letters: &str, ends: &[usize], mark: &str) -> bool {
    let mut from = 0;
    while let Some(at) = letters.get(from..).and_then(|rest| rest.find(mark)).map(|i| from + i) {
        if ends.binary_search(&at).is_ok() && ends.binary_search(&(at + mark.len())).is_ok() {
            return true;
        }
        from = at + letters[at..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

/// What the text holds between quotation marks, each as `bare` gives it: a short quotation stands so in the essay.
fn in_quotation_marks(text: &str) -> Vec<String> {
    let mut held = Vec::new();
    for (open, close) in [('\u{201c}', '\u{201d}'), ('"', '"'), ('\u{ab}', '\u{bb}')] {
        let mut rest = text;
        while let Some(at) = rest.find(open) {
            let after = &rest[at + open.len_utf8()..];
            let Some(end) = after.find(close) else { break };
            held.push(bare(&after[..end]));
            rest = &after[end + close.len_utf8()..];
        }
    }
    held
}

/// The fewest letters of a mark, or of its opening, that is found anywhere inside a longer quotation: a word or two is
/// in many paragraphs, and inside longer words ("art" in "start"). A shorter one is found only as whole words, on the
/// page the footnote names, or as all that a pair of quotation marks holds.
const LEAST: usize = 12;

/// The mark the words were quoted from (as `quoted_from_page`), when no page is named.
pub(super) fn quoted_from<'a>(marks: &'a [BookMark], words: &str) -> Option<&'a BookMark> {
    quoted_from_page(marks, words, None)
}

/// The mark the words were quoted from, as `marks_quoted` finds it: the one it is sure of, else the other.
pub(super) fn quoted_from_page<'a>(marks: &'a [BookMark], words: &str, page: Option<&str>) -> Option<&'a BookMark> {
    let (sure, unsure) = marks_quoted(marks, words, page);
    sure.or(unsure)
}

/// The mark the words were quoted from (the words may be the whole paragraph that has the quotation), and how sure that
/// is. Sure: the one whose words are the quotation's; else the longest whose words are in it, first among those on the
/// page the footnote names; else the longest whose opening is in it. Less sure, and so after the page the footnote
/// names: a short mark whose words are all that a pair of quotation marks holds, off that page. The first in the book
/// when two are as good.
fn marks_quoted<'a>(marks: &'a [BookMark], words: &str, page: Option<&str>) -> (Option<&'a BookMark>, Option<&'a BookMark>) {
    let quoted = in_quotation_marks(words);
    let (words, ends) = bare_with_ends(words);
    if words.is_empty() {
        return (None, None);
    }
    let opening = |m: &BookMark| bare(&m.words).chars().take(40).collect::<String>();
    let mut marks: Vec<&BookMark> = marks.iter().collect();
    marks.sort_by_key(|m| (m.page, m.start));
    let exact = marks.iter().find(|m| bare(&m.words) == words);
    let named = |m: &BookMark| page.is_some_and(|p| m.label == p);
    let inside = |b: String| (b.len() >= LEAST && words.contains(&b)).then_some(b.len());
    // A short mark on the page the footnote names, as whole words of the paragraph.
    let short_here = |m: &BookMark, b: &str| !b.is_empty() && b.len() < LEAST && named(m) && stands_whole(&words, &ends, b);
    let whole = || {
        let found = marks.iter().filter_map(|m| {
            let b = bare(&m.words);
            let n = b.len();
            ((n >= LEAST && words.contains(&b)) || short_here(m, &b)).then_some((m, n))
        });
        found.min_by_key(|(m, n)| (Reverse(named(m)), Reverse(*n)))
    };
    let begun = || {
        let found = marks.iter().filter_map(|m| Some((m, inside(opening(m))?)));
        found.min_by_key(|(_, n)| Reverse(*n))
    };
    let sure = exact.or_else(|| whole().or_else(begun).map(|(m, _)| m)).copied();
    let unsure = || marks.iter().find(|m| quoted.iter().any(|q| !q.is_empty() && *q == bare(&m.words))).copied();
    (sure, if sure.is_some() { None } else { unsure() })
}

/// The page a footnote names, from its last part: "Aristotle, *Metaphysics*, p. 214." gives "214".
pub(crate) fn page_in_note(note: &str) -> Option<String> {
    let last = note.trim().trim_end_matches('.').rsplit(',').next()?.trim();
    let last = ["pp.", "p."].iter().find_map(|p| last.strip_prefix(p)).unwrap_or(last).trim();
    let first = last.split(['\u{2013}', '-']).next()?.trim();
    (!first.is_empty() && !first.contains(' ')).then(|| first.to_owned())
}

impl ReaderScreen {
    /// Shows where a quotation was taken from: the page of the mark that has its words, else the page the footnote
    /// names. Before the pages are there, it is shown as soon as they are.
    pub fn show_quoted(&mut self, words: String, label: Option<String>, cx: &mut Context<Self>) {
        self.quoted = Some(Quoted { words, label });
        self.show_quoted_now(cx);
    }

    /// Shows what was asked, once the pages and the marks are there.
    pub(super) fn show_quoted_now(&mut self, cx: &mut Context<Self>) {
        if self.epub.is_some() {
            if let Some(asked) = self.quoted.take() {
                self.show_quoted_epub(&asked.words, cx);
            }
            return;
        }
        let Some(open) = &self.open else { return };
        let Some(asked) = self.quoted.take() else { return };
        let (sure, unsure) = marks_quoted(&self.marks, &asked.words, asked.label.as_deref());
        let at = |m: &BookMark| (m.page as usize, m.start as usize);
        let by_label = || asked.label.as_ref().and_then(|l| open.labels.iter().position(|x| x == l)).map(|p| (p, usize::MAX));
        // A mark the reader is less sure of comes after the page the footnote names.
        let Some((page, start)) = sure.map(at).or_else(by_label).or_else(|| unsure.map(at)) else { return };
        let page = page.min(open.sizes.len().saturating_sub(1));
        // The line of the words a little under the top of the window, or the top of the page.
        let height = open.sizes.get(page).map_or(1., |s| s.1.max(1.));
        let book = open.book.clone();
        let top = move |text: &cb_pdf::PageText| {
            let y = text.chars.iter().find(|c| c.at >= start).map_or(0., |c| c.y0);
            ((y - 0.08 * height) / height).clamp(0., 1.)
        };
        if start == usize::MAX {
            self.wanted = Some((page, 0.));
            return cx.notify();
        }
        if let Some(text) = self.texts.get(&page) {
            self.wanted = Some((page, top(text)));
            return cx.notify();
        }
        // The page's text may take a while to be read: the page is shown at once, and its line once the text is there.
        self.wanted = Some((page, 0.));
        cx.notify();
        let reading = cx.background_executor().spawn(async move { book.text_shared(page) });
        cx.spawn(async move |this, cx| {
            let text = reading.await;
            this.update(cx, |this, cx| {
                // Unless one has gone elsewhere meanwhile.
                let still = this.wanted.map_or(this.place().0 == page, |(p, gone)| (p, gone) == (page, 0.));
                this.texts.entry(page).or_insert_with(|| text.clone());
                if still {
                    this.wanted = Some((page, top(&text)));
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mark(page: u32, words: &str) -> BookMark {
        BookMark {
            id: cb_types::BookMarkId::new(),
            book: cb_types::BookId::new(),
            page,
            start: 0,
            end: words.len() as u32,
            words: words.into(),
            label: (214 + page).to_string(),
            created_at: cb_types::Timestamp::now(),
        }
    }

    #[test]
    fn a_quotation_finds_the_mark_it_was_taken_from() {
        let marks = [mark(1, "Wisdom is knowledge about certain"), mark(0, "All men by nature")];
        let found = quoted_from(&marks, "\u{201c}All men by nature\u{201d}");
        assert_eq!(found.map(|m| m.page), Some(0));
        let long = "> Wisdom is knowledge about certain principles and causes.";
        assert_eq!(quoted_from(&marks, long).map(|m| m.page), Some(1));
        assert!(quoted_from(&marks, "Something else entirely").is_none());
    }

    #[test]
    fn the_mark_that_is_the_quotation_wins_over_a_word_marked_earlier() {
        let whole = "the good of man is an activity of the soul in accordance with virtue";
        let marks = [mark(0, "virtue"), mark(1, "activity of the soul"), mark(3, whole)];
        assert_eq!(quoted_from(&marks, &format!("\u{201c}{whole}\u{201d}")).map(|m| m.page), Some(3));
        assert_eq!(quoted_from(&marks, "virtue").map(|m| m.page), Some(0));
        // Inside a longer quotation, the longest mark in it; a single word is not enough.
        let longer = format!("{whole}, and if there are more than one virtue, in accordance with the best");
        assert_eq!(quoted_from(&marks, &longer).map(|m| m.page), Some(3));
        assert!(quoted_from(&marks, "Courage is a virtue of the soul").is_none());
    }

    #[test]
    fn a_short_mark_is_not_found_inside_longer_words_or_off_the_page_named() {
        // The quotation was cut, so its own mark is no longer in the paragraph; marks of a word elsewhere are no guide.
        let marks = [mark(0, "art"), mark(6, "virtue"), mark(3, "the whole of the passage as it was quoted before it was cut")];
        let paragraph = "And so, he says at the start, virtue is a habit.";
        assert!(quoted_from_page(&marks, paragraph, Some("217")).is_none(), "the page the footnote names is shown");
        assert!(quoted_from(&marks, paragraph).is_none());
        // On the page the footnote names, a short mark is found as whole words, but not inside a longer word.
        assert_eq!(quoted_from_page(&marks, paragraph, Some("220")).map(|m| m.page), Some(6));
        assert!(quoted_from_page(&marks, paragraph, Some("214")).is_none(), "\"art\" in \"start\"");
        // All that a pair of quotation marks holds is a quotation, but less sure than the page the footnote names.
        let set_apart = "As he says, \u{201c}virtue\u{201d}, and no more.";
        assert_eq!(quoted_from(&marks, set_apart).map(|m| m.page), Some(6));
        let (sure, unsure) = marks_quoted(&marks, set_apart, Some("217"));
        assert_eq!((sure.map(|m| m.page), unsure.map(|m| m.page)), (None, Some(6)));
        // Words are told apart where they begin and end, and an apostrophe does not part one.
        let (letters, ends) = bare_with_ends("It isn\u{2019}t art.");
        assert_eq!((letters.as_str(), ends.as_slice()), ("itisntart", &[0, 2, 6, 9][..]));
        assert!(stands_whole(&letters, &ends, "art") && !stands_whole(&letters, &ends, "isn"));
    }

    #[test]
    fn a_short_mark_quoted_in_a_paragraph_is_found() {
        // The words asked for are the whole paragraph that holds the footnote's mark.
        let marks = [mark(0, "virtue"), mark(2, "Know thyself"), mark(5, "Know thyself")];
        let paragraph = "The oracle said \u{201c}Know thyself\u{201d}, and Socrates took it as his task.";
        assert_eq!(quoted_from(&marks, paragraph).map(|m| m.page), Some(2));
        // The page the footnote names chooses between marks of the same words.
        assert_eq!(quoted_from_page(&marks, paragraph, Some("219")).map(|m| m.page), Some(5));
        // There, even a shorter one wins.
        let marks = [mark(1, "Know thyself"), mark(3, "thyself")];
        assert_eq!(quoted_from_page(&marks, paragraph, Some("217")).map(|m| m.page), Some(3));
        assert_eq!(quoted_from_page(&marks, paragraph, Some("300")).map(|m| m.page), Some(1));
    }

    #[test]
    fn a_footnote_names_its_page() {
        assert_eq!(page_in_note("Aristotle, Metaphysics, p. 214.").as_deref(), Some("214"));
        assert_eq!(page_in_note("Aristotle, Metaphysics, pp. 214\u{2013}215.").as_deref(), Some("214"));
        assert_eq!(page_in_note("Warnock, Existentialism, 45.").as_deref(), Some("45"));
        assert_eq!(page_in_note("Plato, Republic 514a.").as_deref(), None);
    }
}
