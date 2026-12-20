//! Marking what is still to be written, and going from one gap to the next.

use std::time::Instant;

use super::{EditIntent, Editor, Position, Selection};
use crate::gaps::{CLOSE, OPEN};
use crate::{Inline, Style};

impl Editor {
    /// Marks a gap: around the selected words, or an empty one at the caret, which is then in it. In a gap the caret
    /// goes on after it. False where nothing can be marked.
    pub fn mark_gap(&mut self, now: Instant) -> bool {
        let sel = self.selection();
        let ranges = self.selected_ranges();
        let caret = sel.head;
        let Some(b) = self.doc.block(caret.block).filter(|b| b.kind.is_textual()) else { return false };
        if sel.is_collapsed()
            && let Some(gap) = b.gaps().into_iter().find(|r| r.start < caret.offset && caret.offset < r.end)
        {
            self.set_selection(Selection::caret(Position { block: caret.block, offset: gap.end }));
            return true;
        }
        // Words with brackets, or of more than one paragraph, stay as they are: the gap comes after them.
        let (block, range) = match ranges.as_slice() {
            [(block, r)] if !b.inline.text[r.clone()].contains(['[', ']', '\n']) => (*block, r.clone()),
            _ => match ranges.last() {
                Some((block, r)) if self.doc.block(*block).is_some_and(|b| b.kind.is_textual()) => (*block, r.end..r.end),
                _ => return false,
            },
        };
        self.history.barrier();
        self.run(EditIntent::Other, now, |ed, steps| {
            let text = &ed.doc.blocks[ed.ix(block)].inline;
            let style = Style { atom: None, link: None, marks: text.typing_style(range.start).marks };
            let mut gap = Inline::styled(OPEN, style.clone());
            gap.append(&text.slice(range.clone()));
            let inside = range.start + gap.len();
            gap.append(&Inline::styled(CLOSE, style));
            ed.text_step(steps, block, range, gap);
            ed.sel = Selection::caret(Position { block, offset: inside });
        });
        self.history.barrier();
        true
    }

    /// The gap after the caret, or the first one when there is none after it.
    pub fn next_gap(&self) -> Option<Selection> {
        let gaps = self.doc.gaps();
        let at = self.selection();
        let place = |p: Position| (self.doc.index_of(p.block).unwrap_or(0), p.offset);
        let here = place(at.anchor).max(place(at.head));
        let after = gaps.iter().find(|(id, r)| (self.doc.index_of(*id).unwrap_or(0), r.end) > here);
        let (block, r) = after.or(gaps.first())?.clone();
        // With its brackets, so that what is typed takes its place.
        Some(Selection { anchor: Position { block, offset: r.start }, head: Position { block, offset: r.end } })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gaps::gaps_in;
    use crate::markdown;

    fn editor(md: &str) -> Editor {
        let mut ed = Editor::from_markdown(md);
        ed.check_invariants = true;
        ed
    }

    #[test]
    fn gaps_are_found_and_not_counted() {
        let of = |t: &str| gaps_in(t).into_iter().map(|r| t[r].to_owned()).collect::<Vec<_>>();
        assert_eq!(of("a [?find Kant] b [?] c"), ["[?find Kant]", "[?]"]);
        assert_eq!(of("[? a [?b] c] [?open"), ["[?b]"]);
        assert!(of("no [gap], [really?] [?\n]").is_empty());
        let ed = editor("One two [?three four five] six.\n\n`[?code]` word\n");
        assert_eq!(ed.doc.gaps().len(), 1);
        assert_eq!(ed.doc.word_count(), 4);
    }

    #[test]
    fn a_gap_is_marked_and_kept_in_the_file() {
        let now = Instant::now();
        let mut ed = editor("Kant says so.\n\nAnd Hume.\n");
        let (first, second) = (ed.doc.blocks[0].id, ed.doc.blocks[1].id);
        ed.set_selection(Selection::caret(Position { block: first, offset: 4 }));
        assert!(ed.mark_gap(now));
        ed.insert_text("where? see @kant", now);
        assert_eq!(ed.doc.blocks[0].text(), "Kant[?where? see @kant] says so.");
        let md = ed.to_markdown();
        markdown::verify(&ed.doc, &md).expect("reopens as it is");
        assert_eq!(editor(&md).doc.gaps().len(), 1, "{md}");
        // From inside a gap it goes on after it.
        ed.mark_gap(now);
        assert_eq!(ed.selection().head.offset, "Kant[?where? see @kant]".len());
        // Around selected words, and after several paragraphs.
        ed.set_selection(Selection { anchor: Position { block: second, offset: 4 }, head: Position { block: second, offset: 8 } });
        ed.mark_gap(now);
        assert_eq!(ed.doc.blocks[1].text(), "And [?Hume].");
        ed.select_all();
        ed.mark_gap(now);
        assert_eq!(ed.doc.blocks[1].text(), "And [?Hume].[?]");
        assert!(ed.undo() && ed.undo());
        assert_eq!(ed.doc.blocks[1].text(), "And Hume.");
    }

    #[test]
    fn the_next_gap_comes_after_this_one_and_round_again() {
        let mut ed = editor("a [?1] b [?2]\n\nc\n\n[?3]\n");
        let mut seen = Vec::new();
        for _ in 0..4 {
            let next = ed.next_gap().expect("a gap");
            ed.set_selection(next);
            seen.push(ed.selected_text());
        }
        assert_eq!(seen, ["[?1]", "[?2]", "[?3]", "[?1]"]);
        assert!(editor("none").next_gap().is_none());
    }
}
