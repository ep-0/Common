//! The passage someone means who says something about the text without saying where.

use unicode_segmentation::UnicodeSegmentation as _;

use super::{Editor, Position, Selection};

impl Editor {
    /// What is selected, without the space around it, or else the sentence with the caret. None where there are no words.
    pub fn passage_meant(&self) -> Option<Selection> {
        let (mut from, mut to) = self.ordered();
        if from == to {
            let text = &self.doc.block(from.block).filter(|b| b.kind.is_textual())?.inline.text;
            let (at, sentence) = text.split_sentence_bound_indices().take_while(|(at, _)| *at <= from.offset).last()?;
            (from.offset, to.offset) = (at, at + sentence.len());
        }
        // From the first word to the last one, in whichever paragraphs they are.
        let (mut first, mut last) = (self.ix(from.block), self.ix(to.block));
        let words = |ix: usize, from: usize, to: usize| {
            let part = self.doc.blocks.get(ix)?.inline.text.get(from..to)?;
            let start = part.len() - part.trim_start().len();
            (!part.trim().is_empty()).then(|| (from + start, from + part.trim_end().len()))
        };
        let end_of = |ix: usize| self.doc.blocks[ix].inline.len();
        while first < last && words(first, from.offset, end_of(first)).is_none() {
            first += 1;
            from.offset = 0;
        }
        while first < last && words(last, 0, to.offset).is_none() {
            last -= 1;
            to.offset = end_of(last);
        }
        let start = words(first, from.offset, if first == last { to.offset } else { end_of(first) })?.0;
        let end = words(last, if first == last { from.offset } else { 0 }, to.offset)?.1;
        let at = |ix: usize, offset| Position { block: self.doc.blocks[ix].id, offset };
        Some(Selection { anchor: at(first, start), head: at(last, end) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meant(ed: &mut Editor, from: (usize, usize), to: (usize, usize)) -> Option<String> {
        let at = |(ix, offset): (usize, usize)| Position { block: ed.doc.blocks[ix].id, offset };
        let sel = Selection { anchor: at(from), head: at(to) };
        ed.set_selection(sel);
        let passage = ed.passage_meant()?;
        ed.set_selection(passage);
        Some(ed.selected_text())
    }

    #[test]
    fn a_sentence_or_the_words_that_are_selected() {
        let mut ed = Editor::from_markdown("One is here. Two is  there.\n\nThree.\n\nFour.\n");
        assert_eq!(meant(&mut ed, (0, 3), (0, 3)).as_deref(), Some("One is here."));
        assert_eq!(meant(&mut ed, (0, 13), (0, 13)).as_deref(), Some("Two is  there."));
        assert_eq!(meant(&mut ed, (0, 27), (0, 27)).as_deref(), Some("Two is  there."), "at the end of it");
        assert_eq!(meant(&mut ed, (0, 12), (0, 17)).as_deref(), Some("Two"));
        assert_eq!(meant(&mut ed, (1, 6), (2, 4)).as_deref(), Some("Four"), "nothing of the first");
        assert_eq!(meant(&mut ed, (2, 0), (0, 13)).as_deref(), Some("Two is  there.\nThree."), "the end of it is before the next");
        assert_eq!(meant(&mut ed, (0, 12), (0, 13)), None, "a space");
        let mut empty = Editor::from_markdown("");
        assert_eq!(meant(&mut empty, (0, 0), (0, 0)), None);
    }
}
