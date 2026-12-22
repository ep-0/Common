//! Writing footnotes. A mark and its note come and go together, in one undo step, and the notes at the end stand in the
//! order of their marks, whatever is cut, pasted or moved.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use super::{EditIntent, Editor, Position, Selection, Step};
use crate::notes::{free_label, join_labels, mark_label, marks_in, note_key};
use crate::{Block, BlockId, BlockKind, Container, Inline, Marks, Style, markdown};

/// Blocks to put in the text: what each is, what it is in, and what it says.
pub type Fragment = Vec<(BlockKind, Vec<Container>, Inline)>;

fn mark(label: &str) -> Inline {
    Inline::atom(&format!("[^{label}]"), Marks::NONE)
}

/// `inline` with its marks as `f` has them: another label, or none to leave the mark out.
fn with_marks(inline: &Inline, f: impl Fn(&str) -> Option<String>) -> Inline {
    let mut out = Inline::default();
    for (r, style) in inline.spans() {
        match style.atom.as_deref().and_then(mark_label) {
            Some(label) => {
                if let Some(label) = f(label) {
                    out.push(&inline.text[r], Style { atom: Some(Arc::from(format!("[^{label}]"))), ..style.clone() });
                }
            }
            None => out.push(&inline.text[r], style.clone()),
        }
    }
    out
}

pub(super) fn without_marks(inline: &Inline) -> Inline {
    with_marks(inline, |_| None)
}

/// A fragment as the text of a note, which is one paragraph without notes of its own.
fn in_one_paragraph(new: Fragment) -> Inline {
    let mut out = Inline::default();
    for (kind, _, inline) in new {
        if !out.is_empty() && !inline.is_empty() {
            out.push(if kind.is_note() { " " } else { "\n" }, Style::plain());
        }
        let plain = kind.is_code() || kind == BlockKind::Raw;
        out.append(&if plain { Inline::plain(&inline.source_text()) } else { without_marks(&inline) });
    }
    out
}

impl Editor {
    /// Where the first mark of a footnote ends.
    pub fn mark_of(&self, key: &str) -> Option<Position> {
        self.doc.blocks.iter().find_map(|b| {
            let (r, _) = marks_in(&b.inline).find(|(_, k)| k == key)?;
            Some(Position { block: b.id, offset: r.end })
        })
    }

    /// Where the text of a footnote ends.
    pub fn note_of(&self, key: &str) -> Option<Position> {
        let note = self.doc.blocks.iter().find(|b| b.note_label().is_some_and(|l| note_key(l) == key))?;
        Some(Position { block: note.id, offset: if note.kind.is_atomic() { 0 } else { note.inline.len() } })
    }

    /// The footnote the caret is in the text of.
    pub fn note_at_caret(&self) -> Option<String> {
        match &self.doc.blocks[self.ix(self.sel.head.block)].kind {
            BlockKind::Note(label) => Some(note_key(label)),
            _ => None,
        }
    }

    /// The footnote the caret is on, for a quotation and its note: the note the caret is in the text of, or else a mark
    /// in the caret's paragraph (the first that ends at or after the caret, else the last). Its label, the text of the
    /// paragraph that has its mark, and the text of the note.
    pub fn note_near_caret(&self) -> Option<(String, String, String)> {
        let here = &self.doc.blocks[self.ix(self.sel.head.block)];
        let label = match here.note_label() {
            Some(label) => label.to_owned(),
            None => {
                let marks: Vec<_> = here.inline.spans().filter_map(|(r, s)| Some((r, mark_label(s.atom.as_deref()?)?))).collect();
                let at = self.sel.head.offset;
                let (_, label) = marks.iter().find(|(r, _)| r.end >= at).or(marks.last())?;
                (*label).to_owned()
            }
        };
        let has_mark = |b: &&crate::Block| b.inline.spans().any(|(_, s)| s.atom.as_deref().and_then(mark_label) == Some(label.as_str()));
        let quoted = self.doc.blocks.iter().find(has_mark).map(|b| b.inline.text.to_string()).unwrap_or_default();
        let note = self.doc.blocks.iter().find(|b| b.note_label() == Some(label.as_str()));
        Some((label.clone(), quoted, note.map(|b| b.inline.text.to_string()).unwrap_or_default()))
    }

