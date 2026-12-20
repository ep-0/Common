//! The text of a page and what can be asked of it: what stands at a point, where words stand, how they are quoted.

use std::ops::Range;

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
        let (start, end) = (whole(&self.text, range.start), whole(&self.text, range.end));
        let mut out = String::new();
        for line in self.text[start..end.max(start)].lines() {
            let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
            if line.is_empty() {
                continue;
            }
            if out.is_empty() {
                out = line;
                continue;
            }
            let next = line.chars().next();
            if out.ends_with(['-', '\u{AD}', '\u{2010}']) && next.is_some_and(char::is_alphanumeric) {
                if !self.keeps_hyphen(&out, &line) {
                    out.pop();
                }
            } else if !out.ends_with('—') && next != Some('—') {
                out.push(' ');
            }
            out.push_str(&line);
        }
        let mut written = String::with_capacity(out.len());
        for c in out.chars() {
            match crate::glyphs::ligature(c) {
                Some(letters) => written.push_str(letters),
                None => written.push(c),
            }
        }
        written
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
