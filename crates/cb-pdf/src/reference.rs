//! Classical reference numbers. Plato is cited by the pages and parts of Stephanus's edition (*Republic* 514a),
//! Aristotle by the pages, columns and lines of Bekker's (*Metaphysics* 1028a10). Editions print them in the margin;
//! `reading.rs` keeps them apart from the text and puts them, from the top down, after its lines.
//!
//! Only a clear system is read: when the margin holds anything else, or its numbers do not follow each other, there
//! is no reference, and a footnote gives the page instead.

use std::ops::Range;

use crate::Book;
use crate::words::PageText;

/// Lines with this many letters or more give the edges of the column of text.
const LONG: usize = 25;
/// How many such lines a page needs before anything beside them counts as the margin (as in `reading.rs`).
const ENOUGH: usize = 8;
/// The most letters of a number in the margin.
const SHORT: usize = 8;
/// How many pages back a page or a column printed earlier is looked for.
const BACK: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum System {
    /// Pages and their parts a to e.
    Stephanus,
    /// Pages, their columns a and b, and lines numbered by fives.
    Bekker,
}

/// What one number in the margin says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Said {
    /// Stephanus: a page, a part, or both ("514", "b", "514b"). A page alone begins at its part a.
    Part { page: Option<u32>, part: Option<char> },
    /// Bekker: a page and a column, from its first line or from the line given ("1028a", "1028a10").
    Column { page: u32, column: char, line: Option<u32> },
    /// Bekker: the number of this line in its column.
    Line(u32),
}

/// As much as is known of a reference at a line: the page, the part (Stephanus's letter or Bekker's column), and
/// for Bekker the number of the line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Known {
    page: Option<u32>,
    part: Option<char>,
    line: Option<u32>,
}

/// A line of the page's text and where it stands.
#[derive(Clone, Debug)]
struct Row {
    range: Range<usize>,
    x0: f32,
    x1: f32,
    y0: f32,
    y1: f32,
    /// Its letters, without spaces.
    count: usize,
}

impl Row {
    fn middle(&self) -> f32 {
        self.y0.midpoint(self.y1)
    }

    fn holds(&self, offset: usize) -> bool {
        self.range.contains(&offset) || self.range.end == offset
    }
}

/// The numbers in a page's margin, read as one system.
struct Margin {
    system: System,
    /// Bekker's columns alone, some of them, as a translation prints them ("980a 21.", "981 b."), without the lines
    /// numbered by fives.
    sparse: bool,
    /// The lines of text from the top down.
    body: Vec<Row>,
    /// The lines of the margin, each with the line of text it stands beside (it holds from there down) and what it
    /// says, from the top down.
    said: Vec<(Row, usize, Said)>,
}

/// The lines of a page's text, with the boxes of their letters. Empty lines are left out.
fn rows(text: &PageText) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut start = 0;
    for line in text.text.split('\n') {
        let range = start..start + line.len();
        start = range.end + 1;
        let first = text.chars.partition_point(|c| c.at < range.start);
        let mut row = Row { range: range.clone(), x0: f32::MAX, x1: f32::MIN, y0: f32::MAX, y1: f32::MIN, count: 0 };
        for c in text.chars[first..].iter().take_while(|c| c.at < range.end) {
            if text.text[c.at..].starts_with(char::is_whitespace) {
                continue;
            }
            (row.x0, row.x1, row.y0, row.y1) = (row.x0.min(c.x0), row.x1.max(c.x1), row.y0.min(c.y0), row.y1.max(c.y1));
            row.count += 1;
        }
        if row.count > 0 {
            rows.push(row);
        }
    }
    rows
}

/// "514", "b", "514b", "514 b".
fn stephanus(item: &str) -> Option<Said> {
    let digits = item.bytes().take_while(u8::is_ascii_digit).count();
    let (number, rest) = item.split_at(digits);
    let page = match number {
        "" => None,
        n => Some(n.parse::<u32>().ok().filter(|n| (1..=1700).contains(n))?),
    };
    let mut letters = rest.chars();
    let part = match (letters.next(), letters.next()) {
        (None, _) => None,
        (Some(c @ 'a'..='e'), None) => Some(c),
        _ => return None,
    };
    (page.is_some() || part.is_some()).then_some(Said::Part { page, part })
}

