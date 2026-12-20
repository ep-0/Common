//! Another text in place of the whole one: what another program wrote, an earlier version, or text from before a crash.

use std::sync::Arc;
use std::time::Instant;

use super::{BlockId, Container, ContainerId, Document, EditIntent, Editor, Seg, Selection, Step, Transaction};
use crate::{Block, markdown};

impl Editor {
    /// Grows whenever another text takes the place of the whole one, also by undo and redo. Places in it are only about
    /// right from then on.
    #[must_use]
    pub fn times_replaced(&self) -> u64 {
        self.replaced
    }

    /// Puts `markdown` in place of the text, as one undo step. The caret stays about where it was.
    pub fn replace_text(&mut self, markdown: &str, now: Instant) {
        self.end_composition();
        let before = self.sel;
        let mut next = markdown::parse(markdown);
        // No block may have the id of one that was here, for the caret and the layouts are kept by id.
        let (ids, revs, containers) = (self.doc.next_id, self.doc.next_rev, self.doc.next_cid);
        for b in &mut next.blocks {
            b.id = BlockId(b.id.0 + ids);
            b.rev += revs;
            for c in &mut b.path {
                match c {
                    Container::Quote { id } => *id = ContainerId(id.0 + containers),
                    Container::Item(item) => item.id = ContainerId(item.id.0 + containers),
                }
            }
        }
        next.next_id += ids;
        next.next_rev += revs;
        next.next_cid += containers;
        let map = counterparts(&self.doc.blocks, &next.blocks);
        let step = Step::Whole { removed: Arc::new(self.doc.clone()), inserted: Arc::new(next), map };
        let (anchor, head) = (self.anchor_at(before.anchor), self.anchor_at(before.head));
        self.apply_step(&step);
        self.sel = Selection { anchor: self.resolve_anchor(anchor), head: self.resolve_anchor(head) };
        self.pending = None;
        self.history.barrier();
        let after = self.sel;
        self.history.push(Transaction { steps: vec![step], before, after, intent: EditIntent::Other, time: now, group: None });
        self.history.barrier();
        if self.check_invariants {
            self.doc.debug_check();
        }
    }
}

/// `next` in place of `doc`. No id is ever given out twice.
pub(super) fn put(doc: &mut Document, next: &Document) {
    let (ids, revs, containers) = (doc.next_id, doc.next_rev, doc.next_cid);
    *doc = next.clone();
    doc.next_id = doc.next_id.max(ids);
    doc.next_rev = doc.next_rev.max(revs);
    doc.next_cid = doc.next_cid.max(containers);
}

/// Where a place in each old block goes: to the same paragraph before and after what is different, and as far into that
/// as it was.
fn counterparts(old: &[Block], new: &[Block]) -> Vec<Seg> {
    let same = |(a, b): &(&Block, &Block)| a.inline.text == b.inline.text;
    let start = old.iter().zip(new).take_while(same).count();
    let end = old[start..].iter().rev().zip(new[start..].iter().rev()).take_while(same).count();
    let last = new.len() - 1;
    let to = |ix: usize| match ix {
        ix if ix < start => ix,
        ix if ix >= old.len() - end => new.len() - (old.len() - ix),
        ix => ix.min((new.len() - end).saturating_sub(1).max(start)).min(last),
    };
    let seg = |(ix, b): (usize, &Block)| Seg { from: b.id, lo: 0, hi: usize::MAX, to: new[to(ix)].id, at: 0 };
    old.iter().enumerate().map(seg).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::Position;

    #[test]
    fn another_text_is_one_step_and_undo_gives_back_every_byte() {
        let first = "# On time\n\nOne  paragraph.\n\n* a\n* b\n\nThe *last* one.[^1]\n\n[^1]: A note.\n\n";
        let other = "# On time\n\nOne paragraph, and more of it.\n\nThe *last* one.\n";
        let mut ed = Editor::from_markdown(first);
        let last = ed.doc.blocks.iter().find(|b| b.text().starts_with("The last")).expect("there").id;
        ed.set_selection(Selection::caret(Position { block: last, offset: 4 }));
        ed.insert_text("very ", Instant::now());
        let typed = ed.to_markdown();

        ed.replace_text(other, Instant::now());
        assert_eq!(ed.to_markdown(), other);
        let (_, paragraph) = ed.caret_paragraph();
        assert!(paragraph.starts_with("The"), "the caret is in {paragraph:?}");
        ed.insert_text("!", Instant::now());
        assert!(ed.undo() && ed.undo());
        assert_eq!(ed.to_markdown(), typed);
        assert!(ed.undo());
        assert_eq!(ed.to_markdown(), first);
        assert!(ed.redo() && ed.redo());
        assert_eq!(ed.to_markdown(), other);

        ed.replace_text("", Instant::now());
        assert_eq!(ed.to_markdown().trim(), "");
        assert!(ed.undo());
        assert_eq!(ed.to_markdown(), other);
    }
}