    /// The labels of the footnotes before `at`, in the order of the text.
    pub fn labels_before(&self, at: Position) -> Vec<String> {
        let at = self.resolve(at);
        let ix = self.ix(at.block);
        let marks = self.doc.blocks[..=ix].iter().enumerate().flat_map(|(i, b)| b.inline.spans().map(move |s| (i, s)));
        marks
            .filter(|(i, (r, _))| *i < ix || r.end <= at.offset)
            .filter_map(|(_, (_, s))| Some(mark_label(s.atom.as_deref()?)?.to_owned()))
            .collect()
    }

    fn labels(&self) -> HashSet<String> {
        let marks = self.doc.blocks.iter().flat_map(|b| marks_in(&b.inline)).map(|(_, key)| key);
        marks.chain(self.doc.blocks.iter().filter_map(|b| b.note_label().map(note_key))).collect()
    }

    /// Puts a mark after the selection and the caret in its new, empty note. False where no mark can stand: in a note, in
    /// code, and on what is kept as it was written.
    pub fn insert_footnote(&mut self, now: Instant) -> bool {
        let at = self.ordered().1;
        let kind = &self.doc.blocks[self.ix(at.block)].kind;
        if !kind.is_textual() || kind.is_note() {
            return false;
        }
        self.history.barrier();
        self.run(EditIntent::Other, now, |ed, steps| {
            let label = free_label(&mut ed.labels(), "");
            ed.text_step(steps, at.block, at.offset..at.offset, mark(&label));
            let note = ed.add_note(steps, &label, Inline::default());
            ed.sel = Selection::caret(Position { block: note, offset: 0 });
        });
        self.history.barrier();
        true
    }

    /// Inserts blocks, with their footnotes, at `at`, which may be stale. One undo step.
    pub fn insert_fragment_at(&mut self, at: Position, new: Fragment, now: Instant) -> Position {
        let at = self.resolve(at);
        self.history.barrier();
        self.sel = Selection::caret(at);
        self.run(EditIntent::Other, now, |ed, steps| ed.insert_fragment_in(steps, at, new));
        self.history.barrier();
        self.sel.head
    }

    /// Inserts the words of a paragraph at `at`, which may be stale, with these spaces around them. One undo step.
    pub fn insert_words_at(&mut self, at: Position, words: &Inline, lead: &str, trail: &str, now: Instant) -> Position {
        let at = self.resolve(at);
        self.history.barrier();
        self.sel = Selection::caret(at);
        let words = markdown::citations_to_atoms(words);
        self.run(EditIntent::Other, now, |ed, steps| ed.insert_words_in(steps, at, words, lead, trail));
        self.history.barrier();
        self.sel.head
    }

    /// The same inside an open transaction. The times of the paragraph come with it if it begins the one at `at`: words
    /// put into others are only words.
    fn insert_words_in(&mut self, steps: &mut Vec<Step>, at: Position, mut words: Inline, lead: &str, trail: &str) {
        let end = words.len();
        words.replace(end..end, &Inline::plain(trail));
        let here = &self.doc.blocks[self.ix(at.block)];
        if here.kind.is_atomic() {
            // They begin a paragraph after it.
            return self.insert_inline_in(steps, at, words);
        }
        let begins = here.kind.takes_times() && !crate::times::has_words(&here.inline.text[..at.offset]);
        let times = crate::times::lift(&mut words);
        words.replace(0..0, &Inline::plain(lead));
        self.insert_inline_in(steps, at, words);
        if begins && !times.is_empty() {
            let own = &self.doc.blocks[self.ix(at.block)].times;
            let all = crate::times::joined(&times, own);
            self.times_step(steps, at.block, all);
        }
    }

