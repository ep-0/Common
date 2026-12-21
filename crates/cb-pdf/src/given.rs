//! Words a page has from elsewhere: a scanned page has none of its own, and the reader gives it those Windows read in
//! its picture (cb-ocr). From then on they are the page's text, for selecting and finding as on any other page.

use std::sync::{Arc, PoisonError};

use crate::{Book, CharBox, PageText};

/// A word and where it stands: left, top, right, bottom in points from the top left corner of the page.
pub type GivenWord = (String, [f32; 4]);

impl PageText {
    /// The text of lines of words: spaces between the words, a line end between the lines. Each word's characters
    /// share its box evenly, and a space stands in the gap between its two words. The lines are put in the order they
    /// are read first (`in_order`), whatever order they come in.
    pub fn of_lines(lines: &[Vec<GivenWord>]) -> PageText {
        let mut page = PageText::default();
        for line in in_order(lines).iter().filter(|l| !l.is_empty()) {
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

/// Parts of one line further apart than this, in heights of the line, stand in two columns.
const WIDEST_GAP: f32 = 1.2;
/// Lines with this many letters or more give the edges of the column of text, and a page needs this many of them.
const LONG: usize = 25;
const ENOUGH: usize = 8;
/// The most letters of a number printed in the margin.
const SHORT: usize = 8;

/// The left, top, right and bottom of some words.
fn bounds(words: &[GivenWord]) -> [f32; 4] {
    words.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, (_, [x0, y0, x1, y1])| {
        [b[0].min(*x0), b[1].min(*y0), b[2].max(*x1), b[3].max(*y1)]
    })
}

/// Whether two lines stand at one height: they share more than half the height of the lower one.
fn level(a: [f32; 4], b: [f32; 4]) -> bool {
    let shared = a[3].min(b[3]) - a[1].max(b[1]);
    shared > 0.5 * (a[3] - a[1]).min(b[3] - b[1])
}

/// The gap across between two lines; less than nothing where they overlap.
fn apart(a: [f32; 4], b: [f32; 4]) -> f32 {
    a[0].max(b[0]) - a[2].min(b[2])
}

fn letters(words: &[GivenWord]) -> usize {
    words.iter().map(|(w, _)| w.chars().filter(|c| !c.is_whitespace()).count()).sum()
}

/// The lines in the order they are read. Windows gives the lines of a picture by the regions it finds in it, not from
/// the top down: a line may come as two halves far apart in the list, and a footnote before the end of the text above
/// it. Parts of one line (at one height) are put together with their words from left to right, unless a gap as wide as
/// one between two columns stands between them; then the lines are taken from the top down, one column after the
/// other where there are columns. Numbers printed just beside the column ("980a 21.") come out of their lines and
/// after the rest, as `reading.rs` does with a page's own text.
fn in_order(lines: &[Vec<GivenWord>]) -> Vec<Vec<GivenWord>> {
    let lines: Vec<Vec<GivenWord>> = lines
        .iter()
        .map(|l| l.iter().filter(|(w, _)| !w.trim().is_empty()).cloned().collect::<Vec<_>>())
        .filter(|l| !l.is_empty())
        .collect();
    if lines.len() < 2 {
        return lines;
    }
    let mut highs: Vec<f32> = lines.iter().map(|l| bounds(l)).map(|b| b[3] - b[1]).collect();
    highs.sort_by(f32::total_cmp);
    let high = highs[highs.len() / 2].max(0.1);
    let widest = WIDEST_GAP * high;
    // Parts of one line, whatever came between them.
    let boxes: Vec<[f32; 4]> = lines.iter().map(|l| bounds(l)).collect();
    let mut group: Vec<usize> = (0..lines.len()).collect();
    fn root(group: &mut [usize], mut i: usize) -> usize {
        while group[i] != i {
            group[i] = group[group[i]];
            i = group[i];
        }
        i
    }
    for i in 0..lines.len() {
        for j in i + 1..lines.len() {
            if level(boxes[i], boxes[j]) && apart(boxes[i], boxes[j]) <= widest {
                let (a, b) = (root(&mut group, i), root(&mut group, j));
                group[a] = b;
            }
        }
    }
    let mut together: Vec<Vec<GivenWord>> = vec![Vec::new(); lines.len()];
    for (i, line) in lines.into_iter().enumerate() {
        let at = root(&mut group, i);
        together[at].extend(line);
    }
    let mut whole: Vec<Vec<GivenWord>> = together.into_iter().filter(|l| !l.is_empty()).collect();
    for line in &mut whole {
        line.sort_by(|a, b| a.1[0].total_cmp(&b.1[0]));
    }
    margins(down(whole, widest, 0), high)
}

/// Lines from the top down. Where lines stand side by side with a wide gap between them, the page has columns (or
/// something beside its column): the lines that cross that gap stand between, and the lines between them are read on
/// the left first, then on the right.
fn down(mut lines: Vec<Vec<GivenWord>>, widest: f32, depth: usize) -> Vec<Vec<GivenWord>> {
    lines.sort_by(|a, b| bounds(a)[1].total_cmp(&bounds(b)[1]));
    if depth >= 3 {
        return lines;
    }
    let boxes: Vec<[f32; 4]> = lines.iter().map(|l| bounds(l)).collect();
    let mut gaps = Vec::new();
    for (i, a) in boxes.iter().enumerate() {
        for b in &boxes[i + 1..] {
            if level(*a, *b) && apart(*a, *b) > widest {
                gaps.push(if a[2] <= b[0] { a[2].midpoint(b[0]) } else { b[2].midpoint(a[0]) });
            }
        }
    }
    let crossing = |x: f32| boxes.iter().filter(|b| b[0] < x && b[2] > x).count();
    let Some(x) = gaps.into_iter().min_by_key(|x| crossing(*x)) else { return lines };
    let mut out = Vec::with_capacity(lines.len());
    let (mut left, mut right) = (Vec::new(), Vec::new());
    for (line, b) in lines.into_iter().zip(boxes) {
        if b[2] <= x {
            left.push(line);
        } else if b[0] >= x {
            right.push(line);
        } else {
            out.extend(down(std::mem::take(&mut left), widest, depth + 1));
            out.extend(down(std::mem::take(&mut right), widest, depth + 1));
            out.push(line);
        }
    }
    out.extend(down(left, widest, depth + 1));
    out.extend(down(right, widest, depth + 1));
    out
}

/// Takes the numbers printed in the margin out of the lines (a short run of words with a figure in it, wholly outside
/// the column's edge), and puts them after the rest, from the top down: there they say where the text stands, and do
/// not come between its words.
fn margins(lines: Vec<Vec<GivenWord>>, high: f32) -> Vec<Vec<GivenWord>> {
    let long: Vec<[f32; 4]> = lines.iter().filter(|l| letters(l) >= LONG).map(|l| bounds(l)).collect();
    if long.len() < ENOUGH {
        return lines;
    }
    let middle = |mut at: Vec<f32>| {
        at.sort_by(f32::total_cmp);
        at[at.len() / 2]
    };
    let (left, right) = (middle(long.iter().map(|b| b[0]).collect()), middle(long.iter().map(|b| b[2]).collect()));
    // An edge counts where most long lines keep to it: in ragged lines a word past the usual end is still the line's.
    let even = |side: usize, edge: f32| long.iter().filter(|b| (b[side] - edge).abs() <= 0.5 * high).count() * 2 >= long.len();
    let (left, right) = (even(0, left).then_some(left), even(2, right).then_some(right));
    let past = 0.15 * high;
    let outside = |w: &GivenWord| left.is_some_and(|l| w.1[2] < l - past) || right.is_some_and(|r| w.1[0] > r + past);
    let number = |run: &[GivenWord]| letters(run) <= SHORT && run.iter().any(|(w, _)| w.chars().any(|c| c.is_ascii_digit()));
    let all = lines.len();
    let (mut body, mut beside) = (Vec::with_capacity(all), Vec::new());
    for mut line in lines {
        if line.iter().all(outside) && number(&line) {
            beside.push(line);
            continue;
        }
        let ahead = line.iter().take_while(|w| left.is_some_and(|l| w.1[2] < l - past)).count();
        let behind = line.iter().rev().take_while(|w| right.is_some_and(|r| w.1[0] > r + past)).count();
        if behind > 0 && behind < line.len() && number(&line[line.len() - behind..]) {
            beside.push(line.split_off(line.len() - behind));
        }
        if ahead > 0 && ahead < line.len() && number(&line[..ahead]) {
            let rest = line.split_off(ahead);
            beside.push(std::mem::replace(&mut line, rest));
        }
        body.push(line);
    }
    // In a list of contents nearly every line ends in a number: there they belong to the lines.
    if beside.len() * 5 > all * 2 {
        return in_lines(body, beside);
    }
    beside.sort_by(|a, b| bounds(a)[1].total_cmp(&bounds(b)[1]));
    body.extend(beside);
    body
}

/// Puts numbers taken out of their lines back where they were.
fn in_lines(mut body: Vec<Vec<GivenWord>>, beside: Vec<Vec<GivenWord>>) -> Vec<Vec<GivenWord>> {
    for words in beside {
        let b = bounds(&words);
        match body.iter_mut().find(|l| level(bounds(l), b)) {
            Some(line) => {
                line.extend(words);
                line.sort_by(|a, b| a.1[0].total_cmp(&b.1[0]));
            }
            None => body.push(words),
        }
    }
    body.sort_by(|a, b| bounds(a)[1].total_cmp(&bounds(b)[1]));
    body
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

    /// A line of words from `x`, each word as many points wide as it has letters times six, a space of four between.
    fn line(words: &str, x: f32, y: f32) -> Vec<GivenWord> {
        let mut at = x;
        words
            .split(' ')
            .map(|w| {
                let wide = 6. * w.chars().count() as f32;
                let word = (w.to_owned(), [at, y, at + wide, y + 10.]);
                at += wide + 4.;
                word
            })
            .collect()
    }

    #[test]
    fn lines_given_by_regions_are_read_from_the_top_down() {
        // As Windows gave page 67: the left halves of the last lines, the footnote and the folio, then the right halves.
        let lines = vec![
            line("The first line", 50., 60.),
            line("it does. Hence", 50., 74.),
            line("are", 50., 88.),
            line("1 a note", 50., 120.),
            line("67", 200., 140.),
            line("the latter are", 134., 75.),
            line("both more intelli-", 72., 89.),
        ];
        let page = PageText::of_lines(&lines);
        assert_eq!(page.text, "The first line\nit does. Hence the latter are\nare both more intelli-\n1 a note\n67");
        assert_eq!(page.chars.len(), page.text.len() - 4);
    }

    #[test]
    fn two_columns_are_read_one_after_the_other() {
        let mut lines = Vec::new();
        for i in 0..4 {
            lines.push(line(&format!("right {i}"), 300., 60. + 14. * i as f32));
            lines.push(line(&format!("left {i}"), 50., 60. + 14. * i as f32));
        }
        lines.push(line("A title across both", 100., 40.));
        let page = PageText::of_lines(&lines);
        assert_eq!(page.text, "A title across both\nleft 0\nleft 1\nleft 2\nleft 3\nright 0\nright 1\nright 2\nright 3");
    }

    #[test]
    fn numbers_beside_the_column_are_taken_out_of_its_lines() {
        // Ten lines of one width; one has "980a 21." just right of it, one "981 b." just left of it.
        let text = "abcdefghij klmnopqrst uvwxyzabcd";
        let mut lines: Vec<Vec<GivenWord>> = (0..10).map(|i| line(text, 50., 60. + 14. * i as f32)).collect();
        let right = bounds(&lines[0])[2];
        lines[2].extend(line("980a 21.", right + 4., 88.));
        let mut beside = line("981 b.", 0., 102.);
        let wide = bounds(&beside)[2];
        beside.iter_mut().for_each(|w| (w.1[0], w.1[2]) = (w.1[0] + 46. - wide, w.1[2] + 46. - wide));
        beside.extend(std::mem::take(&mut lines[3]));
        lines[3] = beside;
        let page = PageText::of_lines(&lines);
        let rows: Vec<&str> = page.text.lines().collect();
        assert_eq!(rows.len(), 12);
        assert!(rows[..10].iter().all(|r| *r == text), "{rows:?}");
        assert_eq!(&rows[10..], ["980a 21.", "981 b."]);
        // A word with a figure in it at the end of a line of the column stays.
        let mut lines: Vec<Vec<GivenWord>> = (0..10).map(|i| line(text, 50., 60. + 14. * i as f32)).collect();
        lines[4] = line("abcdefghij klmnopqrst uvwxyz in 1907", 50., 116.);
        assert!(PageText::of_lines(&lines).text.contains("uvwxyz in 1907\n"));
    }
}
