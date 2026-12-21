//! The text of a page and what can be asked of it: what stands at a point, where words stand, how they are quoted.

use std::ops::Range;

use crate::Words;

/// A page's text in reading order, a line of the page for each line.
#[derive(Clone, Debug, Default)]
pub struct PageText {
    pub text: String,
    /// The place of every character, in the order of the text. Line ends have none.
    pub chars: Vec<CharBox>,
}

/// Where one character of `text` stands: points from the top left corner of the page as it is seen.
#[derive(Clone, Copy, Debug)]
pub struct CharBox {
    /// Its byte offset in the text.
    pub at: usize,
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

/// Beginnings of words that keep their hyphen when the line breaks after it.
const KEPT: [&str; 7] = ["self", "quasi", "pseudo", "non", "neo", "half", "well"];
/// What may follow them in a word that has no hyphen: "selfish", "nonsense".
const JOINED: [&str; 9] = ["ish", "ishly", "ishness", "less", "lessness", "same", "ness", "sense", "sensical"];

/// Below the running text, notes stand after a gap this much wider than the text's lines usually are apart; and so
/// does the text below a running head.
const GAP: f32 = 1.1;
/// Type at most this much the size of the text's is smaller.
const SMALLER: f32 = 0.9;
/// A line that begins this many heights of the text's letters in from its left edge, or more, is set in.
const INDENT: f32 = 1.5;
/// A page's number at an end of a running head stands at least this many heights of the letters apart from its words.
const APART: f32 = 2.0;
/// Text whose lines stand this many heights of their letters apart, or more, is spaced wide (double spaced, or half
/// again).
const SPACED: f32 = 1.6;
/// Below it, notes in lines this much as far apart as the text's, or closer, are set in a spacing of their own, and
/// follow the text at about its step.
const CLOSE: f32 = 0.75;
/// There a gap this many of their own steps sets them apart.
const WIDE: f32 = 1.5;
/// A single line set in as a quotation begins less than this much of the text's width in from its left edge: one that
/// begins further in stands centred or to the right, as a page's foot does ("Digitized by Google").
const QUARTER: f32 = 0.25;
/// A line less than this much as wide as most lines of the page is narrow, as a note in the margin is.
const NARROW: f32 = 0.5;

impl PageText {
    /// The byte offset nearest to a point (before or after the character that is there, whichever is nearer).
    pub fn at(&self, x: f32, y: f32) -> Option<usize> {
        let off = |from: f32, to: f32, at: f32| (from - at).max(at - to).max(0.0);
        // The line counts for much more than the place in it: beside the end of a short line is still that line.
        let far = |c: &CharBox| off(c.x0, c.x1, x) + 12.0 * off(c.y0, c.y1, y);
        let near = self.chars.iter().min_by(|a, b| far(a).total_cmp(&far(b)))?;
        if x <= near.x0.midpoint(near.x1) {
            return Some(near.at);
        }
        Some(near.at + self.text.get(near.at..)?.chars().next()?.len_utf8())
    }

    /// The word around an offset, whole even when it is divided at the end of a line. Between words, the one before;
    /// where there is none, the single character.
    pub fn word_at(&self, at: usize) -> Range<usize> {
        let text = self.text.as_str();
        let at = whole(text, at);
        let mut range = at..at;
        loop {
            let before = range.clone();
            while let Some(c) = text[..range.start].chars().next_back()
                && (of_word(c) || (is_mark(c) && inside(text, range.start - c.len_utf8(), range.start)))
            {
                range.start -= c.len_utf8();
            }
            while let Some(c) = text[range.end..].chars().next()
                && (of_word(c) || (is_mark(c) && inside(text, range.end, range.end + c.len_utf8())))
            {
                range.end += c.len_utf8();
            }
            let small = |c: Option<char>| c.is_some_and(char::is_lowercase);
            if text[..range.start].ends_with("-\n")
                && small(text[range.start..].chars().next())
                && small(text[..range.start - 2].chars().next_back())
            {
                range.start -= 2;
            }
            if text[range.end..].starts_with("-\n")
                && small(text[..range.end].chars().next_back())
                && small(text[range.end + 2..].chars().next())
            {
                range.end += 2;
            }
            if range == before {
                break;
            }
        }
        if range.is_empty()
            && let Some(c) = text[at..].chars().next()
        {
            range.end += c.len_utf8();
        }
        range
    }

    /// One box for each line the range covers: left, top, right, bottom.
    pub fn boxes(&self, range: Range<usize>) -> Vec<[f32; 4]> {
        let mut boxes: Vec<[f32; 4]> = Vec::new();
        let mut last = None;
        let first = self.chars.partition_point(|c| c.at < range.start);
        for c in self.chars[first..].iter().take_while(|c| c.at < range.end) {
            let new = last.is_none_or(|last| self.text.get(last..c.at).is_none_or(|between| between.contains('\n')));
            match boxes.last_mut() {
                Some(b) if !new => *b = [b[0].min(c.x0), b[1].min(c.y0), b[2].max(c.x1), b[3].max(c.y1)],
                _ => boxes.push([c.x0, c.y0, c.x1, c.y1]),
            }
            last = Some(c.at);
        }
        boxes
    }

    /// The words as they go into an essay: lines joined, words that were divided at the end of a line mended, spaces
    /// single, ligatures written out.
    pub fn quote(&self, range: Range<usize>) -> String {
        self.quote_among(range, &[], None)
    }

    /// The same, where the pages near this one, and the words of the whole book when they are known, tell too whether
    /// the end of a line divides a word without a hyphen.
    pub fn quote_among(&self, range: Range<usize>, near: &[&PageText], book: Option<&dyn Words>) -> String {
        let (start, end) = (whole(&self.text, range.start), whole(&self.text, range.end));
        let lines: Vec<String> = self.text[start..end.max(start)]
            .lines()
            .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|l| !l.is_empty())
            .collect();
        let mut out = String::new();
        for (i, line) in lines.iter().enumerate() {
            // A page's number between two lines (where the hidden words of some scans put it) is no part of the words.
            let figures = line.len() <= 4 && line.trim_end_matches('.').chars().all(|c| c.is_ascii_digit());
            if figures && 0 < i && i + 1 < lines.len() {
                continue;
            }
            self.run_on(&mut out, line, near, book);
        }
        written(&out)
    }