    /// Inserts blocks with their footnotes inside an open transaction. A single plain paragraph joins the text around it.
    /// A note whose label is taken gets another one, and all of them go to the end.
    pub(super) fn insert_fragment_in(&mut self, steps: &mut Vec<Step>, at: Position, new: Fragment) {
        let mut new = self.with_free_premises(new);
        if let BlockKind::Note(label) = self.doc.blocks[self.ix(at.block)].kind.clone() {
            // No time stands beside a note.
            new.iter_mut().filter(|(kind, ..)| kind.takes_times()).for_each(|(.., inline)| drop(crate::times::lift(inline)));
            let cites = new.iter().filter_map(|(kind, ..)| match kind {
                BlockKind::Note(l) => Some(l.to_string()),
                _ => None,
            });
            let cites = cites.fold(label.to_string(), |a, b| join_labels(&a, &b));
            let mut text = in_one_paragraph(new);
            let before = self.doc.blocks[self.ix(at.block)].inline.text[..at.offset].chars().next_back();
            if !cites.is_empty() && before.is_some_and(char::is_alphanumeric) | matches!(before, Some('.' | ',' | ';' | ':')) {
                let mut spaced = Inline::plain(" ");
                spaced.append(&text);
                text = spaced;
            }
            self.insert_inline_in(steps, at, text);
            return self.relabel(steps, &label, &cites);
        }
        if self.doc.blocks[self.ix(at.block)].kind.is_code() {
            // Code has no footnotes: what is inserted is text.
            return self.insert_blocks_in(steps, at, new.into_iter().filter(|(kind, ..)| !kind.is_note()).collect());
        }
        let (mut body, notes) = self.with_free_labels(new);
        if body.is_empty() {
            // Notes nobody points to are text like any other.
            let text = |(note, inline)| (if note == BlockKind::Raw { note } else { BlockKind::Paragraph }, Vec::new(), inline);
            body = notes.into_iter().map(text).collect();
            return self.insert_blocks_in(steps, at, body);
        }
        if body.len() == 1 && body[0].0 == BlockKind::Paragraph && body[0].1.is_empty() {
            self.insert_words_in(steps, at, body.remove(0).2, "", "");
        } else {
            self.insert_blocks_in(steps, at, body);
        }
        for (note, inline) in notes {
            match note {
                BlockKind::Note(label) => drop(self.add_note(steps, &label, inline)),
                // In a list or a quotation it would not be a note.
                _ => {
                    let note = self.doc.new_block(note, Vec::new(), inline);
                    self.replace_blocks(steps, self.doc.notes_start(), 0, vec![note], vec![]);
                }
            }
        }
    }

    /// Takes the notes out of a fragment and gives them, and their marks, labels that are free here.
    fn with_free_labels(&self, new: Fragment) -> (Fragment, Vec<(BlockKind, Inline)>) {
        let defines = |kind: &BlockKind, inline: &Inline| match kind {
            BlockKind::Note(label) => Some(label.to_string()),
            BlockKind::Raw => {
                let rest = inline.text.strip_prefix("[^")?;
                Some(rest[..rest.find("]:")?].to_owned())
            }
            _ => None,
        };
        let here = self.labels();
        let mut used = here.clone();
        used.extend(new.iter().filter_map(|(kind, _, inline)| defines(kind, inline)).map(|l| note_key(&l)));
        let mut names: HashMap<String, String> = HashMap::new();
        let (mut body, mut notes) = (Vec::new(), Vec::new());
        for (kind, path, inline) in new {
            let Some(old) = defines(&kind, &inline) else {
                body.push((kind, path, inline));
                continue;
            };
            let key = note_key(&old);
            let label = if here.contains(&key) || names.contains_key(&key) { free_label(&mut used, &old) } else { old.clone() };
            names.entry(key).or_insert_with(|| label.clone());
            if kind.is_note() {
                notes.push((BlockKind::Note(label.as_str().into()), without_marks(&inline)));
            } else {
                let rest = &inline.text["[^".len() + old.len()..];
                notes.push((kind, Inline::plain(&format!("[^{label}{rest}"))));
            }
        }
        for (kind, _, inline) in &mut body {
            if *kind != BlockKind::Raw && marks_in(inline).next().is_some() {
                *inline = with_marks(inline, |l| Some(names.get(&note_key(l)).cloned().unwrap_or_else(|| l.to_owned())));
            }
        }
        (body, notes)
    }

    /// Gives a note, and its marks, the label of what it cites now.
    fn relabel(&mut self, steps: &mut Vec<Step>, old: &str, cites: &str) {
        if cites.is_empty() || cites == join_labels(old, "") {
            return;
        }
        let (key, label) = (note_key(old), free_label(&mut self.labels(), cites));
        for ix in 0..self.doc.blocks.len() {
            let b = &self.doc.blocks[ix];
            let (id, is_it) = (b.id, matches!(&b.kind, BlockKind::Note(l) if note_key(l) == key));
            let marks: Vec<_> = marks_in(&b.inline).filter(|(_, k)| *k == key).map(|(r, _)| r).collect();
            for r in marks {
                self.text_step(steps, id, r, mark(&label));
            }
            if is_it {
                self.update_block(steps, ix, |b| b.kind = BlockKind::Note(label.as_str().into()));
            }
        }
    }