/// "1028a", "1028b", "1028a10", or a line number: "5", "10", "15"; a full stop after it says nothing ("981b.").
fn bekker(item: &str) -> Option<Said> {
    let item = item.strip_suffix('.').unwrap_or(item);
    let digits = item.bytes().take_while(u8::is_ascii_digit).count();
    let (number, rest) = item.split_at(digits);
    let n: u32 = number.parse().ok()?;
    if rest.is_empty() {
        return (n % 5 == 0 && (5..=45).contains(&n)).then_some(Said::Line(n));
    }
    let column = rest.chars().next().filter(|c| matches!(c, 'a' | 'b'))?;
    let line = match &rest[1..] {
        "" => None,
        l => Some(l.parse::<u32>().ok().filter(|l| (1..=45).contains(l))?),
    };
    (1..=1462).contains(&n).then_some(Said::Column { page: n, column, line })
}

/// The column before this one: 1028b comes after 1028a, 1028a after 1027b.
fn column_before(page: u32, column: char) -> (u32, char) {
    if column == 'b' { (page, 'a') } else { (page.saturating_sub(1), 'b') }
}

fn letter_before(part: char) -> Option<char> {
    (part > 'a').then(|| char::from(part as u8 - 1))
}

impl Margin {
    /// The page's margin, when what stands there is clearly one of the two systems.
    fn of(text: &PageText) -> Option<Margin> {
        let rows = rows(text);
        let long: Vec<&Row> = rows.iter().filter(|r| r.count >= LONG).collect();
        if long.len() < ENOUGH {
            return None;
        }
        let edge = |mut at: Vec<f32>| {
            at.sort_by(f32::total_cmp);
            at[at.len() / 10]
        };
        let left = edge(long.iter().map(|r| r.x0).collect());
        let right = -edge(long.iter().map(|r| -r.x1).collect());
        let mut high: Vec<f32> = long.iter().map(|r| r.y1 - r.y0).collect();
        high.sort_by(f32::total_cmp);
        // A letter's box is a little higher than its size.
        let size = high[high.len() / 2] / 1.02;
        // Some editions set their numbers a fraction of a letter beside the column (`reading.rs` keeps them apart).
        let aside = |r: &Row| r.count <= SHORT && (r.x1 < left - 0.15 * size || r.x0 > right + 0.15 * size);
        let (mut beside, mut body): (Vec<Row>, Vec<Row>) = rows.into_iter().partition(aside);
        if beside.is_empty() {
            return None;
        }
        body.sort_by(|a, b| a.middle().total_cmp(&b.middle()));
        beside.sort_by(|a, b| a.middle().total_cmp(&b.middle()));
        let items: Vec<String> =
            beside.iter().map(|r| text.text[r.range.clone()].split_whitespace().collect::<String>()).collect();
        let read = |read: fn(&str) -> Option<Said>| items.iter().map(|i| read(i)).collect::<Option<Vec<Said>>>();
        let (system, sparse, said) = match (read(bekker), read(stephanus)) {
            (Some(said), _) if Self::is_bekker(&said) => (System::Bekker, false, said),
            (_, Some(said)) if said.iter().any(|s| matches!(s, Said::Part { part: Some(_), .. })) => {
                (System::Stephanus, false, said)
            }
            // Columns alone are Bekker's only if the pages near say so too (`sparse`).
            (Some(said), _) if said.iter().all(|s| matches!(s, Said::Column { .. })) => (System::Bekker, true, said),
            _ => return None,
        };
        if system == System::Stephanus && !Self::one_page(&said) {
            return None;
        }
        // A number of the margin stands beside the first line of text whose middle is not much above its own.
        let line_at = |row: &Row| body.partition_point(|b| b.middle() < row.middle() - 0.5 * size);
        let said = beside.into_iter().zip(said).map(|(row, said)| (line_at(&row), row, said));
        let said: Vec<(Row, usize, Said)> = said.map(|(at, row, said)| (row, at, said)).collect();
        let margin = Margin { system, sparse, body, said };
        margin.in_order().then_some(margin)
    }

    /// Bekker's columns marked on the page, from the top down, each with its line when one is given.
    fn columns(&self) -> Vec<(usize, Known)> {
        let column = |(_, from, said): &(Row, usize, Said)| match *said {
            Said::Column { page, column, line } => Some((*from, Known { page: Some(page), part: Some(column), line })),
            _ => None,
        };
        self.said.iter().filter_map(column).collect()
    }

