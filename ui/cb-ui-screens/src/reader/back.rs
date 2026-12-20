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

/// The fewest letters of a mark that is found inside a longer quotation: a word or two is in many quotations.
const LEAST: usize = 12;

/// The mark the words were quoted from: the one whose words are the quotation's; else the longest whose words are in
/// the quotation, or whose opening is. The first in the book when two are as good.
pub(super) fn quoted_from<'a>(marks: &'a [BookMark], words: &str) -> Option<&'a BookMark> {
    let words = bare(words);
    if words.is_empty() {
        return None;
    }
    let opening = |m: &BookMark| bare(&m.words).chars().take(40).collect::<String>();
    let mut marks: Vec<&BookMark> = marks.iter().collect();
    marks.sort_by_key(|m| (m.page, m.start));
    let exact = marks.iter().find(|m| bare(&m.words) == words);
    let inside = |b: String| (b.len() >= LEAST && words.contains(&b)).then_some(b.len());
    let whole = || marks.iter().filter_map(|m| Some((m, inside(bare(&m.words))?))).min_by_key(|(_, n)| Reverse(*n));
    let begun = || marks.iter().filter_map(|m| Some((m, inside(opening(m))?))).min_by_key(|(_, n)| Reverse(*n));
    exact.or_else(|| whole().or_else(begun).map(|(m, _)| m)).copied()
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
        let found = quoted_from(&self.marks, &asked.words).map(|m| (m.page as usize, m.start as usize));
        let by_label = || asked.label.as_ref().and_then(|l| open.labels.iter().position(|x| x == l)).map(|p| (p, usize::MAX));
        let Some((page, start)) = found.or_else(by_label) else { return };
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
        assert_eq!(quoted_from(&marks, "Courage is a virtue of the soul").map(|m| m.page), None);
    }

    #[test]
    fn a_footnote_names_its_page() {
        assert_eq!(page_in_note("Aristotle, Metaphysics, p. 214.").as_deref(), Some("214"));
        assert_eq!(page_in_note("Aristotle, Metaphysics, pp. 214\u{2013}215.").as_deref(), Some("214"));
        assert_eq!(page_in_note("Warnock, Existentialism, 45.").as_deref(), Some("45"));
        assert_eq!(page_in_note("Plato, Republic 514a.").as_deref(), None);
    }
}
