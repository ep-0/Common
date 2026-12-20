//! Writing numbered premises. Enter in one begins the next, a number typed in brackets becomes a reference to the
//! premise that has it, and no two premises have the same label, whatever is split or pasted.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;
use std::time::Instant;

use super::{EditIntent, Editor, Fragment, Position, Step};
use crate::premises::{fresh_label, reference, reference_label, references_in};
use crate::{Block, BlockId, BlockKind, Inline, Style};

impl Editor {
    fn premise_labels(&self) -> HashSet<String> {
        let refs = self.doc.blocks.iter().flat_map(|b| references_in(&b.inline)).map(|(_, l)| l.to_owned());
        refs.chain(self.doc.blocks.iter().filter_map(|b| b.premise_label().map(str::to_owned))).collect()
    }

    /// A premise with a label of its own.
    pub(super) fn new_premise(&self) -> BlockKind {
        BlockKind::Premise(fresh_label(&mut self.premise_labels()).into())
    }

    /// Where a premise begins.
    pub fn premise_of(&self, label: &str) -> Option<Position> {
        let b = self.doc.blocks.iter().find(|b| b.premise_label() == Some(label))?;
        Some(Position { block: b.id, offset: 0 })
    }

    /// The premises that the caret's paragraph refers to, with their numbers: without them it says little.
    pub fn premises_meant(&self) -> Vec<String> {
        let Some(here) = self.doc.block(self.selection().head.block) else { return Vec::new() };
        let meant: HashSet<&str> = references_in(&here.inline).map(|(_, label)| label).collect();
        let premises = self.doc.blocks.iter().filter(|b| b.kind.is_premise()).enumerate();
        premises
            .filter(|(_, b)| b.premise_label().is_some_and(|label| meant.contains(label)))
            .map(|(ix, b)| format!("({}) {}", ix + 1, self.doc.with_numbers(&b.inline).replace(crate::inline::ATOM_CHAR, "")))
            .collect()
    }

    /// The paragraphs of the selection become premises, or plain paragraphs again if all of them are premises. They
    /// leave the list or quotation they were in. False where there is nothing to number.
    pub fn toggle_premise(&mut self, now: Instant) -> bool {
        let selected = self.selected_ranges();
        let several = selected.len() > 1;
        let takes = |b: &Block| {
            b.kind.is_textual() && !b.kind.is_note() && b.kind != BlockKind::Title && !(several && b.inline.is_blank())
        };
        let ids: Vec<BlockId> = selected.iter().filter_map(|(id, _)| self.doc.block(*id)).filter(|b| takes(b)).map(|b| b.id).collect();
        if ids.is_empty() {
            return false;
        }
        let all = ids.iter().all(|id| self.doc.block(*id).is_some_and(|b| b.kind.is_premise()));
        self.history.barrier();
        self.run(EditIntent::Other, now, |ed, steps| {
            for id in ids {
                let ix = ed.ix(id);
                if !all && ed.doc.blocks[ix].kind.is_premise() {
                    continue;
                }
                let kind = if all { BlockKind::Paragraph } else { ed.new_premise() };
                ed.update_block(steps, ix, |b| {
                    b.kind = kind;
                    b.path.clear();
                });
            }
        });
        self.history.barrier();
        true
    }

    /// The number just typed in brackets, `end` being after the closing one: what stands for it in the text if there is
    /// such a premise.
    pub(super) fn typed_reference(&self, block: BlockId, end: usize) -> Option<(Range<usize>, Inline)> {
        let b = self.doc.block(block)?;
        let before = b.inline.text[..end].strip_suffix(')')?;
        let digits = before.len() - before.trim_end_matches(|c: char| c.is_ascii_digit()).len();
        let start = before[..before.len() - digits].strip_suffix('(')?.len();
        let number: usize = before[start + 1..].parse().ok().filter(|n| *n > 0)?;
        let premise = self.doc.blocks.iter().filter(|b| b.kind.is_premise()).nth(number - 1)?;
        if premise.id == block {
            return None;
        }
        let style = b.inline.style_at(start + 1);
        if style.link.is_some() {
            return None;
        }
        Some((start..end, Inline::atom(&reference(premise.premise_label()?), style.marks)))
    }

    /// Blocks that are to be put in, with labels no premise has here. Their references to each other go with them; one to
    /// a premise that is not among them stays as it is, so that a sentence moved within the essay keeps its meaning.
    pub(super) fn with_free_premises(&self, mut new: Fragment) -> Fragment {
        // Cutting the words of one leaves it empty: they are to be that premise again where they are put.
        let here = self.doc.blocks.iter().filter(|b| !b.inline.is_blank());
        let here: HashSet<&str> = here.filter_map(Block::premise_label).collect();
        let mut names: HashMap<String, String> = HashMap::new();
        let mut used = self.premise_labels();
        for (kind, ..) in &mut new {
            if let BlockKind::Premise(label) = kind
                && (here.contains(&**label) || names.contains_key(&**label))
            {
                let fresh = fresh_label(&mut used);
                names.entry(label.to_string()).or_insert_with(|| fresh.clone());
                *label = fresh.into();
            } else if let BlockKind::Premise(label) = kind {
                names.insert(label.to_string(), label.to_string());
            }
        }
        if names.iter().all(|(old, new)| old == new) {
            return new;
        }
        for (kind, _, inline) in &mut new {
            if *kind == BlockKind::Raw || references_in(inline).next().is_none() {
                continue;
            }
            let mut out = Inline::default();
            for (r, style) in inline.spans() {
                let label = style.atom.as_deref().and_then(reference_label).and_then(|l| names.get(l));
                let style = match label {
                    Some(label) => Style { atom: Some(Arc::from(reference(label))), ..style.clone() },
                    None => style.clone(),
                };
                out.push(&inline.text[r], style);
            }
            *inline = out;
        }
        new
    }

