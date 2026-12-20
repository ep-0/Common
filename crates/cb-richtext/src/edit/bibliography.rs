//! The bibliography at the end of the text: a heading and one paragraph for each work. What a person wrote under the
//! heading stays; only entries the app made are replaced.

use std::time::Instant;

use super::sections::level_of;
use super::{EditIntent, Editor, Position};
use crate::{Block, BlockKind, Inline};

/// The heading it is found by.
pub const BIBLIOGRAPHY: &str = "Bibliography";

/// One work: its entry, and the words that tell the work in an entry a person wrote.
#[derive(Clone, Debug)]
pub struct Work {
    pub entry: Inline,
    pub known_by: Vec<String>,
}

/// What the order of entries goes by: the words, without quotation marks and the like in front.
fn order(text: &str) -> String {
    text.trim_start_matches(|c: char| !c.is_alphanumeric()).to_lowercase()
}

impl Editor {
    /// The heading of the bibliography, if the text has one.
    pub fn bibliography(&self) -> Option<Position> {
        self.bibliography_ix().map(|ix| {
            let b = &self.doc.blocks[ix];
            Position { block: b.id, offset: b.inline.len() }
        })
    }

    pub(super) fn bibliography_ix(&self) -> Option<usize> {
        let heading = |b: &Block| {
            level_of(b).is_some()
                && b.text().trim().trim_end_matches(':').eq_ignore_ascii_case(BIBLIOGRAPHY)
        };
        self.doc.blocks[..self.doc.notes_start()].iter().rposition(heading)
    }

    /// Puts `works` under a heading after the text, or brings the bibliography that is there up to date: entries in
    /// `written`, which the app made before, give way to `works`, and a work a person made an entry for is not added to
    /// it. False when nothing had to change. One undo step.
    pub fn set_bibliography(&mut self, works: Vec<Work>, written: &[String], now: Instant) -> bool {
        let notes = self.doc.notes_start();
        let found = self.bibliography_ix();
        if found.is_none() && works.is_empty() {
            return false;
        }
        let entry = |ed: &mut Self, w: Work| ed.doc.new_block(BlockKind::Paragraph, Vec::new(), w.entry);
        let Some(heading) = found else {
            let level = self.doc.blocks.iter().filter_map(level_of).min().unwrap_or(1);
            let mut new = vec![self.doc.new_block(BlockKind::Heading(level), Vec::new(), Inline::plain(BIBLIOGRAPHY))];
            new.extend(works.into_iter().map(|w| entry(self, w)).collect::<Vec<_>>());
            // Empty lines at the end stay there: the caret may be in one.
            let empty = |b: &&Block| b.kind == BlockKind::Paragraph && b.path.is_empty() && b.inline.is_blank();
            let at = notes - self.doc.blocks[..notes].iter().rev().take_while(empty).count();
            self.replace_section(at, 0, new, now);
            return true;
        };
        let start = heading + 1;
        let level = level_of(&self.doc.blocks[heading]).unwrap_or(1);
        let next = self.doc.blocks[start..notes].iter().position(|b| level_of(b).is_some_and(|l| l <= level));
        let end = next.map_or(notes, |n| start + n);

        let made = |b: &Block| b.kind == BlockKind::Paragraph && b.path.is_empty() && written.iter().any(|w| w == b.text());
        let section = self.doc.blocks[start..end].to_vec();
        let first_made = section.iter().position(made).unwrap_or(0);
        let mut own: Vec<(usize, Block)> = section.iter().cloned().enumerate().filter(|(_, b)| !made(b)).collect();
        let there = |w: &Work| {
            own.iter().any(|(_, b)| {
                let text = b.text().to_lowercase();
                !w.known_by.is_empty() && w.known_by.iter().all(|k| text.contains(&k.to_lowercase()))
            })
        };
        let works: Vec<Work> = works.into_iter().filter(|w| !there(w)).collect();

        // What stood before the first entry stays before it; entries a person wrote are in order with the others.
        let rest = own.split_off(own.iter().take_while(|(ix, _)| *ix < first_made).count());
        let mut new: Vec<Block> = own.into_iter().map(|(_, b)| b).collect();
        let mut rest = rest.into_iter().map(|(_, b)| b).peekable();
        for w in works {
            let place = order(&w.entry.text);
            while let Some(b) = rest.next_if(|b| !b.inline.is_blank() && order(b.text()) <= place) {
                new.push(b);
            }
            // An entry that is there already is the same block, with the caret in it and as it was written.
            let same = section.iter().find(|b| made(b) && b.text() == w.entry.text);
            let b = match same {
                Some(b) => b.clone(),
                None => entry(self, w),
            };
            new.push(b);
        }
        new.extend(rest);
        if new.iter().map(|b| b.id).eq(section.iter().map(|b| b.id)) {
            return false;
        }
        self.replace_section(start, end - start, new, now);
        true
    }