    /// Words quoted from this page and words quoted from the next, as one: a word divided at the end of the page is
    /// mended as at the end of a line.
    pub fn quote_on(&self, before: &str, after: &str, near: &[&PageText], book: Option<&dyn Words>) -> String {
        let mut out = before.trim().to_owned();
        let after = after.trim();
        if !after.is_empty() {
            self.run_on(&mut out, after, near, book);
        }
        out
    }

    /// Adds a line to the words before it: after a space, or with none where it goes on with a word or a dash.
    fn run_on(&self, out: &mut String, line: &str, near: &[&PageText], book: Option<&dyn Words>) {
        if out.is_empty() {
            out.push_str(line);
            return;
        }
        let next = line.chars().next();
        if out.ends_with(['-', '\u{AD}', '\u{2010}']) && next.is_some_and(char::is_alphanumeric) {
            if !self.keeps_hyphen(out, line) {
                out.pop();
            }
        } else if self.divides(out, line, near, book) {
        } else if !out.ends_with('—') && next != Some('—') {
            out.push(' ');
        }
        out.push_str(line);
    }

    /// Whether the end of a line divides a word without a hyphen, as the hidden words of scanned books often do
    /// ("knowl" and "edge."): the line ends in a letter, the next begins with a small one, the word they make stands
    /// whole on this page or a page near, and its first part stands nowhere there as a word of its own. Two real words
    /// are never joined so, as the first would be found.
    fn divides(&self, before: &str, after: &str, near: &[&PageText], book: Option<&dyn Words>) -> bool {
        let head = before.rsplit(|c: char| !c.is_alphabetic()).next().unwrap_or("");
        let tail = after.split(|c: char| !c.is_alphabetic()).next().unwrap_or("");
        if head.is_empty() || !tail.starts_with(char::is_lowercase) {
            return false;
        }
        let (head, joined) = (head.to_lowercase(), format!("{head}{tail}").to_lowercase());
        if book.is_some_and(|b| b.has_inline(&head)) {
            return false;
        }
        let mut found = book.is_some_and(|b| b.has(&joined));
        for page in std::iter::once(self).chain(near.iter().copied()) {
            let text = page.text.to_lowercase();
            // Where it is divided at the end of a line it says nothing.
            if stands(&text, &head, |rest| !rest.starts_with('\n')) {
                return false;
            }
            found |= stands(&text, &joined, |_| true);
        }
        found
    }

    /// Where the running text of the page ends: after its last line, before the notes below it (`notes`), the page's
    /// number and the numbers of the margin. The end of the text when it has no words.
    pub fn body_end(&self) -> usize {
        self.foot().0
    }

    /// The notes below the running text, from the beginning of their first line to the end of their last: lines that
    /// stand after a wider gap than the text's lines have between them, all in smaller type. Their size is told by how
    /// wide their letters are and how close their lines stand (how high it is, for a single line, its letters narrower
    /// too), not by how high a line is alone: in a scan a line of the text with no letter that has a tail (g, p, y) is
    /// lower than the rest. Words alone at the foot of the page, centred or to the right ("Digitized by Google"), are
    /// neither text nor notes.
    pub fn notes(&self) -> Option<Range<usize>> {
        self.foot().1
    }