    /// Where only some columns are marked: what holds at a line of text. A line takes the last mark at or above it, as
    /// printed (with its line, when one is given). Above the first mark, a mark that begins a column ("981 b.") says the
    /// column before it; one further down a column says nothing, unless the last mark before the page is in the same
    /// column. Where the next mark on the page is another column further down it ("980b 21." after "980a 21."), that
    /// column began somewhere between, unmarked: there nothing is known but the line of the mark itself.
    fn sparse_at(&self, at: usize, carried: Known) -> Option<Known> {
        let marks = self.columns();
        match marks.iter().rposition(|(from, _)| *from <= at) {
            Some(i) => {
                let (from, mark) = marks[i];
                let unclear = marks.get(i + 1).is_some_and(|(_, next)| {
                    next.line.is_some_and(|l| l > 1) && (next.page, next.part) != (mark.page, mark.part)
                });
                (from == at || !unclear).then_some(mark)
            }
            None => {
                let (_, first) = marks.first()?;
                match first.line {
                    None | Some(1) => {
                        let (page, part) = column_before(first.page?, first.part?);
                        Some(Known { page: Some(page), part: Some(part), line: None })
                    }
                    Some(_) => Some(carried).filter(|c| c.page.is_some() && (c.page, c.part) == (first.page, first.part)),
                }
            }
        }
    }

    /// Line numbers make it Bekker's: two of them, or one and a column.
    fn is_bekker(said: &[Said]) -> bool {
        let lines = said.iter().filter(|s| matches!(s, Said::Line(_))).count();
        let columns = said.iter().any(|s| matches!(s, Said::Column { .. }));
        lines >= 2 || (lines == 1 && columns)
    }

    /// Stephanus's numbers on one page of a book name one of his pages, or one and the next. Beside the letters of the
    /// parts, a bare number that is a multiple of five is the line of a Greek text, not a page: such a margin is not
    /// read, as the numbers could be either.
    fn one_page(said: &[Said]) -> bool {
        let pages: Vec<u32> = said.iter().filter_map(|s| if let Said::Part { page, .. } = s { *page } else { None }).collect();
        let lines = said.iter().any(|s| matches!(s, Said::Part { page: Some(n), part: None } if n % 5 == 0 && *n <= 45));
        let (most, least) = (pages.iter().max(), pages.iter().min());
        !lines && most.zip(least).is_none_or(|(most, least)| most - least <= 1)
    }

    /// Whether the page's Stephanus numbers go on from the page the pages before it ended at: the first page it prints
    /// is the same one, or the next. (`one_page` keeps the rest of its pages to one more.)
    fn goes_on_from(&self, carried: Known) -> bool {
        let page = |(_, _, s): &(Row, usize, Said)| if let Said::Part { page, .. } = s { *page } else { None };
        let first = self.said.iter().filter_map(page).min();
        self.system != System::Stephanus || first.zip(carried.page).is_none_or(|(p, c)| p == c || p == c + 1)
    }

    /// Whether the numbers follow each other down the page, as they do in an edition.
    fn in_order(&self) -> bool {
        let mut last = Known::default();
        for (_, _, said) in &self.said {
            match *said {
                Said::Part { page: Some(page), part } => {
                    if last.page.is_some_and(|p| page <= p) {
                        return false;
                    }
                    last = Known { page: Some(page), part: Some(part.unwrap_or('a')), line: None };
                }
                Said::Part { page: None, part } => {
                    if last.part.is_some_and(|p| part.is_some_and(|q| q <= p)) {
                        return false;
                    }
                    last.part = part;
                }
                Said::Column { page, column, line } => {
                    if last.page.zip(last.part).is_some_and(|before| (page, column) <= before) {
                        return false;
                    }
                    last = Known { page: Some(page), part: Some(column), line: Some(line.unwrap_or(1)) };
                }
                Said::Line(n) => {
                    if last.line.is_some_and(|l| n <= l) {
                        return false;
                    }
                    last.line = Some(n);
                }
            }
        }
        true
    }