    /// Adds a note at the end; `tend_notes` finds its place.
    fn add_note(&mut self, steps: &mut Vec<Step>, label: &str, inline: Inline) -> BlockId {
        let note = self.doc.new_block(BlockKind::Note(label.into()), Vec::new(), inline);
        let id = note.id;
        self.replace_blocks(steps, self.doc.blocks.len(), 0, vec![note], vec![]);
        id
    }

    /// Enter in a note: it is finished, so the caret goes on after its mark.
    pub(super) fn leave_note(&mut self, steps: &mut Vec<Step>, key: &str) {
        match self.mark_of(key) {
            Some(mark) => self.sel = Selection::caret(mark),
            None => self.paragraph_after_atomic(steps, Inline::default()),
        }
    }

    /// Backspace at the start of a note: an empty one goes, with its mark, and the caret is back in the text. One that
    /// lost its mark becomes a paragraph. Any other stays.
    pub(super) fn backspace_at_note(&mut self, steps: &mut Vec<Step>, ix: usize, key: &str) {
        match self.mark_of(key) {
            None => self.update_block(steps, ix, |b| b.kind = BlockKind::Paragraph),
            Some(mark) if self.doc.blocks[ix].inline.is_empty() => {
                self.replace_blocks(steps, ix, 1, vec![], vec![]);
                self.sel = Selection::caret(mark);
            }
            Some(_) => {}
        }
    }