    /// Where the running text ends, and the notes below it.
    fn foot(&self) -> (usize, Option<Range<usize>>) {
        let lines = self.lines();
        // Lines without words (the page's number, the numbers of the margin), lines that are only a page's number said
        // in words ("Page 3 of 12"), and lines that run up or down the page are neither text nor notes.
        let mut worded: Vec<&Line<'_>> = lines.iter().filter(|l| l.worded() && !l.folio() && !l.turned()).collect();
        // Nor is what Windows puts after the rest from beside the column higher up: numbers of the margin misread as
        // words, notes in the margin ("Experience and art"). That is the last lines, all short or narrow, from the first
        // of them that stands higher than the line before it. A short line at the foot of a second column stands lower
        // than the one before it, and stays; and the lines of a second column are as wide as the first's.
        let measure = middle(&worded, |l| l.x1 - l.x0).unwrap_or(0.0);
        let aside = |l: &Line<'_>| l.letters <= 8 || l.x1 - l.x0 < NARROW * measure;
        let short = worded.iter().rev().take_while(|&&l| aside(l)).count();
        let moved = (worded.len().saturating_sub(short).max(1)..worded.len()).find(|&at| worded[at].y0 < worded[at - 1].y0);
        if let Some(at) = moved {
            worded.truncate(at);
        }
        let Some(bottom) = worded.last() else { return (self.text.len(), None) };
        // The lowest gap with notes below it: a quotation set in between the text and the notes stays.
        let lowest = |lines: &[&Line<'_>]| (1..lines.len()).rev().find(|&at| notes_below(&lines[..at], &lines[at..]));
        let mut kept = &worded[..];
        let mut found = lowest(kept);
        // A line alone at the foot that would be a note, but begins well in from the text's left edge (centred, or to the
        // right: "Digitized by Google"), is neither text nor notes: the notes are above it, where there are any.
        let far_in = left_edge(kept).zip(usual_height(kept)).is_some_and(|(left, high)| bottom.x0 >= left + INDENT * high);
        if far_in && found == Some(kept.len() - 1) {
            kept = &kept[..kept.len() - 1];
            found = lowest(kept);
        }
        let Some(last) = kept.last() else { return (self.text.len(), None) };
        match found {
            Some(at) => (kept[at - 1].range.end, Some(kept[at].range.start..last.range.end)),
            None => (last.range.end, None),
        }
    }

    /// Where the running text of the page begins: after the page's number at the top, and after a running head. That is
    /// a first row (a line, with the parts Windows read apart at one height with it) with the page's number at one end,
    /// set apart from the text below; or one that a page near begins with too (`body_start_among`). Being short, or in
    /// capitals, does not make a line a head: the end of a paragraph, a heading, the first line of a chapter may be so.
    pub fn body_start(&self) -> usize {
        self.body_start_among(&[])
    }

    /// The same, where the pages near this one tell too whether its first row is a running head: heads come again on
    /// the pages near (on every other one, where they go between the book's title and the chapter's).
    pub fn body_start_among(&self, near: &[&PageText]) -> usize {
        let lines = self.lines();
        let Some((at, row)) = first_row(&lines) else { return 0 };
        let parts = &lines[row.clone()];
        let words = row_words(parts);
        let below: Vec<&Line<'_>> = lines[row.end..].iter().filter(|l| l.worded()).collect();
        let title = title_of(&words);
        let repeated = title.is_some() && near.iter().any(|page| page.head_title() == title);
        // The page's number stands at an end of the row, or was read as a part of its own beside its words.
        let has_number = parts.iter().any(|l| l.folio()) || usual_height(&below).is_some_and(|usual| numbered(&words, usual));
        // Below it, a wider gap than the text has between its lines.
        let top = parts.iter().fold(f32::MAX, |top, l| top.min(l.y0));
        let apart = below.first().zip(spacing(&below)).is_some_and(|(next, step)| next.y0 - top > GAP * step);
        if !(repeated || (has_number && apart)) {
            return lines[at].range.start;
        }
        // All of the row goes: the head's parts, and the page's number read beside them.
        lines.get(row.end).map_or(self.text.len(), |l| l.range.start)
    }

    /// The words of the first row, without a number at its ends, in small letters only: so a running head is known on
    /// the pages near, whatever number each gives it.
    fn head_title(&self) -> Option<String> {
        let lines = self.lines();
        let (_, row) = first_row(&lines)?;
        let words = row_words(&lines[row]);
        title_of(&words)
    }

    /// The lines of the text that have letters, with where they stand.
    fn lines(&self) -> Vec<Line<'_>> {
        let mut lines = Vec::new();
        let mut from = 0;
        for text in self.text.split('\n') {
            let range = from..from + text.len();
            from = range.end + 1;
            let (first, end) = (self.chars.partition_point(|c| c.at < range.start), range.end);
            let mut line =
                Line { text, range, x0: f32::MAX, y0: f32::MAX, x1: f32::MIN, y1: f32::MIN, high: 0.0, wide: 0.0, letters: 0, words: Vec::new() };
            // Where the letter before ends: a word goes on while no space comes between its letters.
            let mut after: Option<usize> = None;
            for c in self.chars[first..].iter().take_while(|c| c.at < end) {
                let Some(letter) = self.text[c.at..].chars().next().filter(|l| !l.is_whitespace()) else { continue };
                (line.x0, line.y0, line.x1, line.y1) = (line.x0.min(c.x0), line.y0.min(c.y0), line.x1.max(c.x1), line.y1.max(c.y1));
                line.high = line.high.max(c.y1 - c.y0);
                line.wide += (c.x1 - c.x0).max(0.0);
                line.letters += 1;
                let next = c.at + letter.len_utf8();
                let goes_on = after.is_some_and(|a| a <= c.at && !self.text[a..c.at].contains(char::is_whitespace));
                match line.words.last_mut() {
                    Some(word) if goes_on => (word.0.end, word.2) = (next, word.2.max(c.x1)),
                    _ => line.words.push((c.at..next, c.x0, c.x1)),
                }
                after = Some(next);
            }
            if line.high > 0.0 {
                lines.push(line);
            }
        }
        lines
    }

    /// Whether the hyphen at the end of a line belongs to the word, or only divides it.
    fn keeps_hyphen(&self, before: &str, after: &str) -> bool {
        let stem = &before[..before.len() - before.chars().next_back().map_or(0, char::len_utf8)];
        let head = stem.rsplit(|c: char| !(c.is_alphanumeric() || is_mark(c))).next().unwrap_or("");
        let tail = after.split(|c: char| !c.is_alphanumeric()).next().unwrap_or("");
        let figure = |c: Option<char>| c.is_some_and(|c| c.is_numeric() || c.is_uppercase());
        // After a space or a figure it is a dash, or a span of pages; before a capital it joins two names; and a
        // word that has one hyphen already ("mother-in-") has another.
        if !head.ends_with(char::is_alphabetic) || figure(tail.chars().next()) || head.contains('-') {
            return true;
        }
        // The page may have the same word in the middle of a line, and then it tells.
        let page = self.text.to_lowercase();
        let (head, tail) = (head.to_lowercase(), tail.to_lowercase());
        let has = |word: &str| {
            page.match_indices(word).any(|(i, _)| {
                !page[..i].chars().next_back().is_some_and(char::is_alphanumeric)
                    && !page[i + word.len()..].chars().next().is_some_and(char::is_alphanumeric)
            })
        };
        if has(&format!("{head}{tail}")) {
            return false;
        }
        has(&format!("{head}-{tail}")) || (KEPT.contains(&head.as_str()) && !JOINED.contains(&tail.as_str()))
    }
}

/// A line of a page's text and where it stands; `high` is the height of its largest letter, `wide` how wide its
/// `letters` (all but spaces) are together, and each of its words has its place in the text, its left and its right.
struct Line<'a> {
    text: &'a str,
    range: Range<usize>,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    high: f32,
    wide: f32,
    letters: usize,
    words: Vec<(Range<usize>, f32, f32)>,
}

impl Line<'_> {
    /// One of its words, as the text has it.
    fn word(&self, i: usize) -> &str {
        let at = &self.words[i].0;
        &self.text[at.start - self.range.start..at.end - self.range.start]
    }

    /// Whether it has a word in it, of two letters or more. A page's number, in figures (perhaps misread) or Roman ones,
    /// and the numbers and letters of the margin ("980a 21.", "b") have none.
    fn worded(&self) -> bool {
        self.text.split_whitespace().any(|word| {
            let word = word.trim_matches(|c: char| !c.is_alphanumeric());
            word.chars().filter(|c| c.is_alphabetic()).count() > 1 && !roman(word) && !figures(word)
        })
    }

    /// Whether it is only a page's number: in figures or Roman ones, perhaps in brackets or between dashes, or said as a
    /// page's number is ("Page 3", "3 of 12"). A line with other words is none ("in 1907.").
    fn folio(&self) -> bool {
        let words: Vec<&str> =
            self.text.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric())).filter(|w| !w.is_empty()).collect();
        let page = |w: &str| w.eq_ignore_ascii_case("page");
        let of = |w: &str| w.eq_ignore_ascii_case("of");
        match words[..] {
            [n] => numeral(n),
            [p, n] => page(p) && numeral(n),
            [n, o, m] => numeral(n) && of(o) && numeral(m),
            [p, n, o, m] => page(p) && numeral(n) && of(o) && numeral(m),
            _ => false,
        }
    }

    /// Whether it is a long line, of twenty letters or more, as most of the text's and the notes' are.
    fn long(&self) -> bool {
        self.text.chars().filter(|c| c.is_alphabetic()).count() >= 20
    }

    /// Whether it runs up or down the page, not across (a note up the margin).
    fn turned(&self) -> bool {
        self.letters >= 4 && self.y1 - self.y0 > self.x1 - self.x0
    }
}