    /// Which line of text holds a place of the page's text. A place in the margin counts as the line beside it.
    fn line_of(&self, offset: usize) -> Option<usize> {
        if let Some((_, at, _)) = self.said.iter().find(|(row, ..)| row.holds(offset)) {
            return Some((*at).min(self.body.len().saturating_sub(1)));
        }
        if let Some(at) = self.body.iter().position(|r| r.holds(offset)) {
            return Some(at);
        }
        // Between lines: the one that begins last before it.
        let before = self.body.iter().enumerate().filter(|(_, r)| r.range.start <= offset);
        before.max_by_key(|(_, r)| r.range.start).map(|(at, _)| at)
    }

    /// What is known at a line of text, from what was known at the top of the page.
    fn known(&self, at: usize, carried: Known) -> Known {
        let mut now = Known { line: None, ..carried };
        // The line of text where `now.line` was counted.
        let mut counted = 0;
        let mut any = false;
        for (_, from, said) in self.said.iter().filter(|(_, from, _)| *from <= at) {
            any = true;
            match *said {
                Said::Part { page, part } => {
                    if page.is_some() {
                        now.page = page;
                        now.part = Some(part.unwrap_or('a'));
                    } else {
                        now.part = part;
                    }
                }
                Said::Column { page, column, line } => {
                    (now.page, now.part, now.line, counted) = (Some(page), Some(column), Some(line.unwrap_or(1)), *from);
                }
                Said::Line(n) => (now.line, counted) = (Some(n), *from),
            }
        }
        let mut below = self.said.iter().filter(|(_, from, _)| *from > at).map(|(_, from, said)| (*from, *said));
        match self.system {
            System::Stephanus => {
                // Above the first part on the page: the part before it, unless the page before said where it ended.
                if !any && now.part.is_none() {
                    now.part = match below.clone().next() {
                        Some((_, Said::Part { part: Some(p), .. })) => letter_before(p),
                        _ => None,
                    };
                }
                // The page is the one before the first that begins further down.
                if now.page.is_none() {
                    now.page = below.find_map(|(_, said)| match said {
                        Said::Part { page: Some(p), part: None | Some('a') } => Some(p - 1),
                        Said::Part { page: Some(p), .. } => Some(p),
                        _ => None,
                    });
                }
                now.line = None;
            }
            System::Bekker => {
                if let Some(line) = now.line {
                    // Counted on from the number above, but never to the number printed further down: where the lines
                    // of the text are not those of the edition, the count would run past it.
                    let next = match below.clone().next() {
                        Some((_, Said::Line(n))) => n,
                        _ => u32::MAX,
                    };
                    now.line = Some(line + (at - counted) as u32).filter(|l| *l < next);
                } else {
                    // Counted back from the first line number further down, in the same column.
                    now.line = match below.clone().next() {
                        Some((from, Said::Line(n))) => n.checked_sub((from - at) as u32).filter(|l| *l > 0),
                        _ => None,
                    };
                }
                if now.page.is_none() || now.part.is_none() {
                    let next = below.find_map(|(_, said)| match said {
                        Said::Column { page, column, .. } => Some(column_before(page, column)),
                        _ => None,
                    });
                    (now.page, now.part) = next.map_or((None, None), |(p, c)| (Some(p), Some(c)));
                }
            }
        }
        now
    }

    /// What is known at the end of the page, for the page after it. The line is not carried over: it is counted on
    /// each page from its own numbers.
    fn end(&self, carried: Known) -> Known {
        let last = self.body.len().saturating_sub(1);
        Known { line: None, ..self.known(last, carried) }
    }

    /// The reference at a place of the page's text, written as it is cited.
    fn reference(&self, offset: usize, carried: Known) -> Option<String> {
        if self.sparse {
            let now = self.sparse_at(self.line_of(offset)?, carried)?;
            return Some(format!("{}{}{}", now.page?, now.part?, now.line.map(|l| l.to_string()).unwrap_or_default()));
        }
        let now = self.known(self.line_of(offset)?, carried);
        let (page, part) = (now.page?, now.part?);
        match self.system {
            System::Stephanus => Some(format!("{page}{part}")),
            System::Bekker => Some(format!("{page}{part}{}", now.line?)),
        }
    }
}