    /// After the steps of one change: a mark that went takes its note with it, a note that went its marks, and the notes
    /// at the end are put in the order of the text. These are steps of the same change, so one undo brings all of it back.
    /// True when there was something to do.
    pub(super) fn tend_notes(&mut self, steps: &mut Vec<Step>) -> bool {
        let (mut marks, mut notes) = (HashSet::new(), HashSet::new());
        let mut touched = false;
        for step in steps.iter() {
            match step {
                Step::Text { removed, inserted, .. } => {
                    marks.extend(marks_in(removed).map(|m| m.1));
                    touched |= marks_in(inserted).next().is_some();
                }
                Step::Blocks { removed, inserted, .. } => {
                    marks.extend(removed.iter().flat_map(|b| marks_in(&b.inline)).map(|m| m.1));
                    notes.extend(removed.iter().filter_map(|b| b.note_label().map(note_key)));
                    touched |= inserted.iter().any(|b| b.note_label().is_some() || marks_in(&b.inline).next().is_some());
                }
                // It has the notes it came with.
                Step::Whole { .. } | Step::Times { .. } => {}
            }
        }
        if !touched && marks.is_empty() && notes.is_empty() {
            return false;
        }
        let before = steps.len();
        let (anchor, head) = (self.anchor_at(self.sel.anchor), self.anchor_at(self.sel.head));

        let left: HashSet<String> = self.doc.blocks.iter().filter_map(|b| b.note_label().map(note_key)).collect();
        if notes.iter().any(|k| !left.contains(k)) {
            for ix in 0..self.doc.blocks.len() {
                let b = &self.doc.blocks[ix];
                let id = b.id;
                let gone = marks_in(&b.inline).filter(|(_, k)| notes.contains(k) && !left.contains(k));
                let gone: Vec<_> = gone.map(|(r, _)| r).collect();
                for r in gone.into_iter().rev() {
                    self.text_step(steps, id, r, Inline::default());
                }
            }
        }

        let left: HashSet<String> = self.doc.blocks.iter().flat_map(|b| marks_in(&b.inline)).map(|(_, key)| key).collect();
        let goes = |b: &Block| {
            let Some(key) = b.note_label().map(note_key).filter(|k| !left.contains(k)) else { return false };
            marks.contains(&key) || (notes.contains(&key) && b.kind.is_note() && b.inline.is_blank())
        };
        let mut go: Vec<usize> = (0..self.doc.blocks.len()).filter(|ix| goes(&self.doc.blocks[*ix])).collect();
        if (0..self.doc.blocks.len()).all(|ix| self.doc.blocks[ix].kind.is_note() || go.contains(&ix)) {
            // There is always a paragraph to write in.
            let p = self.doc.new_block(BlockKind::Paragraph, Vec::new(), Inline::default());
            self.replace_blocks(steps, 0, 0, vec![p], vec![]);
            go.iter_mut().for_each(|ix| *ix += 1);
        }
        for ix in go.into_iter().rev() {
            self.replace_blocks(steps, ix, 1, vec![], vec![]);
        }

        let (start, numbers) = (self.doc.notes_start(), self.doc.note_numbers());
        let number = |b: &Block| b.note_label().and_then(|l| numbers.get(&note_key(l))).copied().unwrap_or(usize::MAX);
        let mut sorted = self.doc.blocks[start..].to_vec();
        if !sorted.is_sorted_by_key(number) {
            sorted.sort_by_key(number);
            self.replace_blocks(steps, start, sorted.len(), sorted, vec![]);
        }

        self.sel = Selection { anchor: self.resolve_anchor(anchor), head: self.resolve_anchor(head) };
        steps.len() > before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor(md: &str) -> Editor {
        let mut ed = Editor::from_markdown(md);
        ed.check_invariants = true;
        ed
    }

    fn caret(ed: &mut Editor, block: usize, offset: usize) {
        let block = ed.doc.blocks[block].id;
        ed.set_selection(Selection::caret(Position { block, offset }));
    }

    fn select(ed: &mut Editor, block: usize, range: std::ops::Range<usize>) {
        let block = ed.doc.blocks[block].id;
        ed.set_selection(Selection { anchor: Position { block, offset: range.start }, head: Position { block, offset: range.end } });
    }

    fn check(ed: &Editor, md: &str) {
        let saved = ed.to_markdown();
        assert_eq!(saved, md);
        crate::markdown::verify(&ed.doc, &saved).expect("reopens as it is");
    }

    fn notes(ed: &Editor) -> Vec<&str> {
        ed.doc.blocks[ed.doc.notes_start()..].iter().map(Block::text).collect()
    }

    const SRC: &str = "One[^1] and two[^b].\n\nThree.\n\n[^1]: The *first*.\n[^b]: The second,\n    in two lines.\n";

    #[test]
    fn notes_are_read_and_written_as_they_were() {
        for src in [
            SRC,
            "A[^x].\n\n[^x]:\n",
            "A[^x].\n\n[^x]: One.\n\n    Two.\n\nB\n",
            "[^1]: First of all.\n\n# Title[^1]\n",
            "A[^1][^2](b).\n\n[^2]: x\n\n[^1]: [r]: https://example.org\n\n    y\n\nEnd.\n",
        ] {
            let ed = editor(src);
            check(&ed, src);
        }
        let ed = editor(SRC);
        assert_eq!(ed.doc.blocks[2].kind, BlockKind::Note("1".into()));
        assert_eq!(ed.doc.blocks[3].text(), "The second, in two lines.");
        assert_eq!(ed.doc.notes_start(), 2);
        // One of several paragraphs is kept as it was written.
        assert_eq!(editor("A[^x].\n\n[^x]: One.\n\n    Two.\n").doc.blocks[1].kind, BlockKind::Raw);
    }

    #[test]
    fn a_new_footnote_takes_its_place_among_the_others() {
        let mut ed = editor(SRC);
        caret(&mut ed, 0, 3);
        assert!(ed.insert_footnote(Instant::now()));
        ed.insert_text("- Before\nboth", Instant::now());
        check(
            &ed,
            "One[^2][^1] and two[^b].\n\nThree.\n\n[^2]: \\- Before\\\n    both\n\n[^1]: The *first*.\n[^b]: The second,\n    in two lines.\n",
        );
        assert_eq!(ed.doc.note_numbers()["2"], 1);
        assert!(!ed.insert_footnote(Instant::now()), "a note has no notes");
        // Enter goes back to the text.
        ed.split_block(Instant::now());
        ed.insert_text(" (so)", Instant::now());
        assert!(ed.to_markdown().starts_with("One[^2] (so)[^1] and two"));
        while ed.undo() {}
        check(&ed, SRC);
    }

    #[test]
    fn a_mark_and_its_note_go_and_come_back_together() {
        let mut ed = editor(SRC);
        caret(&mut ed, 0, "One\u{fffc}".len());
        ed.delete_backward(Instant::now());
        check(&ed, "One and two[^b].\n\nThree.\n\n[^b]: The second,\n    in two lines.\n");
        assert!(ed.undo());
        check(&ed, SRC);
        ed.select_all();
        ed.delete_backward(Instant::now());
        assert_eq!(ed.doc.blocks.len(), 1);
        assert!(ed.undo());
        check(&ed, SRC);
        // Backspace at the start of a note does nothing until the note is empty.
        caret(&mut ed, 2, 0);
        ed.delete_backward(Instant::now());
        check(&ed, SRC);
        select(&mut ed, 2, 0.."The first.".len());
        ed.delete_backward(Instant::now());
        assert_eq!(ed.doc.blocks[2].kind, BlockKind::Note("1".into()));
        ed.delete_backward(Instant::now());
        assert_eq!(ed.selection().head, Position { block: ed.doc.blocks[0].id, offset: 3 });
        assert!(ed.to_markdown().starts_with("One and two[^b]."));
        ed.undo();
        ed.undo();
        check(&ed, SRC);
    }

    #[test]
    fn notes_travel_with_the_text_that_is_moved() {
        let mut ed = editor(SRC);
        select(&mut ed, 0, 0..6);
        let one = ed.selection_markdown();
        assert_eq!(one, "One[^1]\n\n[^1]: The *first*.\n");
        // Copied, the note is there twice.
        caret(&mut ed, 1, 5);
        ed.paste_markdown(&one, Instant::now());
        assert_eq!(ed.doc.blocks[1].text(), "ThreeOne\u{fffc}.");
        assert_eq!(notes(&ed), ["The first.", "The second, in two lines.", "The first."]);
        ed.undo();
        check(&ed, SRC);
        // Cut and pasted, it changes places.
        select(&mut ed, 0, 0..6);
        ed.delete_selection_now(Instant::now());
        assert_eq!(notes(&ed), ["The second, in two lines."]);
        caret(&mut ed, 1, 5);
        ed.paste_markdown(&one, Instant::now());
        assert_eq!(notes(&ed), ["The second, in two lines.", "The first."]);
        // Words out of a note are words.
        select(&mut ed, 2, 4..10);
        assert_eq!(ed.selection_markdown(), "second\n");
        crate::markdown::verify(&ed.doc, &ed.to_markdown()).expect("reopens as it is");
    }

    #[test]
    fn a_quotation_comes_with_its_source() {
        let mut ed = editor("Seneca on time: now.\n");
        let cited = |ed: &mut Editor, block: usize, offset: usize, md: &str| {
            let at = Position { block: ed.doc.blocks[block].id, offset };
            ed.insert_fragment_at(at, crate::markdown::parse_fragment(md), Instant::now());
        };
        let end = "Seneca on time:".len();
        cited(&mut ed, 0, end, "\u{201c}It is short.\u{201d}[^seneca-1]\n\n[^seneca-1]: Seneca, *Letters*.");
        cited(&mut ed, 0, end, "So[^seneca-1]\n\n[^seneca-1]: Seneca, *Letters*.");
        check(
            &ed,
            "Seneca on time:So[^seneca-1.2]\u{201c}It is short.\u{201d}[^seneca-1] now.\n\n[^seneca-1.2]: Seneca, *Letters*.\n\n[^seneca-1]: Seneca, *Letters*.\n",
        );
        let at = Position { block: ed.doc.blocks[0].id, offset: end + "So\u{fffc}".len() };
        assert_eq!(ed.labels_before(at), ["seneca-1.2"]);
        ed.undo();
        ed.undo();
        check(&ed, "Seneca on time: now.\n");
        // In a note it is all one text, and the label says what else it cites.
        let mut ed = editor(SRC);
        cited(&mut ed, 2, "The first.".len(), "[^kant-critique]\n\n[^kant-critique]: Kant, *Critique*.");
        assert_eq!(ed.doc.blocks[2].kind, BlockKind::Note("kant-critique".into()));
        assert!(ed.to_markdown().starts_with("One[^kant-critique] and two[^b].\n"));
        assert!(ed.doc.blocks[2].text().starts_with("The first.") && ed.doc.blocks[2].text().ends_with("Kant, Critique."));
        cited(&mut ed, 3, 0, "[^kant-critique]\n\n[^kant-critique]: Kant, *Critique*.");
        assert_eq!(ed.doc.blocks[3].kind, BlockKind::Note("b+kant-critique".into()));
        crate::markdown::verify(&ed.doc, &ed.to_markdown()).expect("reopens as it is");
        ed.undo();
        ed.undo();
        check(&ed, SRC);
    }
}
