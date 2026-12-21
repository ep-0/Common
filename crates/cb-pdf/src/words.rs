//! The text of a page and what can be asked of it: what stands at a point, where words stand, how they are quoted.

use std::ops::Range;

use crate::Lexicon;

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
    pub fn quote_among(&self, range: Range<usize>, near: &[&PageText], book: Option<&Lexicon>) -> String {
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
    pub fn quote_on(&self, before: &str, after: &str, near: &[&PageText], book: Option<&Lexicon>) -> String {
        let mut out = before.trim().to_owned();
        let after = after.trim();
        if !after.is_empty() {
            self.run_on(&mut out, after, near, book);
        }
        out
    }

    /// Adds a line to the words before it: after a space, or with none where it goes on with a word or a dash.
    fn run_on(&self, out: &mut String, line: &str, near: &[&PageText], book: Option<&Lexicon>) {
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
    fn divides(&self, before: &str, after: &str, near: &[&PageText], book: Option<&Lexicon>) -> bool {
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

    /// Where the running text of the page ends: after its last line in the type of the text, before what stands below
    /// it in smaller type (the notes) and the page's number. The end of the text when that can't be told.
    pub fn body_end(&self) -> usize {
        let lines = self.lines();
        let Some(usual) = usual_height(&lines) else { return self.text.len() };
        let body = |l: &&Line<'_>| l.high >= 0.9 * usual && !l.number();
        lines.iter().rev().find(body).map_or(self.text.len(), |l| l.range.end)
    }

    /// Where the running text of the page begins: after a running head (in capitals, or a short line above a wider
    /// gap than between the lines) and the page's number at the top.
    pub fn body_start(&self) -> usize {
        let lines = self.lines();
        let Some(usual) = usual_height(&lines) else { return 0 };
        let widest = lines.iter().fold(0.0_f32, |m, l| m.max(l.x1 - l.x0));
        let mut start = 0;
        for (i, line) in lines.iter().enumerate().take(3) {
            let capitals = line.text.chars().any(char::is_alphabetic) && !line.text.chars().any(char::is_lowercase);
            let gap = lines.get(i + 1).map_or(0.0, |next| next.y0 - line.y1);
            let apart = line.x1 - line.x0 < 0.6 * widest && gap > 0.9 * usual;
            if !(line.number() || capitals || apart) {
                break;
            }
            start = lines.get(i + 1).map_or(self.text.len(), |next| next.range.start);
        }
        start
    }

    /// The lines of the text that have letters, with where they stand.
    fn lines(&self) -> Vec<Line<'_>> {
        let mut lines = Vec::new();
        let mut from = 0;
        for text in self.text.split('\n') {
            let range = from..from + text.len();
            from = range.end + 1;
            let (first, end) = (self.chars.partition_point(|c| c.at < range.start), range.end);
            let boxes = self.chars[first..].iter().take_while(move |c| c.at < end).filter(|c| {
                self.text[c.at..].chars().next().is_some_and(|c| !c.is_whitespace())
            });
            let mut line = Line { text, range, x0: f32::MAX, y0: f32::MAX, x1: f32::MIN, y1: f32::MIN, high: 0.0 };
            for c in boxes {
                (line.x0, line.y0, line.x1, line.y1) = (line.x0.min(c.x0), line.y0.min(c.y0), line.x1.max(c.x1), line.y1.max(c.y1));
                line.high = line.high.max(c.y1 - c.y0);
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

/// A line of a page's text and where it stands; `high` is the height of its largest letter.
struct Line<'a> {
    text: &'a str,
    range: Range<usize>,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    high: f32,
}

impl Line<'_> {
    /// Whether it is a number on its own, or a short one of figures (a page's number, one in the margin).
    fn number(&self) -> bool {
        let letters = self.text.chars().filter(|c| c.is_alphanumeric()).count();
        let figure = self.text.chars().any(|c| c.is_ascii_digit());
        figure && letters <= 8 || self.text.trim().chars().all(|c| matches!(c, 'i' | 'v' | 'x' | 'l' | '.'))
    }
}

/// The height of the letters of most lines.
fn usual_height(lines: &[Line<'_>]) -> Option<f32> {
    let mut highs: Vec<f32> = lines.iter().filter(|l| l.text.chars().filter(|c| c.is_alphabetic()).count() >= 20).map(|l| l.high).collect();
    highs.sort_by(f32::total_cmp);
    highs.get(highs.len() / 2).copied()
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

    #[test]
    fn the_running_text_is_told_from_heads_notes_and_numbers() {
        let word = |w: &str, x: f32, y: f32, high: f32| (w.to_owned(), [x, y, x + 6. * w.len() as f32, y + high]);
        let line = |words: &str, y: f32, high: f32| {
            let mut x = 50.;
            let mut out = Vec::new();
            for w in words.split(' ') {
                out.push(word(w, x, y, high));
                x += 6. * w.len() as f32 + 4.;
            }
            out
        };
        let lines = vec![
            line("ARISTOTLE ON HIS PREDECESSORS.", 20., 10.),
            line("the first line of the text of the page", 40., 10.),
            line("the second line of the text of the page", 54., 10.),
            line("the last line of the text, which is funda-", 68., 10.),
            line("1 i. e., the heavenly bodies, as below.", 96., 7.),
            line("24", 112., 7.),
        ];
        let page = PageText::of_lines(&lines);
        assert_eq!(&page.text[page.body_start()..page.body_end()], "the first line of the text of the page\nthe second line of the text of the page\nthe last line of the text, which is funda-");
        // A page without a head begins at its first line.
        let plain = PageText::of_lines(&lines[1..4]);
        assert_eq!(plain.body_start(), 0);
        assert_eq!(plain.body_end(), plain.text.len());
        // Its number at the top, alone, goes too.
        let numbered = PageText::of_lines(&[vec![word("25", 200., 20., 10.)], lines[1].clone(), lines[2].clone()]);
        assert!(numbered.text[numbered.body_start()..].starts_with("the first line"));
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
