//! The outline: headings with what stands under them, and moving a section to another place. A move only changes the
//! order of blocks, so each of them is written as it was.

use std::ops::Range;
use std::time::Instant;

use super::{EditIntent, Editor};
use crate::{Block, BlockId, BlockKind, markdown};

/// A heading of the text. One inside a list or a quotation is none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub heading: BlockId,
    /// 0 is the title.
    pub level: u8,
    pub text: String,
    /// The title and the bibliography stay where they are, and so does a section with the bibliography in it.
    pub movable: bool,
}

/// The level of a section's heading. The title of the essay is none.
pub(super) fn level_of(b: &Block) -> Option<u8> {
    match b.kind {
        BlockKind::Heading(level) if b.path.is_empty() => Some(level),
        _ => None,
    }
}

fn is_title(b: &Block) -> bool {
    b.kind == BlockKind::Title
}

/// What belongs to the whole text and not to its last section: footnotes, and the addresses of links.
fn is_definition(b: &Block) -> bool {
    b.note_label().is_some() || (b.kind == BlockKind::Raw && b.path.is_empty() && b.text().starts_with('['))
}

impl Editor {
    /// The headings in the order of the text.
    pub fn sections(&self) -> Vec<Section> {
        let bibliography = self.bibliography_ix();
        let blocks = self.doc.blocks.iter().enumerate();
        blocks
            .filter_map(|(ix, b)| {
                let level = level_of(b).or(is_title(b).then_some(0))?;
                let movable = level > 0 && !bibliography.is_some_and(|bib| self.section_range(ix).contains(&bib));
                let text = b.text().replace(crate::inline::ATOM_CHAR, "").trim().to_owned();
                Some(Section { heading: b.id, level, text, movable })
            })
            .collect()
    }

    /// The heading the caret is under. None before the first one and in a footnote.
    pub fn section_at_caret(&self) -> Option<BlockId> {
        let ix = self.ix(self.sel.head.block);
        if self.doc.blocks[ix].note_label().is_some() {
            return None;
        }
        self.doc.blocks[..=ix].iter().rev().find(|b| level_of(b).is_some() || is_title(b)).map(|b| b.id)
    }

    /// Where the last section ends.
    fn sections_end(&self) -> usize {
        let blocks = &self.doc.blocks;
        let blank = |b: &Block| b.kind == BlockKind::Paragraph && b.path.is_empty() && b.inline.is_blank();
        let start = blocks.len() - blocks.iter().rev().take_while(|b| is_definition(b) || blank(b)).count();
        // Empty lines before the footnotes are where someone writes; they go with their section.
        start + blocks[start..].iter().take_while(|b| blank(b)).count()
    }

    /// A heading with all that is under it: up to the next heading of its level or a higher one.
    fn section_range(&self, ix: usize) -> Range<usize> {
        let end = self.sections_end().max(ix + 1);
        let level = level_of(&self.doc.blocks[ix]).unwrap_or(0);
        let next = self.doc.blocks[ix + 1..end].iter().position(|b| level_of(b).is_some_and(|l| l <= level));
        ix..next.map_or(end, |n| ix + 1 + n)
    }

    /// The section under `heading`, and the places it can be at, as the index of the block it would stand before. Before
    /// a deeper heading it would take over what belongs to another section, and nothing goes past the bibliography.
    fn landings(&self, heading: BlockId) -> Option<(Range<usize>, Vec<usize>)> {
        let ix = self.doc.index_of(heading)?;
        let level = level_of(&self.doc.blocks[ix])?;
        let section = self.section_range(ix);
        let bibliography = self.bibliography_ix();
        if bibliography.is_some_and(|b| section.contains(&b)) {
            return None;
        }
        let end = self.sections_end();
        let (lo, hi) = match bibliography {
            Some(b) if ix < b => (0, b),
            Some(b) => (b + 1, end),
            None => (0, end),
        };
        let before = |at: &usize| *at == end || level_of(&self.doc.blocks[*at]).is_some_and(|l| l <= level);
        Some((section, (lo..=hi).filter(before).collect()))
    }

    /// The headings the section under `heading` can be put before, in the order of the text; `None` is the end of it.
    /// Where it is now is among them.
    pub fn places_for(&self, heading: BlockId) -> Vec<Option<BlockId>> {
        let end = self.sections_end();
        let Some((_, at)) = self.landings(heading) else { return Vec::new() };
        at.into_iter().map(|ix| (ix < end).then(|| self.doc.blocks[ix].id)).collect()
    }

    /// Puts the section under `heading` before another heading, or at the end. One undo step. False when it is there
    /// already or cannot go there.
    pub fn move_section(&mut self, heading: BlockId, before: Option<BlockId>, now: Instant) -> bool {
        let to = match before {
            Some(id) => self.doc.index_of(id),
            None => Some(self.sections_end()),
        };
        match (to, self.landings(heading)) {
            (Some(to), Some((section, at))) if at.contains(&to) => self.put_section(section, to, now),
            _ => false,
        }
    }