    /// After the steps of one change: of two premises with the same label, as the halves of one that was split, the
    /// second gets another, or else the one with nothing in it.
    pub(super) fn tend_premises(&mut self, steps: &mut Vec<Step>) {
        let comes = |s: &Step| matches!(s, Step::Blocks { inserted, .. } if inserted.iter().any(|b| b.kind.is_premise()));
        if !steps.iter().any(comes) {
            return;
        }
        let mut seen: HashMap<String, usize> = HashMap::new();
        let mut twice = Vec::new();
        for (ix, b) in self.doc.blocks.iter().enumerate() {
            let Some(label) = b.premise_label() else { continue };
            match seen.get(label) {
                Some(first) if self.doc.blocks[*first].inline.is_blank() && !b.inline.is_blank() => {
                    twice.push(*first);
                    seen.insert(label.to_owned(), ix);
                }
                Some(_) => twice.push(ix),
                None => drop(seen.insert(label.to_owned(), ix)),
            }
        }
        for ix in twice {
            let kind = self.new_premise();
            self.update_block(steps, ix, |b| b.kind = kind);
        }
    }

    /// The selection as other programs get it: plain words, with the numbers of premises and references.
    pub fn selected_plain(&self) -> String {
        let numbers = self.doc.premise_numbers();
        let mut out = String::new();
        for (k, (id, r)) in self.selected_ranges().into_iter().enumerate() {
            let Some(b) = self.doc.block(id) else { continue };
            if k > 0 {
                out.push('\n');
            }
            if let Some(n) = b.premise_label().and_then(|l| numbers.get(l)).filter(|_| r.start == 0 && r.end == b.inline.len()) {
                out.push_str(&format!("({n}) "));
            }
            out.push_str(&self.doc.with_numbers(&b.inline.slice(r)).replace(crate::inline::ATOM_CHAR, ""));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::Selection;
    use crate::markdown;

    const MD: &str = "# On Socrates\n\n(@mortal) All men are mortal.\n\n(@man) Socrates is a man.\n\nFrom (@mortal) and (@man) it follows.\n";

    fn editor(md: &str) -> Editor {
        let mut ed = Editor::from_markdown(md);
        ed.check_invariants = true;
        ed
    }

    impl Editor {
        fn caret(&mut self, ix: usize, offset: usize) {
            let block = self.doc.blocks[ix].id;
            self.set_selection(Selection::caret(Position { block, offset }));
        }

        fn to_end_of(&mut self, ix: usize) {
            self.caret(ix, self.doc.blocks[ix].inline.len());
        }

        /// As it reads, with numbers. What is saved has to open as it is.
        fn reads(&self) -> Vec<String> {
            let md = self.to_markdown();
            markdown::verify(&self.doc, &md).expect("reopens as it is");
            let again = editor(&md);
            assert_eq!(self.lines(), again.lines(), "{md}");
            self.lines()
        }

        fn lines(&self) -> Vec<String> {
            let numbers = self.doc.premise_numbers();
            let line = |b: &Block| {
                let n = b.premise_label().map(|l| format!("({}) ", numbers[l])).unwrap_or_default();
                n + &self.doc.with_numbers(&b.inline)
            };
            self.doc.blocks.iter().filter(|b| b.kind != BlockKind::Title).map(line).collect()
        }

        fn types(&mut self, text: &str) {
            for c in text.chars() {
                self.type_text(&c.to_string(), Instant::now());
            }
        }
    }

    #[test]
    fn a_file_opens_with_numbers_and_is_left_as_it_was() {
        let ed = editor(MD);
        assert_eq!(ed.reads(), ["(1) All men are mortal.", "(2) Socrates is a man.", "From (1) and (2) it follows."]);
        assert_eq!(ed.to_markdown(), MD);
        // What only looks like one stays text.
        for text in ["Write to us (@nobody) today.", "(@nobody)so it goes", "In `(@man)` code", "(@) and (@-x)", "\\(@man) is no premise."] {
            let ed = editor(text);
            assert!(ed.doc.blocks.iter().all(|b| !b.kind.is_premise() && references_in(&b.inline).next().is_none()), "{text}");
            ed.reads();
        }
    }

    #[test]
    fn enter_begins_the_next_one_and_the_numbers_follow() {
        let mut ed = editor(MD);
        ed.to_end_of(1);
        ed.split_block(Instant::now());
        ed.types("Men are animals.");
        assert_eq!(
            ed.reads(),
            ["(1) All men are mortal.", "(2) Men are animals.", "(3) Socrates is a man.", "From (1) and (3) it follows."]
        );
        // Enter at the beginning puts one before it, and it keeps what refers to it.
        ed.caret(1, 0);
        ed.split_block(Instant::now());
        assert_eq!(ed.reads()[..2], ["(1) ", "(2) All men are mortal."]);
        assert_eq!(ed.reads()[4], "From (2) and (4) it follows.");
        // Enter in an empty one ends the premises there.
        ed.caret(1, 0);
        ed.split_block(Instant::now());
        assert_eq!(ed.doc.blocks[1].kind, BlockKind::Paragraph);
        while ed.undo() {}
        assert_eq!(ed.to_markdown(), MD);
    }

    #[test]
    fn a_number_typed_in_brackets_refers() {
        let mut ed = editor(MD);
        ed.to_end_of(3);
        ed.types(" So (2) holds, but (7) does not.");
        assert_eq!(references_in(&ed.doc.blocks[3].inline).count(), 3);
        assert_eq!(ed.reads()[2], "From (1) and (2) it follows. So (2) holds, but (7) does not.");
        // Backspace right after it gives back what was typed.
        ed.types(" (1)");
        ed.delete_backward(Instant::now());
        assert!(ed.doc.blocks[3].text().ends_with(" (1)"));
        // At the start of a paragraph it is no premise when it is read again.
        ed.split_block(Instant::now());
        ed.types("(1) is plain.");
        assert_eq!(ed.reads()[3], "(1) is plain.");
        assert_eq!(ed.doc.blocks[4].kind, BlockKind::Paragraph);
    }

    #[test]
    fn a_reference_outlives_its_premise() {
        let mut ed = editor("");
        ed.types("All is one.");
        assert!(ed.toggle_premise(Instant::now()));
        ed.split_block(Instant::now());
        ed.split_block(Instant::now());
        ed.types("By (1) we go.");
        assert_eq!(ed.reads(), ["(1) All is one.", "By (1) we go."]);
        ed.caret(0, 0);
        ed.delete_backward(Instant::now());
        assert_eq!(ed.reads(), ["All is one.", "By (?) we go."]);
        ed.undo();
        assert_eq!(ed.reads(), ["(1) All is one.", "By (1) we go."]);
    }

    #[test]
    fn premises_are_moved_and_copied() {
        let mut ed = editor(MD);
        let whole = |ed: &Editor, a: usize, b: usize| Selection {
            anchor: Position { block: ed.doc.blocks[a].id, offset: 0 },
            head: Position { block: ed.doc.blocks[b].id, offset: ed.doc.blocks[b].inline.len() },
        };
        ed.set_selection(whole(&ed, 1, 3));
        assert_eq!(ed.selected_plain(), "(1) All men are mortal.\n(2) Socrates is a man.\nFrom (1) and (2) it follows.");
        let md = ed.selection_markdown();
        // A copy beside the original refers to its own premises.
        ed.to_end_of(3);
        ed.paste_markdown(&md, Instant::now());
        assert_eq!(
            ed.reads()[2..],
            ["From (1) and (2) it follows.", "(3) All men are mortal.", "(4) Socrates is a man.", "From (3) and (4) it follows."]
        );
        ed.undo();
        // One that is cut and put elsewhere is still the one that is meant.
        ed.set_selection(whole(&ed, 1, 1));
        let md = ed.selection_markdown();
        ed.delete_selection_now(Instant::now());
        ed.to_end_of(2);
        ed.paste_markdown(&md, Instant::now());
        // What is left of the old one is an empty one.
        assert_eq!(ed.reads(), ["(1) ", "(2) Socrates is a man.", "(3) All men are mortal.", "From (3) and (2) it follows."]);
        // Words out of one are only words.
        let mut ed = editor(MD);
        let block = ed.doc.blocks[1].id;
        ed.set_selection(Selection { anchor: Position { block, offset: 4 }, head: Position { block, offset: 7 } });
        assert_eq!(ed.selection_markdown().trim(), "men");
    }

    #[test]
    fn paragraphs_become_premises_and_back() {
        let mut ed = editor("1. one\n2. two\n\n> three\n\n[^n]: A note.\n\nWith a mark[^n].\n");
        ed.select_all();
        ed.toggle_premise(Instant::now());
        assert_eq!(ed.reads()[..3], ["(1) one", "(2) two", "(3) three"]);
        assert!(ed.doc.blocks.iter().any(|b| b.kind.is_note()));
        ed.toggle_premise(Instant::now());
        assert!(ed.doc.blocks.iter().all(|b| !b.kind.is_premise()));
        // A list takes them back too.
        ed.undo();
        ed.caret(0, 0);
        ed.toggle_list(crate::edit::ListChoice::Checklist, Instant::now());
        assert!(ed.to_markdown().starts_with("- [ ] one"), "{}", ed.to_markdown());
        ed.reads();
    }
}
