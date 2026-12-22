//! Tab in a paragraph moves its line in. Markdown has no indents and strips the spaces and tabs a line begins with, so the
//! gap is made of em spaces, which are letters to it: every program that shows the file shows the gap too. To the caret
//! it is one thing.

use unicode_segmentation::GraphemeCursor;

use super::{Editor, Position, Selection, Step};
use crate::{Block, BlockId, BlockKind, Inline, Marks, Style};

const EM_SPACE: char = '\u{2003}';

/// As wide as three letters are high: about half an inch, as in Word.
pub const INDENT: &str = "\u{2003}\u{2003}\u{2003}";

/// Where the caret is after one step to the left of `off`.
pub(super) fn prev_stop(s: &str, off: usize) -> usize {
    if s[..off].ends_with(INDENT) {
        return off - INDENT.len();
    }
    GraphemeCursor::new(off, s.len(), true).prev_boundary(s, 0).ok().flatten().unwrap_or(0)
}

/// The same to the right.
pub(super) fn next_stop(s: &str, off: usize) -> usize {
    if s[off..].starts_with(INDENT) {
        return off + INDENT.len();
    }
    GraphemeCursor::new(off, s.len(), true).next_boundary(s, 0).ok().flatten().unwrap_or(s.len())
}

/// Where the line (after a paragraph's beginning or a Shift+Enter) begins that `off` is in.
fn line_start(s: &str, off: usize) -> usize {
    s[..off].rfind('\n').map_or(0, |i| i + 1)
}

/// How much of the beginning of `line` Shift+Tab takes away.
fn moved_in(line: &str) -> usize {
    if line.starts_with('\t') {
        return 1;
    }
    line.chars().take(INDENT.chars().count()).take_while(|c| *c == EM_SPACE).map(char::len_utf8).sum()
}

/// Whether Tab moves its lines. In a list it moves the whole item.
fn takes_indent(b: &Block) -> bool {
    b.kind == BlockKind::Paragraph && b.list_item().is_none_or(|item| !item.first)
}

impl Editor {
    /// The beginnings of the lines that Tab is for: the one with the caret, or the first of every selected paragraph.
    fn lines_to_move(&self) -> Vec<(BlockId, usize)> {
        let ranges = self.selected_ranges();
        let several = ranges.len() > 1;
        let takes = |(k, (id, r)): (usize, &(BlockId, std::ops::Range<usize>))| {
            let b = self.doc.block(*id).filter(|b| takes_indent(b))?;
            // The selection ends before the last one, or there is nothing in it to move.
            let nothing = several && (!b.has_words() || k + 1 == ranges.len() && r.end == 0);
            (!nothing).then(|| (*id, if several { 0 } else { line_start(b.text(), r.start) }))
        };
        ranges.iter().enumerate().filter_map(takes).collect()
    }

    /// Puts the gap before the lines, or at the caret if there are words before it in its line. False if nothing was
    /// moved.
    pub(super) fn indent_lines(&mut self, steps: &mut Vec<Step>) -> bool {
        let lines = self.lines_to_move();
        if self.sel.is_collapsed() {
            let Some((block, line)) = lines.first().copied() else { return false };
            let at = self.sel.head.offset;
            let inline = &self.doc.blocks[self.ix(block)].inline;
            let (at, marks) = if crate::times::has_words(&inline.text[line..at]) {
                (at, inline.typing_style(at).marks.with(Marks::CODE, false))
            } else {
                (line, Marks::NONE)
            };
            self.text_step(steps, block, at..at, Inline::styled(INDENT, Style::marks(marks)));
            self.sel = Selection::caret(Position { block, offset: self.sel.head.offset + INDENT.len() });
            return true;
        }
        let (anchor, head) = (self.anchor_at(self.sel.anchor), self.anchor_at(self.sel.head));
        for (block, line) in &lines {
            self.text_step(steps, *block, *line..*line, Inline::plain(INDENT));
        }
        self.sel = Selection { anchor: self.resolve_anchor(anchor), head: self.resolve_anchor(head) };
        !lines.is_empty()
    }