    /// Moves the section under `heading` past the one before or after it.
    pub fn shift_section(&mut self, heading: BlockId, down: bool, now: Instant) -> bool {
        let Some((section, at)) = self.landings(heading) else { return false };
        let to = if down {
            at.into_iter().find(|to| *to > section.end)
        } else {
            at.into_iter().rev().find(|to| *to < section.start)
        };
        to.is_some_and(|to| self.put_section(section, to, now))
    }

    fn put_section(&mut self, section: Range<usize>, to: usize, now: Instant) -> bool {
        let (range, by) = if to < section.start {
            (to..section.end, section.start - to)
        } else if to > section.end {
            (section.start..to, section.len())
        } else {
            return false;
        };
        let mut blocks = self.doc.blocks[range.clone()].to_vec();
        blocks.rotate_left(by);
        // A file may end in something that was never closed, such as code; what is put after it would become part of it.
        let reads_back = |doc: &crate::Document| markdown::verify(doc, &markdown::serialize(doc)).is_ok();
        let mut moved = self.doc.clone();
        moved.blocks[range.clone()].clone_from_slice(&blocks);
        if !reads_back(&moved) && reads_back(&self.doc) {
            return false;
        }
        self.history.barrier();
        self.run(EditIntent::Other, now, |ed, steps| ed.replace_blocks(steps, range.start, range.len(), blocks, vec![]));
        self.history.barrier();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Position, Selection};

    /// Lists, quotations, code, tables, footnotes, link addresses, lines with and without blank lines around them.
    const TEXTS: &[&str] = &[
        "# On time\n\nBefore.\n\n## One\n\nText[^a] one.\n\n- a\n- b\n\n  more of b\n  - c\n\n## Two\n### Deeper\nNo blank lines.\n\n> Quoted\n> in two lines[^b].\n\n#### Deepest\n\n```rust\n## not a heading\n\nfn x() {}\n```\n\n\n\n### Deeper still\n\n1. one\n2. two\n\n## Three\n\nEnd[^1].\n\n[^a]: First.\n[^b]: Second,\n    in two lines.\n\n[^1]: Third.\n",
        "# One\n\n> # In a quotation\n>\n> text\n\n# Two\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\nSee [the docs][d].\n\n# Three\n\n- [ ] do\n- [x] done\n\n* * *\n\n# Four\n\n[d]: https://docs.example",
        "\n\n## A\n\n- tight\n- list\n\n## B\n\n- loose\n\n- list\n\n### C\n\nSetext\n======\n\nText\n\n## D\n\n<div>raw</div>\n\n\n",
        "## A\r\n\r\nOne.\r\n\r\n### B\r\n\r\n## C\r\n\r\nTwo.",
        "Text.\n\n## A\n\na[^1]\n\n### A1\n\n## B\n\nb\n\n## Bibliography\n\nKant.\n\n### Primary\n\nHume.\n\n### Secondary\n\nX.\n\n## After\n\nz\n\n## Last\n\n[^1]: Note.\n",
    ];

    fn blocks_of(ed: &Editor) -> Vec<BlockId> {
        ed.doc.blocks.iter().map(|b| b.id).collect()
    }

    fn checked(ed: &Editor) -> String {
        let md = ed.to_markdown();
        markdown::verify(&ed.doc, &md).expect("reopens as it is");
        md
    }

    /// Every line with something in it, in no order: what a move must not change.
    fn lines(md: &str) -> Vec<&str> {
        let mut lines: Vec<&str> = md.lines().filter(|l| !l.trim().is_empty()).collect();
        lines.sort_unstable();
        lines
    }

    /// Moves every section to every place and back, and gives back how often that was.
    fn there_and_back(open: impl Fn() -> Editor) -> usize {
        let mut moves = 0;
        let ed = open();
        for s in ed.sections() {
            for place in ed.places_for(s.heading) {
                let mut ed = open();
                ed.check_invariants = true;
                let (before, order) = (checked(&ed), blocks_of(&ed));
                let (range, _) = ed.landings(s.heading).expect("it has places");
                let home = (range.end < ed.sections_end()).then(|| ed.doc.blocks[range.end].id);
                let steps = ed.history.len();
                if !ed.move_section(s.heading, place, Instant::now()) {
                    assert!(place == Some(s.heading) || place == home, "{} stays only where it is", s.text);
                    assert_eq!(ed.to_markdown(), before);
                    continue;
                }
                moves += 1;
                let after = checked(&ed);
                assert_ne!(after, before);
                assert_eq!(lines(&after), lines(&before));
                assert_eq!(ed.history.len(), steps + 1, "one undo step");
                assert!(ed.move_section(s.heading, home, Instant::now()), "{} goes back", s.text);
                assert_eq!(ed.to_markdown(), before);
                assert_eq!(blocks_of(&ed), order);
                ed.undo();
                assert_eq!(ed.to_markdown(), after);
                ed.undo();
                assert_eq!(ed.to_markdown(), before);
            }
            for down in [false, true] {
                let mut ed = open();
                let before = ed.to_markdown();
                if ed.shift_section(s.heading, down, Instant::now()) {
                    checked(&ed);
                    assert!(ed.shift_section(s.heading, !down, Instant::now()));
                }
                assert_eq!(ed.to_markdown(), before);
            }
        }
        moves
    }

