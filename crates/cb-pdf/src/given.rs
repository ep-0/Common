//! Words a page has from elsewhere: a scanned page has none of its own, and the reader gives it those Windows read in
//! its picture (cb-ocr). From then on they are the page's text, for selecting and finding as on any other page.

use std::sync::{Arc, PoisonError};

use crate::{Book, CharBox, PageText};

/// A word and where it stands: left, top, right, bottom in points from the top left corner of the page.
pub type GivenWord = (String, [f32; 4]);

impl PageText {
    /// The text of lines of words: spaces between the words, a line end between the lines. Each word's characters
    /// share its box evenly, and a space stands in the gap between its two words.
    pub fn of_lines(lines: &[Vec<GivenWord>]) -> PageText {
        let mut page = PageText::default();
        for line in lines.iter().filter(|l| !l.is_empty()) {
            if !page.text.is_empty() {
                page.text.push('\n');
            }
            let mut before: Option<[f32; 4]> = None;
            for (word, [x0, y0, x1, y1]) in line.iter().filter(|(w, _)| !w.trim().is_empty()) {
                let word = word.trim();
                if let Some(b) = before {
                    let (left, right) = (b[2], x0.max(b[2]));
                    page.chars.push(CharBox { at: page.text.len(), x0: left, y0: b[1].min(*y0), x1: right, y1: b[3].max(*y1) });
                    page.text.push(' ');
                }
                let many = word.chars().count().max(1) as f32;
                let wide = (x1 - x0).max(0.) / many;
                for (i, c) in word.chars().enumerate() {
                    let left = x0 + wide * i as f32;
                    page.chars.push(CharBox { at: page.text.len(), x0: left, y0: *y0, x1: left + wide, y1: *y1 });
                    page.text.push(c);
                }
                before = Some([*x0, *y0, *x1, *y1]);
            }
        }
        page
    }
}

impl Book {
    /// Gives a page words from elsewhere: they are its text from now on, while the book is open.
    pub fn give_text(&self, page: usize, text: Arc<PageText>) {
        if page < self.pages() {
            self.inner.given.lock().unwrap_or_else(PoisonError::into_inner).insert(page, text);
        }
    }

    /// The words given to a page, if it was given any.
    pub fn given(&self, page: usize) -> Option<Arc<PageText>> {
        self.inner.given.lock().unwrap_or_else(PoisonError::into_inner).get(&page).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(text: &str, x0: f32, y0: f32, x1: f32) -> GivenWord {
        (text.to_owned(), [x0, y0, x1, y0 + 10.])
    }

    #[test]
    fn lines_of_words_become_a_page() {
        let lines = vec![
            vec![word("All", 50., 60., 68.), word("men", 74., 60., 92.)],
            vec![word("sub-", 50., 78., 74.)],
            vec![word("stance", 50., 96., 86.)],
        ];
        let page = PageText::of_lines(&lines);
        assert_eq!(page.text, "All men\nsub-\nstance");
        assert_eq!(page.chars.len(), page.text.len() - 2, "line ends have no place");
        // The "m" of "men", and the space before it in the gap.
        let m = page.chars.iter().find(|c| c.at == 4).expect("a place");
        assert_eq!((m.x0, m.x1), (74., 80.));
        let space = page.chars.iter().find(|c| c.at == 3).expect("a place");
        assert_eq!((space.x0, space.x1), (68., 74.));
        assert_eq!(page.at(77., 65.), Some(4));
        assert_eq!(page.quote(0..page.text.len()), "All men substance");
        assert_eq!(page.boxes(0..7).len(), 1);
    }

    #[test]
    fn a_given_page_is_found_and_read() {
        let book = Book::from_bytes(crate::made::pictures()).expect("it opens");
        assert!(book.text(1).text.is_empty());
        book.give_text(1, Arc::new(PageText::of_lines(&[vec![word("Wonder", 50., 60., 86.)]])));
        assert_eq!(book.text(1).text, "Wonder");
        let mut found = Vec::new();
        crate::find(&book, "wonder", &mut |page, ranges| {
            found.extend(ranges.into_iter().map(|r| (page, r)));
            true
        });
        assert_eq!(found, [(1, 0..6)]);
    }
}