    fn replace_section(&mut self, at: usize, count: usize, new: Vec<Block>, now: Instant) {
        let (anchor, head) = (self.anchor_at(self.sel.anchor), self.anchor_at(self.sel.head));
        self.history.barrier();
        self.run(EditIntent::Other, now, |ed, steps| {
            ed.replace_blocks(steps, at, count, new, vec![]);
            ed.sel.anchor = ed.resolve_anchor(anchor);
            ed.sel.head = ed.resolve_anchor(head);
        });
        self.history.barrier();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn work(text: &str, known_by: &[&str]) -> Work {
        let (_, _, entry) = crate::markdown::parse_fragment(text).remove(0);
        Work { entry, known_by: known_by.iter().map(|w| (*w).to_owned()).collect() }
    }

    #[test]
    fn a_bibliography_is_brought_up_to_date_and_nothing_else_changes() {
        let src = "# On time\n\nShort[^1].\n\n## Why\n\nBecause.\n\n[^1]: Seneca.\n";
        let mut ed = Editor::from_markdown(src);
        ed.check_invariants = true;
        let seneca = || work("Seneca. *Moral Letters*.", &["Seneca", "Moral Letters"]);
        let kant = || work("Kant, Immanuel. *Critique*.", &["Kant", "Critique"]);
        let hume = || work("Hume, David. *Treatise*.", &["Hume", "Treatise"]);
        assert!(ed.set_bibliography(vec![seneca()], &[], Instant::now()));
        let once = "# On time\n\nShort[^1].\n\n## Why\n\nBecause.\n\n## Bibliography\n\nSeneca. *Moral Letters*.\n\n[^1]: Seneca.\n";
        assert_eq!(ed.to_markdown(), once);
        let written = vec![seneca().entry.text, kant().entry.text];
        assert!(!ed.set_bibliography(vec![seneca()], &written, Instant::now()), "it is up to date");
        ed.undo();
        assert_eq!(ed.to_markdown(), src);

        // Their own words, and their own entry for a work, stay. What is no longer cited goes.
        let mine = "Text.\n\n# Bibliography\n\nAll translations are mine.\n\nKant, Immanuel. *Critique*.\n\nAnscombe. *Intention*.\n\nHume, D. *A Treatise of Human Nature*. Oxford, 1978.\n\nSeneca. *Moral Letters*.\n\n# After\n\nEnd.\n";
        let mut ed = Editor::from_markdown(mine);
        ed.check_invariants = true;
        assert!(ed.set_bibliography(vec![hume(), seneca()], &written, Instant::now()));
        assert_eq!(
            ed.to_markdown(),
            "Text.\n\n# Bibliography\n\nAll translations are mine.\n\nAnscombe. *Intention*.\n\nHume, D. *A Treatise of Human Nature*. Oxford, 1978.\n\nSeneca. *Moral Letters*.\n\n# After\n\nEnd.\n"
        );
        ed.undo();
        assert_eq!(ed.to_markdown(), mine);
    }
}