/// The reference at a place of a page of the book: what the pages before it said carries over.
pub(crate) fn at(book: &Book, page: usize, offset: usize) -> Option<String> {
    let margin = Margin::of(&book.text_shared(page))?;
    if margin.sparse {
        return sparse(book, page, &margin, offset);
    }
    let mut carried = Known::default();
    for before in page.saturating_sub(BACK)..page {
        carried = match Margin::of(&book.text_shared(before)) {
            Some(m) if m.system == margin.system && !m.sparse && m.goes_on_from(carried) => m.end(carried),
            _ => Known::default(),
        };
    }
    margin.goes_on_from(carried).then(|| margin.reference(offset, carried))?
}

/// The reference on a page where only some of Bekker's columns are marked. A column or two alone might be anything, so
/// they count only when they follow on from the marks of the page before that has some (a few pages back at most), or
/// lead on to those of the page after, or two of them on the page follow each other: the same column further down, or
/// one of the next two.
fn sparse(book: &Book, page: usize, margin: &Margin, offset: usize) -> Option<String> {
    let near = |mut pages: Box<dyn Iterator<Item = usize>>| {
        let margin = pages.find_map(|p| Margin::of(&book.text_shared(p)))?;
        (margin.system == System::Bekker).then(|| margin.columns())
    };
    let ours = margin.columns();
    let (first, last) = (ours.first()?.1, ours.last()?.1);
    let before = near(Box::new((page.saturating_sub(BACK)..page).rev()))
        .and_then(|marks| marks.last().map(|m| m.1))
        .filter(|b| follows(b, &first));
    let after = || {
        let ahead = Box::new(page + 1..(page + 1 + BACK).min(book.pages()));
        near(ahead).and_then(|marks| marks.first().map(|m| m.1)).filter(|a| follows(&last, a))
    };
    let together = ours.windows(2).any(|w| follows(&w[0].1, &w[1].1));
    if before.is_none() && !together && after().is_none() {
        return None;
    }
    margin.reference(offset, before.unwrap_or_default())
}

/// Whether one Bekker mark comes after another: further down the same column, or in one of the next two columns.
fn follows(a: &Known, b: &Known) -> bool {
    let index = |k: &Known| Some(k.page? * 2 + u32::from(k.part? == 'b'));
    match (index(a), index(b)) {
        (Some(i), Some(j)) if j == i => a.line.unwrap_or(1) <= b.line.unwrap_or(1),
        (Some(i), Some(j)) => j > i && j - i <= 2,
        _ => false,
    }
}