    #[test]
    fn a_section_goes_anywhere_and_back_without_changing_the_text() {
        for src in TEXTS {
            assert!(there_and_back(|| Editor::from_markdown(src)) >= 4, "{src}");
            // The same with changed blocks and empty paragraphs between them, as while writing.
            let written = || {
                let mut ed = Editor::from_markdown(src);
                for ix in [ed.doc.blocks.len() / 2, 1] {
                    let b = &ed.doc.blocks[ix];
                    if b.kind.is_textual() && !b.kind.is_note() {
                        let end = Position { block: b.id, offset: b.inline.len() };
                        ed.set_selection(Selection::caret(end));
                        ed.split_block(Instant::now());
                        ed.split_block(Instant::now());
                        ed.insert_text("New *words*", Instant::now());
                        ed.split_block(Instant::now());
                    }
                }
                ed
            };
            there_and_back(written);
        }
    }

    #[test]
    fn sections_take_what_is_under_them_and_nothing_else() {
        let mut ed = Editor::from_markdown(TEXTS[4]);
        let sections = ed.sections();
        let id = |text: &str| sections.iter().find(|s| s.text == text).expect("a section").heading;
        let fixed: Vec<_> = sections.iter().filter(|s| !s.movable).map(|s| s.text.as_str()).collect();
        assert_eq!(fixed, ["Bibliography"]);
        // The caret goes with the words it is in.
        ed.set_selection(Selection::caret(Position { block: id("A1"), offset: 1 }));
        assert_eq!(ed.section_at_caret(), Some(id("A1")));
        assert!(ed.shift_section(id("A"), true, Instant::now()));
        assert_eq!(ed.selection().head, Position { block: id("A1"), offset: 1 });
        let md = checked(&ed);
        assert!(md.starts_with("Text.\n\n## B\n\nb\n\n## A\n\na[^1]\n\n### A1\n\n## Bibliography\n\nKant."), "{md}");
        assert!(md.ends_with("## Last\n\n[^1]: Note.\n"), "{md}");
        // Nothing goes past the bibliography, from either side.
        assert!(!ed.shift_section(id("A"), true, Instant::now()));
        assert!(!ed.shift_section(id("After"), false, Instant::now()));
        assert!(!ed.move_section(id("Last"), Some(id("B")), Instant::now()));
        assert!(!ed.move_section(id("Bibliography"), None, Instant::now()));
        // A deeper heading can go under another one, but a higher one does not cut a section in two.
        assert!(!ed.move_section(id("B"), Some(id("A1")), Instant::now()));
        assert!(ed.move_section(id("A1"), Some(id("A")), Instant::now()));
        assert!(checked(&ed).contains("## B\n\nb\n\n### A1\n\n## A\n\na[^1]\n\n## Bibliography"));

        // Text before the first heading, and the title, stay first.
        let mut ed = Editor::from_markdown("# T\n\nBefore.\n\n## A\n\n## B\n");
        let (a, b) = (ed.sections()[1].heading, ed.sections()[2].heading);
        assert!(!ed.sections()[0].movable);
        assert!(ed.move_section(b, Some(a), Instant::now()) && !ed.shift_section(b, false, Instant::now()));
        assert_eq!(checked(&ed), "# T\n\nBefore.\n\n## B\n\n## A\n");
    }

    #[test]
    fn footnotes_follow_the_order_of_their_marks() {
        let mut ed = Editor::from_markdown("## A\n\na[^x]\n\n## B\n\nb[^y]\n\n[^x]: X.\n\n[^y]: Y.\n");
        let b = ed.sections()[1].heading;
        assert!(ed.shift_section(b, false, Instant::now()));
        assert_eq!(checked(&ed), "## B\n\nb[^y]\n\n## A\n\na[^x]\n\n[^y]: Y.\n\n[^x]: X.\n");
        assert!(ed.undo());
        assert_eq!(ed.to_markdown(), "## A\n\na[^x]\n\n## B\n\nb[^y]\n\n[^x]: X.\n\n[^y]: Y.\n");
    }

    #[test]
    fn code_that_was_never_closed_swallows_nothing() {
        let src = "## A\n\na\n\n## B\n\n```\ncode\n";
        let mut ed = Editor::from_markdown(src);
        let a = ed.sections()[0].heading;
        if ed.shift_section(a, true, Instant::now()) {
            checked(&ed);
        } else {
            assert_eq!(ed.to_markdown(), src);
        }
    }
}