/// The first row of a page's lines, from the first line with words that is not a page's number: that line, and the
/// lines at one height with it next to it in the text, as Windows reads the parts of a head set far apart
/// ("CHAP. II.]", "WISDOM", "27"). Which line that first one is, and which lines the row has.
fn first_row(lines: &[Line<'_>]) -> Option<(usize, Range<usize>)> {
    let at = lines.iter().position(|l| l.worded() && !l.folio())?;
    let line = &lines[at];
    let from = lines[..at].iter().rposition(|l| !level(l, line)).map_or(0, |i| i + 1);
    let to = lines[at..].iter().position(|l| !level(l, line)).map_or(lines.len(), |i| at + i);
    Some((at, from..to))
}

/// The words of a row's lines from left to right, each with its left and its right; not the lines that are only a
/// page's number, nor signs that are no word ("—").
fn row_words<'a>(row: &'a [Line<'_>]) -> Vec<(&'a str, f32, f32)> {
    let mut words: Vec<(&str, f32, f32)> = row
        .iter()
        .filter(|l| !l.folio())
        .flat_map(|l| (0..l.words.len()).map(move |i| (l.word(i), l.words[i].1, l.words[i].2)))
        .filter(|(word, ..)| word.contains(char::is_alphanumeric))
        .collect();
    words.sort_by(|a, b| a.1.total_cmp(&b.1));
    words
}

/// The words of a row without a number at its ends, in small letters only.
fn title_of(words: &[(&str, f32, f32)]) -> Option<String> {
    let [ahead, behind] = end_numbers(words);
    let mut title = String::new();
    for (word, ..) in &words[usize::from(ahead)..words.len() - usize::from(behind)] {
        title.extend(word.chars().filter(|c| c.is_alphabetic()).flat_map(char::to_lowercase));
    }
    (title.chars().count() >= 4).then_some(title)
}

/// Whether the first word of a row and its last are numbers, in figures (perhaps misread) or Roman ones, beside other
/// words. A single letter is no number there ("I", "v.").
fn end_numbers(words: &[(&str, f32, f32)]) -> [bool; 2] {
    let n = words.len();
    if n < 2 {
        return [false; 2];
    }
    let at_end = |i: usize| {
        let word = words[i].0.trim_matches(|c: char| !c.is_alphanumeric());
        figures(word) || (word.len() > 1 && roman(word))
    };
    [at_end(0), at_end(n - 1)]
}

/// Whether a row has a page's number at one end as a running head has: beside words in capitals, or set apart from them
/// by a wide space. A number at the end of a line of the text ("in 1907.") is neither.
fn numbered(words: &[(&str, f32, f32)], usual: f32) -> bool {
    let [ahead, behind] = end_numbers(words);
    let n = words.len();
    let (mut letters, mut capitals) = (false, true);
    for (word, ..) in &words[usize::from(ahead)..n - usize::from(behind)] {
        for c in word.chars().filter(|c| c.is_alphabetic()) {
            (letters, capitals) = (true, capitals && c.is_uppercase());
        }
    }
    let apart = |a: usize, b: usize| words[b].1 - words[a].2 >= APART * usual;
    let capitals = letters && capitals;
    (ahead && (capitals || apart(0, 1))) || (behind && (capitals || apart(n - 2, n - 1)))
}

/// Whether these lines below the others are notes: they stand after a wider gap than the text's lines have between
/// them, all lower down; and they are in smaller type, with narrower letters, and closer lines (or a lower one, when
/// there is one). The text is the lines above that keep to its left edge: a quotation set in above the notes, in their
/// type, is not. Below text set with wide spaces between its lines (double spaced), notes set close follow at about the
/// text's step: there a gap wider than their own lines have is enough. A quotation set apart below the text may be
/// smaller too, but it is set in, all of it or its first block above the notes: its lines begin well in from the text's
/// left edge, near one another (a single line nearer that edge than a quarter of the text's width: a page's foot stands
/// centred, or to the right). Notes reach back to the edge.
fn notes_below(above: &[&Line<'_>], below: &[&Line<'_>]) -> bool {
    let (Some(last), Some(first)) = (above.last(), below.first()) else { return false };
    let (Some(left), Some(high)) = (left_edge(above), usual_height(above)) else { return false };
    let text: Vec<&Line<'_>> = above.iter().copied().filter(|l| l.x0 < left + INDENT * high).collect();
    let (Some(step), Some(high), Some(right)) = (spacing(&text), usual_height(&text), right_edge(&text)) else { return false };
    let theirs = spacing(below);
    let smaller = match theirs {
        Some(theirs) => theirs < SMALLER * step,
        None => below.iter().all(|l| l.high < SMALLER * high),
    };
    let gap = first.y0 - last.y0;
    let close = theirs.is_some_and(|theirs| {
        step >= SPACED * high
            && theirs < CLOSE * step
            && gap > WIDE * theirs
            && below.get(1).is_some_and(|next| next.y0 - first.y0 <= GAP * theirs)
    });
    let set_in = |lines: &[&Line<'_>]| {
        let (start, end) = lines.iter().fold((f32::MAX, f32::MIN), |(start, end), l| (start.min(l.x0), end.max(l.x0)));
        start >= left + INDENT * high && (lines.len() > 1 || start < left + QUARTER * (right - left)) && end - start < INDENT * high
    };
    // The first block below the gap, down to a gap as wide in their own lines: a quotation set in, with notes below it.
    let block = theirs.map_or(below.len(), |theirs| {
        (1..below.len()).find(|&i| below[i].y0 - below[i - 1].y0 > GAP * theirs).unwrap_or(below.len())
    });
    (gap > GAP * step || close)
        && below.iter().all(|l| l.y0 > last.y0)
        && smaller
        && width(below) < SMALLER * width(&text)
        && !set_in(below)
        && !(block < below.len() && set_in(&below[..block]))
}

/// How far apart lines usually stand, from the top of one to the top of the next below it: the lower middle of those
/// steps, as the wider ones (below a head, above a heading or the notes) are fewer.
fn spacing(lines: &[&Line<'_>]) -> Option<f32> {
    let mut steps: Vec<f32> = lines
        .windows(2)
        .map(|w| (w[1].y0 - w[0].y0, w[0].high.min(w[1].high)))
        .filter(|&(step, high)| step > 0.5 * high)
        .map(|(step, _)| step)
        .collect();
    steps.sort_by(f32::total_cmp);
    steps.get(steps.len().saturating_sub(1) / 2).copied()
}

/// The height of the letters of most lines.
fn usual_height(lines: &[&Line<'_>]) -> Option<f32> {
    middle(lines, |l| l.high)
}

/// Where the text's lines begin: a quarter of the way along the long lines from the leftmost, not their middle, as the
/// first lines of paragraphs begin a little in, and the lines of a quotation set in further in, however many they are.
fn left_edge(lines: &[&Line<'_>]) -> Option<f32> {
    among(lines, |l| l.x0, 0.25)
}

/// Where most lines end.
fn right_edge(lines: &[&Line<'_>]) -> Option<f32> {
    middle(lines, |l| l.x1)
}

/// The middle of a measure of the long lines, or of all of them where none is long.
fn middle(lines: &[&Line<'_>], measure: impl Fn(&Line<'_>) -> f32) -> Option<f32> {
    among(lines, measure, 0.5)
}

/// A measure of the long lines, or of all of them where none is long: the one this far along them from the least (a
/// half, the middle).
fn among(lines: &[&Line<'_>], measure: impl Fn(&Line<'_>) -> f32, far: f32) -> Option<f32> {
    let long = lines.iter().any(|l| l.long());
    let mut all: Vec<f32> = lines.iter().filter(|l| !long || l.long()).map(|l| measure(*l)).collect();
    all.sort_by(f32::total_cmp);
    all.get((far * all.len() as f32) as usize).copied()
}

/// How wide the letters of some lines are, one with another.
fn width(lines: &[&Line<'_>]) -> f32 {
    let (wide, letters) = lines.iter().fold((0.0, 0), |(wide, letters), l| (wide + l.wide, letters + l.letters));
    wide / letters.max(1) as f32
}

/// Whether two lines stand at one height: they share more than half the height of the lower one.
fn level(a: &Line<'_>, b: &Line<'_>) -> bool {
    a.y1.min(b.y1) - a.y0.max(b.y0) > 0.5 * (a.y1 - a.y0).min(b.y1 - b.y0)
}

/// Whether a word is a number in figures. Windows may read a nought as the letter O and a one as l or I: beside a
/// figure they are figures too ("7O" for 70).
fn figures(word: &str) -> bool {
    word.contains(|c: char| c.is_ascii_digit()) && word.chars().all(|c| c.is_ascii_digit() || matches!(c, 'O' | 'o' | 'l' | 'I'))
}

/// Whether a word is a number, in figures (perhaps misread) or Roman ones.
fn numeral(word: &str) -> bool {
    figures(word) || roman(word)
}

/// Whether a word is a number in Roman figures, all small or all capitals, written as they are written ("xiv", not
/// "xiiii" or "civil").
fn roman(word: &str) -> bool {
    let small = word.to_ascii_lowercase();
    if word.is_empty() || (word != small && word != word.to_ascii_uppercase()) {
        return false;
    }
    // The thousands; then the hundreds, the tens and the ones, each a nine, a four, or a five and up to three ones.
    let mut rest = small.trim_start_matches('m');
    for [nine, four, five, one] in [["cm", "cd", "d", "c"], ["xc", "xl", "l", "x"], ["ix", "iv", "v", "i"]] {
        if let Some(after) = rest.strip_prefix(nine) {
            rest = after;
        } else if let Some(after) = rest.strip_prefix(four) {
            rest = after;
        } else {
            rest = rest.strip_prefix(five).unwrap_or(rest);
            for _ in 0..3 {
                rest = rest.strip_prefix(one).unwrap_or(rest);
            }
        }
    }
    rest.is_empty()
}

/// Whether a word stands whole in a text (not inside a longer word), at least once where what follows it passes.
fn stands(text: &str, word: &str, after: impl Fn(&str) -> bool) -> bool {
    text.match_indices(word).any(|(i, _)| {
        let rest = &text[i + word.len()..];
        !text[..i].chars().next_back().is_some_and(char::is_alphanumeric) && !rest.starts_with(char::is_alphanumeric) && after(rest)
    })
}

/// Ligatures written out.
fn written(out: &str) -> String {
    let mut written = String::with_capacity(out.len());
    for c in out.chars() {
        match crate::glyphs::ligature(c) {
            Some(letters) => written.push_str(letters),
            None => written.push(c),
        }
    }
    written
}

/// The nearest offset at or before this one that does not cut a character.
fn whole(text: &str, at: usize) -> usize {
    text.floor_char_boundary(at.min(text.len()))
}

fn of_word(c: char) -> bool {
    c.is_alphanumeric()
}

/// Signs that belong to a word when letters stand on both sides.
fn is_mark(c: char) -> bool {
    matches!(c, '\'' | '’' | '-')
}

/// Whether letters stand on both sides of this stretch.
fn inside(text: &str, from: usize, to: usize) -> bool {
    text[..from].chars().next_back().is_some_and(char::is_alphanumeric)
        && text[to..].chars().next().is_some_and(char::is_alphanumeric)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Lexicon;

    fn page(text: &str) -> PageText {
        PageText { text: text.to_owned(), chars: Vec::new() }
    }

    fn quoted(text: &str) -> String {
        page(text).quote(0..text.len())
    }

    #[test]
    fn divided_words_are_mended() {
        assert_eq!(quoted("the sub-\nstance of\nit"), "the substance of it");
        assert_eq!(quoted("a self-\nconscious mind"), "a self-conscious mind");
        assert_eq!(quoted("an Anglo-\nSaxon, pp. 12-\n14"), "an Anglo-Saxon, pp. 12-14");
        assert_eq!(quoted("mere non-\nsense"), "mere nonsense");
        assert_eq!(quoted("his mother-in-\nlaw"), "his mother-in-law");
        assert_eq!(quoted("at last—\nthe end"), "at last—the end");
        assert_eq!(quoted("the ﬁrst  ﬂame"), "the first flame");
    }

    #[test]
    fn the_rest_of_the_page_tells_whether_a_hyphen_stays() {
        assert_eq!(quoted("a world-\nview is a world-view"), "a world-view is a world-view");
        assert_eq!(quoted("the selfless and self-\nless"), "the selfless and selfless");
    }

    #[test]
    fn words_divided_without_a_hyphen_are_mended_only_when_the_book_has_them_whole() {
        assert_eq!(quoted("a desire of knowl\nedge. All knowledge"), "a desire of knowledge. All knowledge");
        // Two words, though they make one.
        assert_eq!(quoted("we know some\nthing, as something is some"), "we know some thing, as something is some");
        assert_eq!(quoted("the\ncat and the hat"), "the cat and the hat");
        // The word may stand whole on a page near.
        let near = page("Of the intelligent animals");
        let here = page("more intelli\ngent and more");
        assert_eq!(here.quote_among(0..here.text.len(), &[&near], None), "more intelligent and more");
        assert_eq!(here.quote(0..here.text.len()), "more intelli gent and more");
        // Or anywhere in the book; but not where the book has the first part as a word of its own.
        let book = Lexicon::of(["The intelligent are few."]);
        assert_eq!(here.quote_among(0..here.text.len(), &[], Some(&book)), "more intelligent and more");
        let book = Lexicon::of(["The intelligent are few. Intelli is a name."]);
        assert_eq!(here.quote_among(0..here.text.len(), &[&near], Some(&book)), "more intelli gent and more");
        // Not before a capital, a figure or a dash.
        assert_eq!(quoted("all knowl\nEdge knowledge"), "all knowl Edge knowledge");
        // A page's number between the lines is left out.
        assert_eq!(quoted("the latter are\n67\ngent and more"), "the latter are gent and more");
    }

    #[test]
    fn words_running_onto_the_next_page_are_joined() {
        let first = page("both as to what its funda-");
        assert_eq!(first.quote_on("as to what its funda-", "mental character is", &[], None), "as to what its fundamental character is");
        assert_eq!(first.quote_on("at last—", "the end", &[], None), "at last—the end");
        assert_eq!(first.quote_on("the end.", "The next", &[], None), "the end. The next");
        assert_eq!(first.quote_on("the end.", "", &[], None), "the end.");
    }

    /// A line of words as Windows reads them in a picture of type `size` points high, from `x` at `y`: each word's box
    /// reaches up to the tops of capitals, figures and tall letters and down to the tails of g, j, p, q and y, and each
    /// letter is half as wide as the type is high.
    fn read(words: &str, x: f32, y: f32, size: f32) -> Vec<crate::GivenWord> {
        let mut at = x;
        let mut line = Vec::new();
        for w in words.split(' ') {
            let tall = w.chars().any(|c| c.is_uppercase() || c.is_ascii_digit() || "bdfhijklt".contains(c));
            let tails = w.chars().any(|c| "gjpqy".contains(c));
            let wide = 0.5 * size * w.chars().count() as f32;
            let (top, bottom) = (if tall { y } else { y + 0.3 * size }, if tails { y + size } else { y + 0.75 * size });
            line.push((w.to_owned(), [at, top, at + wide, bottom]));
            at += wide + 0.3 * size;
        }
        line
    }

    #[test]
    fn the_running_text_is_told_from_heads_notes_and_numbers() {
        // Letters are six tenths as wide as the type is high, so the notes' are narrower than the text's.
        let word = |w: &str, x: f32, y: f32, high: f32| (w.to_owned(), [x, y, x + 0.6 * high * w.len() as f32, y + high]);
        let line = |words: &str, x: f32, y: f32, high: f32| {
            let mut x = x;
            let mut out = Vec::new();
            for w in words.split(' ') {
                out.push(word(w, x, y, high));
                x += 0.6 * high * w.len() as f32 + 0.4 * high;
            }
            out
        };
        // The running head has the page's number at its outer end, set apart; a number of the margin comes last.
        let mut head = vec![word("24", 50., 20., 10.)];
        head.extend(line("ARISTOTLE ON HIS PREDECESSORS.", 110., 20., 10.));
        let lines = vec![
            head,
            line("the first line of the text of the page", 50., 40., 10.),
            line("the second line of the text of the page", 50., 54., 10.),
            line("the last line of the text, which is funda-", 50., 68., 10.),
            line("1 i. e., the heavenly bodies, as below.", 50., 96., 7.),
            line("980a 21.", 300., 112., 7.),
        ];
        let page = PageText::of_lines(&lines);
        assert_eq!(&page.text[page.body_start()..page.body_end()], "the first line of the text of the page\nthe second line of the text of the page\nthe last line of the text, which is funda-");
        assert_eq!(page.notes().map(|notes| &page.text[notes]), Some("1 i. e., the heavenly bodies, as below."));
        // A page without a head begins at its first line.
        let plain = PageText::of_lines(&lines[1..4]);
        assert_eq!(plain.body_start(), 0);
        assert_eq!(plain.body_end(), plain.text.len());
        // Its number at the top, alone, goes too.
        let numbered = PageText::of_lines(&[vec![word("25", 200., 20., 10.)], lines[1].clone(), lines[2].clone()]);
        assert!(numbered.text[numbered.body_start()..].starts_with("the first line"));
    }

    #[test]
    fn a_line_without_tails_is_of_the_text_and_notes_stand_below_a_gap() {
        let text = [
            read("the delight they take in their senses; for apart", 50., 40., 10.),
            read("from their usefulness they are loved for their", 50., 54., 10.),
            read("own sake, and above all others the sense of sight.", 50., 68., 10.),
        ];
        // The text's last line has no letter with a tail, so it is lower than the rest; the notes below are smaller.
        let mut lines = text.to_vec();
        lines.extend([
            read("it does. Hence the latter are", 50., 82., 10.),
            read("1 i. e., the heavenly bodies, as below.", 50., 110., 7.),
            read("2 Cf. the passage quoted above.", 50., 119., 7.),
            read("24", 150., 132., 7.),
        ]);
        let page = PageText::of_lines(&lines);
        assert_eq!(page.text[..page.body_end()].lines().last(), Some("it does. Hence the latter are"));
        assert_eq!(page.notes().map(|notes| &page.text[notes]), Some("1 i. e., the heavenly bodies, as below.\n2 Cf. the passage quoted above."));
        // After the space between two paragraphs, with no notes below, it is the text's too.
        let mut lines = text.to_vec();
        lines.extend([read("it does. Hence the latter are", 50., 90., 10.), read("24", 150., 110., 7.)]);
        let page = PageText::of_lines(&lines);
        assert_eq!(page.text[..page.body_end()].lines().last(), Some("it does. Hence the latter are"));
        assert_eq!(page.notes(), None);
    }

    #[test]
    fn smaller_type_set_in_or_right_below_the_text_is_no_note() {
        let text = [
            read("the delight they take in their senses; for apart", 50., 40., 12.),
            read("from their usefulness they are loved for their", 50., 56., 12.),
            read("own sake, and above all others the sense of sight:", 50., 72., 12.),
        ];
        let quotation = |x: f32, y: f32| {
            [read("For not only with a view to action, but even", x, y, 10.), read("when we are not going to do anything, we prefer", x, y + 13., 10.)]
        };
        // A quotation set in after a gap, and one right below the text.
        for (x, y) in [(80., 96.), (50., 86.)] {
            let mut lines = text.to_vec();
            lines.extend(quotation(x, y));
            let page = PageText::of_lines(&lines);
            assert_eq!(page.body_end(), page.text.len(), "{:?}", page.text);
            assert_eq!(page.notes(), None);
        }
        // Lines in smaller type below a gap that begin at different places, as centred ones do, are no quotation.
        let mut lines = text.to_vec();
        lines.extend([read("This copy was downloaded from the library on a Saturday", 80., 100., 7.), read("All use subject to the terms", 120., 109., 7.)]);
        let page = PageText::of_lines(&lines);
        assert_eq!(page.text[..page.body_end()].lines().last(), Some("own sake, and above all others the sense of sight:"));
    }

    #[test]
    fn a_running_head_has_the_page_number_at_one_end_or_begins_a_page_near() {
        let text = || vec![read("the first line of the text of the page", 50., 40., 10.), read("the second line of the text of the page", 50., 54., 10.)];
        let page = |top: Vec<Vec<crate::GivenWord>>| PageText::of_lines(&[top, text()].concat());
        let body = |page: &PageText| page.text[page.body_start()..].to_owned();
        // The end of a paragraph above a heading, and the first line of a chapter in capitals, are no heads.
        assert_eq!(page(vec![read("the end of it.", 50., 0., 10.), read("ON WISDOM", 120., 20., 10.)]).body_start(), 0);
        assert_eq!(page(vec![read("ALL MANKIND HAVE AN INSTINCTIVE DESIRE", 50., 26., 10.)]).body_start(), 0);
        // A head with the page's number set apart at one end is left out, and so is the number when it was read apart.
        let mut head = read("24", 50., 20., 10.);
        head.extend(read("ARISTOTLE ON HIS PREDECESSORS.", 110., 20., 10.));
        assert!(body(&page(vec![head])).starts_with("the first line"));
        let apart = page(vec![read("ARISTOTLE ON HIS PREDECESSORS.", 110., 20., 10.), read("24", 50., 20., 10.)]);
        assert!(body(&apart).starts_with("the first line"), "{:?}", apart.text);
        // A head without a number is known by a page near that begins with it too, whatever number that one has.
        let plain = page(vec![read("ARISTOTLE ON HIS PREDECESSORS.", 110., 20., 10.)]);
        assert_eq!(plain.body_start(), 0);
        let mut head = read("ARISTOTLE ON HIS PREDECESSORS.", 110., 20., 10.);
        head.extend(read("26", 300., 20., 10.));
        let (near, other) = (page(vec![head]), page(vec![read("METAPHYSICS, BOOK I.", 110., 20., 10.)]));
        assert_eq!(plain.body_start_among(&[&other]), 0);
        assert!(plain.text[plain.body_start_among(&[&other, &near])..].starts_with("the first line"));
        // The page's number alone at the top goes, in brackets or between dashes, in figures or Roman ones.
        for number in ["[25]", "— xii —"] {
            assert!(body(&page(vec![read(number, 200., 20., 10.)])).starts_with("the first line"), "{number}");
        }
    }

    #[test]
    fn a_number_among_words_is_no_page_number() {
        let lines = [
            read("the delight they take in their senses; for apart", 50., 40., 10.),
            read("from their usefulness they are loved for their", 50., 54., 10.),
            read("own sake, as the translation published", 50., 68., 10.),
            read("by 1907.", 50., 82., 10.),
            read("24", 150., 100., 7.),
        ];
        let page = PageText::of_lines(&lines);
        assert_eq!(page.text[..page.body_end()].lines().last(), Some("by 1907."));
    }

    #[test]
    fn a_head_read_in_parts_or_with_its_number_misread_is_still_a_head() {
        let text = || {
            vec![
                read("the delight they take in their senses; for apart", 50., 40., 10.),
                read("from their usefulness they are loved for their", 50., 54., 10.),
                read("own sake, and above all others the sense of sight.", 50., 68., 10.),
            ]
        };
        let page = |top: Vec<Vec<crate::GivenWord>>| PageText::of_lines(&[top, text()].concat());
        let from = |page: &PageText, at: usize| page.text[at..].to_owned();
        // Windows reads a head with wide spaces between its parts as lines of their own at one height: all of them go.
        let parts = page(vec![read("CHAP. II.]", 50., 20., 10.), read("WISDOM", 140., 20., 10.), read("27", 250., 20., 10.)]);
        assert!(from(&parts, parts.body_start()).starts_with("the delight"), "{:?}", parts.text);
        // Without its number, it is known by a page near that begins with the same parts.
        let bare = page(vec![read("CHAP. II.]", 50., 20., 10.), read("WISDOM", 140., 20., 10.)]);
        assert!(from(&bare, bare.body_start()).starts_with("CHAP."), "{:?}", bare.text);
        assert!(from(&bare, bare.body_start_among(&[&parts])).starts_with("the delight"), "{:?}", bare.text);
        // Its number may be read with a letter for a figure ("7O" for 70).
        let mut head = read("7O", 50., 20., 10.);
        head.extend(read("ARISTOTLE ON HIS PREDECESSORS.", 110., 20., 10.));
        let misread = page(vec![head]);
        assert!(from(&misread, misread.body_start()).starts_with("the delight"), "{:?}", misread.text);
        let plain = page(vec![read("ARISTOTLE ON HIS PREDECESSORS.", 110., 20., 10.)]);
        assert!(from(&plain, plain.body_start_among(&[&misread])).starts_with("the delight"));
    }

    #[test]
    fn words_alone_at_the_foot_centred_or_to_the_right_are_no_quotation() {
        let text = [
            read("the delight they take in their senses; for apart", 50., 40., 10.),
            read("from their usefulness they are loved for their", 50., 54., 10.),
            read("own sake, and above all others the sense of sight.", 50., 68., 10.),
        ];
        let last = |page: &PageText| page.text[..page.body_end()].lines().last().map(str::to_owned);
        let sight = Some("own sake, and above all others the sense of sight.".to_owned());
        // Smaller words to the right (a library's stamp) or centred are neither text nor notes, and nor is a page's number
        // said in words.
        for foot in [read("Digitized by Google", 210., 100., 7.), read("Printed in Great Britain", 130., 100., 7.), read("Page 3 of 12", 140., 96., 10.)] {
            let mut lines = text.to_vec();
            lines.push(foot);
            let page = PageText::of_lines(&lines);
            assert_eq!(last(&page), sight, "{:?}", page.text);
            assert_eq!(page.notes(), None, "{:?}", page.text);
        }
        // Below notes too: a note that goes on over the page ends before them.
        let mut lines = text.to_vec();
        lines.extend([read("1 i. e., the heavenly bodies, as below.", 50., 96., 7.), read("Digitized by Google", 210., 120., 7.)]);
        let page = PageText::of_lines(&lines);
        assert_eq!(last(&page), sight, "{:?}", page.text);
        assert_eq!(page.notes().map(|notes| &page.text[notes]), Some("1 i. e., the heavenly bodies, as below."));
        // A single line set in near the edge stays: a quotation.
        let mut lines = text.to_vec();
        lines.push(read("For not only with a view to action, but even", 80., 96., 7.));
        let page = PageText::of_lines(&lines);
        assert_eq!(page.body_end(), page.text.len(), "{:?}", page.text);
    }

    #[test]
    fn a_smaller_quotation_set_in_above_the_notes_is_of_the_text() {
        // Four lines of the text in larger type; then a quotation in the notes' type, set in, longer than the text above
        // it; then the notes.
        let mut lines: Vec<Vec<crate::GivenWord>> =
            (0..4).map(|i| read("the delight they take in their senses; for apart", 50., 40. + 16. * i as f32, 12.)).collect();
        lines.extend((0..6).map(|i| read("For not only with a view to action, but even", 86., 112. + 13. * i as f32, 10.)));
        lines.extend((0..3).map(|i| read("1 i. e., the heavenly bodies, which go round", 50., 203. + 13. * i as f32, 10.)));
        let page = PageText::of_lines(&lines);
        assert_eq!(page.text[..page.body_end()].lines().last(), Some("For not only with a view to action, but even"), "{:?}", page.text);
        assert_eq!(page.notes().map(|notes| page.text[notes].lines().count()), Some(3));
    }

    #[test]
    fn notes_set_close_below_double_spaced_text_are_notes() {
        // The text's lines stand two lines apart; the notes follow at about that step, their own lines close.
        let mut lines: Vec<Vec<crate::GivenWord>> =
            (0..4).map(|i| read("the delight they take in their senses; for apart", 50., 40. + 24. * i as f32, 12.)).collect();
        lines.extend((0..3).map(|i| read("1 i. e., the heavenly bodies, which go round", 50., 137. + 12. * i as f32, 10.)));
        let page = PageText::of_lines(&lines);
        assert_eq!(page.text[..page.body_end()].lines().count(), 4, "{:?}", page.text);
        assert_eq!(page.notes().map(|notes| page.text[notes].lines().count()), Some(3));
    }

    #[test]
    fn notes_in_the_margin_put_after_the_footnotes_are_neither_text_nor_notes() {
        let mut lines: Vec<Vec<crate::GivenWord>> =
            (0..6).map(|i| read("the delight they take in their senses; for apart", 50., 40. + 14. * i as f32, 10.)).collect();
        lines.extend([read("1 i. e., the heavenly bodies, which go round", 50., 138., 7.), read("for ever in their circles, as is said", 50., 147., 7.)]);
        // Beside the text's first lines, in the margin.
        lines.extend([read("Experience and art", 300., 40., 7.), read("compared with wisdom", 300., 49., 7.)]);
        let page = PageText::of_lines(&lines);
        // Windows's order puts them after everything else.
        assert!(page.text.ends_with("compared with wisdom"), "{:?}", page.text);
        assert_eq!(page.text[..page.body_end()].lines().count(), 6, "{:?}", page.text);
        assert_eq!(
            page.notes().map(|notes| &page.text[notes]),
            Some("1 i. e., the heavenly bodies, which go round\nfor ever in their circles, as is said")
        );
    }

    #[test]
    fn a_word_is_found_whole() {
        let p = page("The sub-\nstance isn't “clear”.");
        assert_eq!(&p.text[p.word_at(5)], "sub-\nstance");
        assert_eq!(&p.text[p.word_at(11)], "sub-\nstance");
        assert_eq!(&p.text[p.word_at(18)], "isn't");
        assert_eq!(&p.text[p.word_at(24)], "“");
        assert_eq!(p.word_at(900), p.text.len()..p.text.len());
        assert_eq!(PageText::default().word_at(3), 0..0);
    }
}