/// Two references as one span, with what they share said once: "514a–b", "514a–515c", "1028a10–15", "1028a10–b3".
pub fn joined(from: &str, to: &str) -> String {
    if from == to {
        return from.to_owned();
    }
    // The page, the part and the line of a reference.
    fn split(r: &str) -> Option<(&str, char, &str)> {
        let digits = r.bytes().take_while(u8::is_ascii_digit).count();
        let rest = &r[digits..];
        let part = rest.chars().next().filter(char::is_ascii_lowercase)?;
        let line = &rest[part.len_utf8()..];
        (digits > 0 && line.bytes().all(|b| b.is_ascii_digit())).then(|| (&r[..digits], part, line))
    }
    let rest = match (split(from), split(to)) {
        (Some((p, c, l)), Some((q, d, m))) if l.is_empty() == m.is_empty() => {
            if p != q {
                to.to_owned()
            } else if c != d || m.is_empty() {
                format!("{d}{m}")
            } else {
                m.to_owned()
            }
        }
        _ => to.to_owned(),
    };
    format!("{from}\u{2013}{rest}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made;

    /// Where some words begin on a page, and where they end.
    fn place(book: &Book, page: usize, words: &str) -> (usize, usize) {
        let text = book.text(page);
        let at = text.text.find(words).unwrap_or_else(|| panic!("{words:?} on page {page}: {:?}", text.text));
        (at, at + words.len())
    }

    fn at(book: &Book, page: usize, words: &str) -> Option<String> {
        book.reference_at(page, place(book, page, words).0)
    }

    #[test]
    fn spans_say_what_they_share_once() {
        assert_eq!(joined("514a", "514a"), "514a");
        assert_eq!(joined("514a", "514b"), "514a\u{2013}b");
        assert_eq!(joined("514a", "515c"), "514a\u{2013}515c");
        assert_eq!(joined("1028a10", "1028a15"), "1028a10\u{2013}15");
        assert_eq!(joined("1028a10", "1028b3"), "1028a10\u{2013}b3");
        assert_eq!(joined("1028a10", "1029a2"), "1028a10\u{2013}1029a2");
        assert_eq!(joined("xii", "xiv"), "xii\u{2013}xiv");
    }

    #[test]
    fn margin_numbers_are_read_one_by_one() {
        assert_eq!(stephanus("514"), Some(Said::Part { page: Some(514), part: None }));
        assert_eq!(stephanus("514b"), Some(Said::Part { page: Some(514), part: Some('b') }));
        assert_eq!(stephanus("c"), Some(Said::Part { page: None, part: Some('c') }));
        assert_eq!(stephanus("f"), None);
        assert_eq!(stephanus("214*"), None);
        assert_eq!(bekker("1028a10"), Some(Said::Column { page: 1028, column: 'a', line: Some(10) }));
        assert_eq!(bekker("1028b"), Some(Said::Column { page: 1028, column: 'b', line: None }));
        assert_eq!(bekker("15"), Some(Said::Line(15)));
        assert_eq!(bekker("17"), None);
        assert_eq!(bekker("b"), None);
        assert_eq!(bekker("980a21."), Some(Said::Column { page: 980, column: 'a', line: Some(21) }));
        assert_eq!(bekker("981b."), Some(Said::Column { page: 981, column: 'b', line: None }));
        assert_eq!(bekker("981b.."), None);
    }

    #[test]
    fn stephanus_numbers_give_the_page_and_its_part() {
        let book = Book::from_bytes(made::republic()).expect("it opens");
        assert_eq!(at(&book, 0, "Behold!").as_deref(), Some("514a"));
        assert_eq!(at(&book, 0, "and reaching all").as_deref(), Some("514b"));
        assert_eq!(at(&book, 0, "been from their").as_deref(), Some("514b"));
        assert_eq!(at(&book, 0, "the puppets.").as_deref(), Some("514d"));
        // The next page goes on where this one ended, until its own numbers begin.
        assert_eq!(at(&book, 1, "I see.").as_deref(), Some("514d"));
        assert_eq!(at(&book, 1, "statues and figures").as_deref(), Some("514e"));
        assert_eq!(at(&book, 1, "Like ourselves").as_deref(), Some("515a"));
        assert_eq!(at(&book, 1, "move their heads").as_deref(), Some("515b"));
        // Without the page before, it is told from the numbers further down.
        let alone = Margin::of(&book.text(1)).expect("a margin");
        assert_eq!(alone.reference(place(&book, 1, "I see.").0, Known::default()).as_deref(), Some("514d"));
    }

    #[test]
    fn bekker_numbers_give_the_page_the_column_and_the_line() {
        let book = Book::from_bytes(made::bekker()).expect("it opens");
        assert_eq!(at(&book, 0, "There are several").as_deref(), Some("1028a10"));
        assert_eq!(at(&book, 0, "of words; for").as_deref(), Some("1028a13"));
        assert_eq!(at(&book, 0, "predicated as these").as_deref(), Some("1028a17"));
        assert_eq!(at(&book, 0, "they are, some").as_deref(), Some("1028b1"));
        assert_eq!(at(&book, 0, "qualities of it").as_deref(), Some("1028b3"));
        assert_eq!(at(&book, 1, "others some other").as_deref(), Some("1028b4"));
        assert_eq!(at(&book, 1, "existent, and similarly").as_deref(), Some("1028b8"));
        assert_eq!(at(&book, 1, "predicate; for").as_deref(), Some("1028b17"));
    }

    #[test]
    fn a_passage_gives_where_it_begins_and_ends() {
        let book = Book::from_bytes(made::republic()).expect("it opens");
        let (from, to) = (place(&book, 0, "Behold!"), place(&book, 0, "here they have"));
        assert_eq!(book.reference_between((0, from.0), (0, to.1)).as_deref(), Some("514a\u{2013}b"));
        let to = place(&book, 1, "Like ourselves");
        assert_eq!(book.reference_between((0, from.0), (1, to.1)).as_deref(), Some("514a\u{2013}515a"));
        assert_eq!(book.reference_between((0, from.0), (0, from.1)).as_deref(), Some("514a"));

        let book = Book::from_bytes(made::bekker()).expect("it opens");
        let (from, to) = (place(&book, 0, "There are"), place(&book, 0, "another sense"));
        assert_eq!(book.reference_between((0, from.0), (0, to.1)).as_deref(), Some("1028a10\u{2013}15"));
        let (from, to) = (place(&book, 0, "may be said"), place(&book, 1, "others some other"));
        assert_eq!(book.reference_between((0, from.0), (1, to.1)).as_deref(), Some("1028a11\u{2013}b4"));
    }

    /// Lines of a made page, long enough to give the edges of its column of text.
    fn long_lines(page: usize) -> Vec<String> {
        (0..16).map(|i| format!("page {page} line {i:02} of the made book, long enough")).collect()
    }

    /// A book of made pages with these numbers in the margin, left of the text (Stephanus) or right of it (Bekker).
    fn margined(margins: &[&[(usize, &str)]], left: bool) -> Book {
        let lines: Vec<Vec<String>> = (0..margins.len()).map(long_lines).collect();
        let pages: Vec<(Vec<&str>, &[(usize, &str)])> =
            lines.iter().zip(margins).map(|(l, m)| (l.iter().map(String::as_str).collect(), *m)).collect();
        let pages: Vec<(&[&str], &[(usize, &str)])> = pages.iter().map(|(l, m)| (l.as_slice(), *m)).collect();
        Book::from_bytes(made::margined(&pages, if left { 14.0 } else { 362.0 })).expect("it opens")
    }

    #[test]
    fn line_numbers_of_a_greek_text_are_not_stephanus_pages() {
        // A short page with the Greek text's line numbers and a part's letter.
        let book = margined(&[&[(0, "5"), (5, "10"), (10, "e")]], true);
        assert_eq!(at(&book, 0, "page 0 line 12"), None);
        assert_eq!(at(&book, 0, "page 0 line 06"), None);
        // Pages far apart on one page are not Stephanus's either.
        let book = margined(&[&[(0, "514"), (4, "b"), (8, "520")]], true);
        assert_eq!(at(&book, 0, "page 0 line 05"), None);
        // Nor a page far from the one the page before ended at; the next page is fine.
        let book = margined(&[&[(0, "514"), (8, "c")], &[(3, "702"), (9, "b")], &[(3, "e")]], true);
        assert_eq!(at(&book, 0, "page 0 line 09").as_deref(), Some("514c"));
        assert_eq!(at(&book, 1, "page 1 line 10"), None);
        let book = margined(&[&[(0, "514"), (8, "c")], &[(3, "515"), (9, "b")]], true);
        assert_eq!(at(&book, 1, "page 1 line 10").as_deref(), Some("515b"));
        assert_eq!(at(&book, 1, "page 1 line 01").as_deref(), Some("514c"));
    }

    #[test]
    fn a_dense_page_that_prints_the_next_two_pages_goes_on() {
        let book = margined(&[&[(0, "514"), (5, "c"), (10, "e")], &[(2, "515"), (6, "c"), (10, "516"), (13, "b")]], true);
        assert_eq!(at(&book, 1, "page 1 line 03").as_deref(), Some("515a"));
        assert_eq!(at(&book, 1, "page 1 line 07").as_deref(), Some("515c"));
        assert_eq!(at(&book, 1, "page 1 line 14").as_deref(), Some("516b"));
        assert_eq!(at(&book, 1, "page 1 line 00").as_deref(), Some("514e"));
    }

    /// A book of made pages with these numbers set just right of the column (half a letter beyond its end), as a
    /// translation sets Bekker's.
    fn close_beside(margins: &[&[(usize, &str)]]) -> Book {
        let lines: Vec<Vec<String>> = (0..margins.len()).map(long_lines).collect();
        let pages: Vec<(Vec<&str>, &[(usize, &str)])> =
            lines.iter().zip(margins).map(|(l, m)| (l.iter().map(String::as_str).collect(), *m)).collect();
        let pages: Vec<(&[&str], &[(usize, &str)])> = pages.iter().map(|(l, m)| (l.as_slice(), *m)).collect();
        let end = made::LEFT + made::WIDE * long_lines(0)[0].len() as f32;
        Book::from_bytes(made::margined(&pages, end + 5.0)).expect("it opens")
    }

    #[test]
    fn columns_marked_now_and_then_are_bekker_when_they_follow_each_other() {
        let book = close_beside(&[&[(2, "980a 21.")], &[], &[(4, "980b 21.")], &[(3, "981 b.")]]);
        // The numbers are kept out of the lines they stand beside.
        let text = book.text(0).text;
        assert!(text.contains("page 0 line 02 of the made book, long enough\npage 0 line 03"), "{text:?}");
        assert!(text.ends_with("\n980a 21."), "{text:?}");
        // Above the first mark nothing is known; from it down, the mark as it is printed.
        assert_eq!(at(&book, 0, "page 0 line 01"), None);
        assert_eq!(at(&book, 0, "page 0 line 02").as_deref(), Some("980a21"));
        assert_eq!(at(&book, 0, "page 0 line 09").as_deref(), Some("980a21"));
        // A page without marks has none.
        assert_eq!(at(&book, 1, "page 1 line 09"), None);
        // Above "980b 21.", column b began somewhere unmarked.
        assert_eq!(at(&book, 2, "page 2 line 02"), None);
        assert_eq!(at(&book, 2, "page 2 line 06").as_deref(), Some("980b21"));
        // A column's beginning says that the column before it ends there.
        assert_eq!(at(&book, 3, "page 3 line 01").as_deref(), Some("981a"));
        assert_eq!(at(&book, 3, "page 3 line 05").as_deref(), Some("981b"));
        let (from, to) = (place(&book, 2, "page 2 line 05"), place(&book, 3, "page 3 line 04"));
        assert_eq!(book.reference_between((2, from.0), (3, to.1)).as_deref(), Some("980b21\u{2013}981b"));
    }

    #[test]
    fn columns_marked_alone_or_out_of_order_are_not_read() {
        // One mark, with nothing near to follow or lead on to.
        let book = close_beside(&[&[(2, "980a 21.")], &[], &[]]);
        assert_eq!(at(&book, 0, "page 0 line 05"), None);
        // Two on the page that follow each other are enough.
        let book = close_beside(&[&[(2, "980a 21."), (9, "980b 21.")]]);
        assert_eq!(at(&book, 0, "page 0 line 02").as_deref(), Some("980a21"));
        assert_eq!(at(&book, 0, "page 0 line 10").as_deref(), Some("980b21"));
        // Marks that go back, or leap ahead.
        let book = close_beside(&[&[(2, "981a 21.")], &[(4, "980b 21.")]]);
        assert_eq!(at(&book, 1, "page 1 line 05"), None);
        let book = close_beside(&[&[(2, "980a 21.")], &[(4, "990b 21.")]]);
        assert_eq!(at(&book, 0, "page 0 line 05"), None);
        assert_eq!(at(&book, 1, "page 1 line 05"), None);
        // Between two columns on one page where the second is marked further down, only the marks' own lines are known.
        let book = close_beside(&[&[(1, "980a 21."), (8, "980b 21.")], &[(5, "981 b.")]]);
        assert_eq!(at(&book, 0, "page 0 line 01").as_deref(), Some("980a21"));
        assert_eq!(at(&book, 0, "page 0 line 04"), None);
        assert_eq!(at(&book, 0, "page 0 line 09").as_deref(), Some("980b21"));
    }

    #[test]
    fn bekker_lines_are_not_counted_past_the_next_number() {
        // "10" and "15" stand eight lines apart: the text's lines are not the edition's.
        let book = margined(&[&[(0, "1028a"), (2, "10"), (10, "15")]], false);
        assert_eq!(at(&book, 0, "page 0 line 03").as_deref(), Some("1028a11"));
        assert_eq!(at(&book, 0, "page 0 line 06").as_deref(), Some("1028a14"));
        assert_eq!(at(&book, 0, "page 0 line 08"), None);
        assert_eq!(at(&book, 0, "page 0 line 10").as_deref(), Some("1028a15"));
        assert_eq!(at(&book, 0, "page 0 line 11").as_deref(), Some("1028a16"));
    }

    #[test]
    fn a_book_without_such_numbers_has_none() {
        let book = Book::from_bytes(made::metaphysics()).expect("it opens");
        assert_eq!(book.reference_at(0, 3), None);
        assert_eq!(book.reference_between((0, 3), (1, 10)), None);
        let pictures = Book::from_bytes(made::pictures()).expect("it opens");
        assert_eq!(pictures.reference_at(0, 0), None);
    }
}