    /// Takes the gap away again. Says from which paragraphs.
    pub(super) fn outdent_lines(&mut self, steps: &mut Vec<Step>) -> Vec<BlockId> {
        let (anchor, head) = (self.anchor_at(self.sel.anchor), self.anchor_at(self.sel.head));
        let mut moved = Vec::new();
        for (block, line) in self.lines_to_move() {
            let gap = moved_in(&self.doc.blocks[self.ix(block)].text()[line..]);
            if gap > 0 {
                self.text_step(steps, block, line..line + gap, Inline::default());
                moved.push(block);
            }
        }
        self.sel = Selection { anchor: self.resolve_anchor(anchor), head: self.resolve_anchor(head) };
        moved
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;
    use crate::markdown;

    fn editor(md: &str) -> Editor {
        let mut ed = Editor::from_markdown(md);
        ed.check_invariants = true;
        ed
    }

    fn caret(ed: &mut Editor, ix: usize, offset: usize) {
        let block = ed.doc.blocks[ix].id;
        ed.set_selection(Selection::caret(Position { block, offset }));
    }

    /// The file, which has to open as what is on the page. Gaps show as `>`.
    fn file(ed: &Editor) -> String {
        let md = ed.to_markdown();
        markdown::verify(&ed.doc, &md).expect("reopens as it is");
        md.replace(INDENT, ">")
    }

    fn tab(ed: &mut Editor) -> bool {
        ed.indent(Instant::now())
    }

    fn back(ed: &mut Editor) -> bool {
        ed.outdent(Instant::now())
    }

    #[test]
    fn tab_moves_a_paragraph_in_and_shift_tab_back() {
        let md = "# Title\n\nWhy is *it* so?\n";
        let mut ed = editor(md);
        caret(&mut ed, 1, 0);
        assert!(tab(&mut ed));
        assert_eq!((file(&ed).as_str(), ed.selection().head.offset), ("# Title\n\n>Why is *it* so?\n", INDENT.len()));
        assert!(tab(&mut ed));
        assert_eq!(file(&ed), "# Title\n\n>>Why is *it* so?\n");
        // From anywhere in the line.
        let end = ed.doc.blocks[1].inline.len();
        caret(&mut ed, 1, end);
        assert!(back(&mut ed) && back(&mut ed));
        assert_eq!((file(&ed).as_str(), ed.selection().head.offset), (md, "Why is it so?".len()));
        assert!(!back(&mut ed), "there is nothing left to take away");
        assert_eq!(ed.history.len(), 4);
        while ed.undo() {}
        assert_eq!(ed.to_markdown(), md);
        caret(&mut ed, 0, 0);
        assert!(!tab(&mut ed) && !back(&mut ed), "a heading stays where it is");
    }

    #[test]
    fn an_empty_paragraph_can_begin_with_it() {
        let mut ed = editor("");
        assert!(tab(&mut ed));
        assert_eq!(file(&ed), ">\n");
        for c in ["W", "h", "y"] {
            ed.type_text(c, Instant::now());
        }
        assert_eq!(file(&ed), ">Why\n");
        // The next one begins at the margin.
        ed.split_block(Instant::now());
        ed.type_text("S", Instant::now());
        assert_eq!(file(&ed), ">Why\n\nS\n");
        // The mark after it is an opening one.
        let mut ed = editor("");
        tab(&mut ed);
        ed.type_text("\"", Instant::now());
        ed.type_text("a", Instant::now());
        assert_eq!(file(&ed), ">\u{201c}a\n");
    }

    #[test]
    fn the_caret_and_backspace_take_it_as_one_thing() {
        let mut ed = editor("Why\n");
        tab(&mut ed);
        ed.move_left(false);
        assert_eq!(ed.selection().head.offset, 0);
        ed.move_right(false);
        assert_eq!(ed.selection().head.offset, INDENT.len());
        ed.move_right(false);
        assert_eq!(ed.selection().head.offset, INDENT.len() + 1);
        ed.move_left(false);
        ed.delete_backward(Instant::now());
        assert_eq!(file(&ed), "Why\n");
        tab(&mut ed);
        ed.move_left(false);
        ed.delete_forward(Instant::now());
        assert_eq!(file(&ed), "Why\n");
    }

    #[test]
    fn within_a_line_the_gap_is_at_the_caret() {
        let mut ed = editor("**Why so?**\n");
        caret(&mut ed, 0, 3);
        assert!(tab(&mut ed));
        assert_eq!(file(&ed), "**Why> so?**\n");
        assert!(!back(&mut ed));
        // After Shift+Enter a line of its own is moved.
        let mut ed = editor("One\\\ntwo\n");
        caret(&mut ed, 0, 4);
        assert!(tab(&mut ed));
        assert_eq!(file(&ed), "One\\\n>two\n");
        let end = ed.doc.blocks[0].inline.len();
        caret(&mut ed, 0, end);
        assert!(back(&mut ed));
        assert_eq!(file(&ed), "One\\\ntwo\n");
    }

    #[test]
    fn a_selection_is_moved_and_not_replaced() {
        let md = "One\n\n## Two\n\nthree\n\n- four\n- five\n\nsix\n";
        let mut ed = editor(md);
        let place = |ed: &Editor, ix: usize, offset| Position { block: ed.doc.blocks[ix].id, offset };
        ed.set_selection(Selection { anchor: place(&ed, 0, 1), head: place(&ed, 5, 0) });
        assert!(tab(&mut ed));
        assert_eq!(file(&ed), ">One\n\n## Two\n\n>three\n\n- four\n  - five\n\nsix\n");
        assert_eq!(ed.selection().anchor, place(&ed, 0, INDENT.len() + 1));
        assert!(back(&mut ed));
        assert_eq!(file(&ed), "One\n\n## Two\n\nthree\n\nfour\n\nfive\n\nsix\n", "of a list every item goes one level out");
        ed.undo();
        ed.undo();
        assert_eq!(ed.to_markdown(), md);
        // Within one paragraph.
        ed.set_selection(Selection { anchor: place(&ed, 2, 1), head: place(&ed, 2, 3) });
        assert!(tab(&mut ed));
        assert_eq!((ed.doc.blocks[2].text().replace(INDENT, ">").as_str(), ed.selected_text().as_str()), (">three", "hr"));
    }

    #[test]
    fn it_lives_with_every_kind_of_text() {
        for words in ["- no list", "# no heading", "1. no number", "> no quotation", "*it*", "[a](b)", "`code`", "    x", "(@a) b", "+"] {
            let mut ed = editor("");
            tab(&mut ed);
            ed.insert_text(words, Instant::now());
            assert_eq!(file(&ed).matches('>').count() - words.matches('>').count(), 1, "{words}");
            // At the end of a line, and alone in one.
            tab(&mut ed);
            ed.insert_line_break(Instant::now());
            tab(&mut ed);
            ed.insert_line_break(Instant::now());
            ed.insert_text("so", Instant::now());
            file(&ed);
        }
    }
}
