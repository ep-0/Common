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

/// Parts of one line are never further apart than this, in heights of the line.
const WIDEST_GAP: f32 = 1.2;
/// The widest space between two words of a line, in heights of the line: a gap between two columns is wider.
const WORD_GAP: f32 = 0.7;
/// Two parts of one line are together no wider than a whole line of the page and this much, in heights of a line.
const SLACK: f32 = 1.5;
/// A part this many times as tall as the page's usual line is a large initial reaching down beside several lines.
const TALL: f32 = 1.8;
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
/// it. Parts of one line (at one height, near each other, and together no wider than a whole line of the page) are put
/// together with their words from left to right; a large initial goes with the first line beside it alone, whether
/// Windows gave it on its own or as a word of any of those lines. Then the lines are taken from the top down, one
/// column after the other where there are columns. Numbers printed just beside the column ("980a 21.") come out of
/// their lines and after the rest, as `reading.rs` does with a page's own text.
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
    // A large initial read as a word of one of the lines it stands beside (of the last as much as of the first: it
    // stands on that one's foot) is taken out of that line, to go with the first of them below. Where no line is near
    // enough for that, it goes back to its own.
    let mut parts: Vec<Vec<GivenWord>> = Vec::with_capacity(lines.len());
    let mut own: Vec<Option<usize>> = Vec::with_capacity(lines.len());
    for line in lines {
        let (initial, rest): (Vec<GivenWord>, Vec<GivenWord>) = line.into_iter().partition(|(_, b)| b[3] - b[1] >= TALL * high);
        if initial.is_empty() || rest.is_empty() {
            parts.push(if rest.is_empty() { initial } else { rest });
            own.push(None);
        } else {
            own.extend([Some(parts.len() + 1), None]);
            parts.extend([initial, rest]);
        }
    }
    let lines = parts;
    // Parts of one line, whatever came between them.
    let boxes: Vec<[f32; 4]> = lines.iter().map(|l| bounds(l)).collect();
    let counts: Vec<usize> = lines.iter().map(|l| letters(l)).collect();
    // A part as tall as several lines is a large initial standing on its own.
    let tall: Vec<bool> = boxes.iter().map(|b| b[3] - b[1] >= TALL * high).collect();
    // How wide a whole line of the page is, where there are enough parts with many letters to tell: the widest of them
    // but a quarter. The last lines of paragraphs are narrower, and so are the halves Windows gave of whole lines, however
    // many of those it gave.
    let mut wide: Vec<f32> = boxes.iter().zip(&counts).filter(|&(_, &n)| n >= LONG).map(|(b, _)| b[2] - b[0]).collect();
    wide.sort_by(f32::total_cmp);
    let full = (wide.len() >= ENOUGH).then(|| wide[wide.len() * 3 / 4]);
    let near = |i: usize, j: usize| level(boxes[i], boxes[j]) && apart(boxes[i], boxes[j]) <= widest;
    // Two parts near each other at one height are one line (two halves Windows gave apart, or a stray word and its line)
    // when together they are no wider than a whole line. Where how wide that is is not known, when one of them is short
    // (a number, a word or two), or when not both are long and no more than a space between words stands between them.
    // Lines of two columns side by side, or a line and a note in the margin beside it, are wider than that or further
    // apart: they stand side by side (`down`).
    let one = |i: usize, j: usize| {
        let (a, b) = (boxes[i], boxes[j]);
        let fewer = counts[i].min(counts[j]);
        near(i, j)
            && match full {
                Some(w) => a[2].max(b[2]) - a[0].min(b[0]) <= w + SLACK * high,
                None => fewer <= SHORT || (fewer < LONG && apart(a, b) <= WORD_GAP * high),
            }
    };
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
            if tall[i] == tall[j] && one(i, j) {
                let (a, b) = (root(&mut group, i), root(&mut group, j));
                group[a] = b;
            }
        }
    }
    // A large initial stands beside the first lines of its paragraph, but belongs to the first of them alone: joined
    // to each line it stands beside, it would make one line of them all.
    for i in (0..lines.len()).filter(|&i| tall[i]) {
        let first = (0..lines.len()).filter(|&j| !tall[j] && near(i, j)).min_by(|&a, &b| boxes[a][1].total_cmp(&boxes[b][1]));
        if let Some(j) = first.or(own[i]) {
            let (a, b) = (root(&mut group, i), root(&mut group, j));
            group[a] = b;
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
    margins(down(whole, 0), high)
}

/// Lines from the top down. Where lines stand side by side (at one height, and not parts of one line, or `in_order`
/// would have joined them), the page has columns or something beside its column: the lines that cross the gap between
/// them stand between, and the lines between those are read on the left first, then on the right.
fn down(mut lines: Vec<Vec<GivenWord>>, depth: usize) -> Vec<Vec<GivenWord>> {
    lines.sort_by(|a, b| bounds(a)[1].total_cmp(&bounds(b)[1]));
    if depth >= 3 {
        return lines;
    }
    let boxes: Vec<[f32; 4]> = lines.iter().map(|l| bounds(l)).collect();
    let mut gaps = Vec::new();
    for (i, a) in boxes.iter().enumerate() {
        for b in &boxes[i + 1..] {
            if level(*a, *b) && apart(*a, *b) > 0. {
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
            out.extend(down(std::mem::take(&mut left), depth + 1));
            out.extend(down(std::mem::take(&mut right), depth + 1));
            out.push(line);
        }
    }
    out.extend(down(left, depth + 1));
    out.extend(down(right, depth + 1));
    out
}

/// Takes the numbers printed in the margin out of the lines (a short run of words with a figure in it, wholly outside
/// the column's edge, the rest of the line keeping to that edge), and puts them after the rest, from the top down:
/// there they say where the text stands, and do not come between its words. A page of two columns is left as it is.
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
    // A long line wholly to one side of these edges is of another column: the edges are one column's, and what stands
    // outside them may be the other's text ("3 Results", "E = mc2"), not a number in its margin.
    if long.iter().any(|b| b[2] <= left || b[0] >= right) {
        return lines;
    }
    // An edge counts where most long lines keep to it: in ragged lines a word past the usual end is still the line's.
    let even = |side: usize, edge: f32| long.iter().filter(|b| (b[side] - edge).abs() <= 0.5 * high).count() * 2 >= long.len();
    let (left, right) = (even(0, left).then_some(left), even(2, right).then_some(right));
    let past = 0.15 * high;
    // The rest of a line a number is taken from keeps to the edge, give or take as much as `even` allows: the last word
    // of a line that runs past the edge is the line's, figure or none.
    let keeps = 0.5 * high;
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
        let n = line.len();
        if behind > 0
            && behind < n
            && number(&line[n - behind..])
            && right.is_some_and(|r| line[n - behind - 1].1[2] <= r + keeps)
        {
            beside.push(line.split_off(n - behind));
        }
        if ahead > 0 && ahead < line.len() && number(&line[..ahead]) && left.is_some_and(|l| line[ahead].1[0] >= l - keeps) {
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

    #[test]
    fn a_short_line_with_a_figure_stays_in_its_column() {
        // Two columns, the right one a line longer, so that the edges most long lines of the page keep to are its; in the
        // left one a heading with a figure in it, which is no number in a margin.
        let mut lines = Vec::new();
        for i in 0..11 {
            let y = 60. + 14. * i as f32;
            let words = if i == 5 { "3 Results".to_owned() } else { format!("left {i:02} abcdefghij klmnopqrstuvwxyz") };
            lines.push(line(&words, 50., y));
            lines.push(line(&format!("right {i:02} abcdefghij klmnopqrstuvwxy"), 300., y));
        }
        let page = PageText::of_lines(&lines);
        let rows: Vec<&str> = page.text.lines().collect();
        assert_eq!(rows.len(), 22, "{rows:?}");
        assert_eq!(rows[5], "3 Results", "{rows:?}");
        assert_eq!(rows[6], "left 06 abcdefghij klmnopqrstuvwxyz", "{rows:?}");
        assert_eq!(rows[11], "right 00 abcdefghij klmnopqrstuvwxy", "{rows:?}");
    }

    #[test]
    fn lines_side_by_side_are_not_made_one() {
        // Two columns with a gutter narrower than a gap Windows may leave between two parts of a line.
        let mut lines = Vec::new();
        for i in 0..10 {
            let y = 60. + 14. * i as f32;
            lines.push(line(&format!("left {i:02} abcdefghij klmnopqrstuvwxyz"), 50., y));
            lines.push(line(&format!("right {i:02} abcdefghij klmnopqrstuvwxy"), 262., y));
        }
        let page = PageText::of_lines(&lines);
        let rows: Vec<&str> = page.text.lines().collect();
        assert_eq!(rows.len(), 20, "{rows:?}");
        assert!(rows[..10].iter().all(|r| r.starts_with("left ")), "{rows:?}");
        assert!(rows[10..].iter().all(|r| r.starts_with("right ")), "{rows:?}");
        // A note in the margin just beside a column: its lines are not read into the column's.
        let text = "abcdefghij klmnopqrst uvwxyzabcd";
        let mut lines: Vec<Vec<GivenWord>> = (0..10).map(|i| line(text, 50., 60. + 14. * i as f32)).collect();
        let end = bounds(&lines[0])[2];
        lines.push(line("Of wisdom", end + 4., 88.));
        lines.push(line("and art", end + 4., 102.));
        let page = PageText::of_lines(&lines);
        let rows: Vec<&str> = page.text.lines().collect();
        assert!(rows[..10].iter().all(|r| *r == text), "{rows:?}");
        assert_eq!(&rows[10..], ["Of wisdom", "and art"]);
    }

    #[test]
    fn a_large_initial_goes_with_its_first_line_alone() {
        // A "W" three lines tall beside the first three lines of a paragraph: given as a line of its own, as a word of the
        // first line, and as a word of the last, on whose foot it stands.
        let cap: GivenWord = ("W".to_owned(), [50., 60., 70., 98.]);
        let rest = [
            line("hen in the course of", 74., 60.),
            line("human events it", 74., 74.),
            line("becomes needful", 74., 88.),
            line("for one people to dissolve", 50., 102.),
        ];
        let read = "W hen in the course of\nhuman events it\nbecomes needful\nfor one people to dissolve";
        let mut alone = vec![vec![cap.clone()]];
        alone.extend(rest.iter().cloned());
        assert_eq!(PageText::of_lines(&alone).text, read);
        let mut within = rest.to_vec();
        within[0].insert(0, cap.clone());
        assert_eq!(PageText::of_lines(&within).text, read);
        let mut last = rest.to_vec();
        last[2].insert(0, cap);
        assert_eq!(PageText::of_lines(&last).text, read);
    }

    #[test]
    fn halves_of_long_lines_are_put_together_however_many() {
        // Thirty long lines, twelve of which Windows gave as two halves of many letters each: more halves than whole
        // lines, so that most parts with many letters are half as wide as a line.
        let (left, right) = ("abcdefghij klmnopqrst uvwxyzabc", "defghijklm nopqrstuvw xyzabcdef");
        let whole = format!("{left} {right}");
        let mut lines = Vec::new();
        for i in 0..30 {
            let y = 60. + 14. * i as f32;
            if (6..12).contains(&i) || (18..24).contains(&i) {
                lines.push(line(left, 50., y));
                lines.push(line(right, 236., y));
            } else {
                lines.push(line(&whole, 50., y));
            }
        }
        let page = PageText::of_lines(&lines);
        let rows: Vec<&str> = page.text.lines().collect();
        assert_eq!(rows.len(), 30, "{rows:?}");
        assert!(rows.iter().all(|r| *r == whole), "{rows:?}");
    }

    #[test]
    fn short_lines_of_two_columns_are_not_made_one() {
        // An index in two columns, with no line long enough to tell how wide a line is, and a gutter as wide as a line is
        // high: wider than a space between words.
        let mut lines = Vec::new();
        for i in 0..6 {
            let y = 60. + 14. * i as f32;
            lines.push(line(&format!("Anaxagoras {i}, 4{i}"), 50., y));
            lines.push(line(&format!("Parmenides {i}, 7{i}"), 152., y));
        }
        let page = PageText::of_lines(&lines);
        let rows: Vec<&str> = page.text.lines().collect();
        assert_eq!(rows.len(), 12, "{rows:?}");
        assert!(rows[..6].iter().all(|r| r.starts_with("Anaxagoras ")), "{rows:?}");
        assert!(rows[6..].iter().all(|r| r.starts_with("Parmenides ")), "{rows:?}");
    }

    #[test]
    fn halves_of_lines_are_put_together_on_a_page_of_whole_lines() {
        // As Windows gave page 67, below whole lines enough to tell how wide a line is: the left halves of the last two
        // lines, the footnote and the folio, then the right halves.
        let whole = "abcdefghijklmno pqrstuvwxyzabcd efghijklmnopqr";
        let mut lines: Vec<Vec<GivenWord>> = (0..9).map(|i| line(whole, 50., 60. + 14. * i as f32)).collect();
        lines.push(line("it does. Hence the latter are", 50., 186.));
        lines.push(line("gent and more able to learn", 50., 200.));
        lines.push(line("1 a note", 50., 230.));
        lines.push(line("67", 180., 250.));
        lines.push(line("both more intelli-", 218., 187.));
        lines.push(line("than those which", 206., 201.));
        let page = PageText::of_lines(&lines);
        let rows: Vec<&str> = page.text.lines().collect();
        assert!(rows[..9].iter().all(|r| *r == whole), "{rows:?}");
        assert_eq!(
            &rows[9..],
            ["it does. Hence the latter are both more intelli-", "gent and more able to learn than those which", "1 a note", "67"]
        );
    }
}
