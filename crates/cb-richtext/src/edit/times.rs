//! The times of paragraphs while one writes (`../times.rs`). A paragraph that is begun while a video is watched gets the
//! place the video is at. Times go with the words: when a paragraph is emptied, or becomes a heading, its times go too, in
//! the same undo step.

use std::collections::HashSet;
use std::time::Instant;

use super::{EditIntent, Editor, Step};
use crate::times::{joined, opening};
use crate::{BlockId, Inline, Selection, VideoTime};

impl Editor {
    /// Whether what is typed next begins a paragraph: there are no letters yet around the selection.
    pub fn begins_paragraph(&self) -> bool {
        let (start, end) = self.ordered();
        let (first, last) = (&self.doc.blocks[self.ix(start.block)], &self.doc.blocks[self.ix(end.block)]);
        if first.kind.is_atomic() {
            // What is typed there goes into a new paragraph after it.
            return self.sel.is_collapsed();
        }
        let after = if last.kind.is_atomic() { "" } else { &last.text()[end.offset..] };
        let letters = |text: &str| text.contains(char::is_alphabetic);
        first.kind.takes_times() && !letters(&first.text()[..start.offset]) && !letters(after)
    }

    /// Says where the video is that is being watched. It counts for the next change only, and only if letters are typed
    /// that begin a paragraph.
    pub fn watching(&mut self, time: Option<VideoTime>) {
        self.watching = time;
    }

    /// The time for the paragraph that this change begins, if it begins one.
    pub(super) fn begun_at(&mut self, intent: EditIntent) -> Option<VideoTime> {
        let time = self.watching.take()?;
        (matches!(intent, EditIntent::Typing | EditIntent::Composition) && self.begins_paragraph()).then_some(time)
    }

    pub(super) fn times_step(&mut self, steps: &mut Vec<Step>, block: BlockId, times: Vec<VideoTime>) {
        let b = &self.doc.blocks[self.ix(block)];
        if b.times != times {
            let step = Step::Times { block, removed: b.times.clone(), inserted: times, dirty: (b.dirty, true) };
            self.apply(steps, step);
        }
    }

    /// After the steps of one change: times stand only beside a paragraph with words, and a link to a video that has come
    /// to stand at the beginning of one is its time, as it is when the file is read.
    pub(super) fn tend_times(&mut self, steps: &mut Vec<Step>, begun: Option<VideoTime>) {
        let mut touched: HashSet<BlockId> = HashSet::new();
        for step in steps.iter() {
            match step {
                Step::Text { block, .. } | Step::Times { block, .. } => drop(touched.insert(*block)),
                Step::Blocks { inserted, .. } => touched.extend(inserted.iter().map(|b| b.id)),
                Step::Whole { .. } => {}
            }
        }
        for ix in 0..self.doc.blocks.len() {
            let b = &self.doc.blocks[ix];
            if !touched.contains(&b.id) {
                continue;
            }
            let id = b.id;
            let takes = b.kind.takes_times();
            if let Some((times, end)) = Some(&b.inline).filter(|_| takes).and_then(opening) {
                let all = joined(&b.times, &times);
                let (anchor, head) = (self.anchor_at(self.sel.anchor), self.anchor_at(self.sel.head));
                self.text_step(steps, id, 0..end, Inline::default());
                self.sel = Selection { anchor: self.resolve_anchor(anchor), head: self.resolve_anchor(head) };
                self.times_step(steps, id, all);
            } else if !takes || !b.has_words() {
                self.times_step(steps, id, Vec::new());
            }
        }
        let here = self.sel.head.block;
        let has_begun = |b: &crate::Block| b.kind.takes_times() && b.text().contains(char::is_alphabetic);
        if let Some(time) = begun.filter(|_| self.doc.block(here).is_some_and(has_begun)) {
            self.times_step(steps, here, vec![time]);
        }
    }

    /// Takes a time off a paragraph. One undo step.
    pub fn remove_time(&mut self, block: BlockId, time: &VideoTime, now: Instant) -> bool {
        let Some(b) = self.doc.block(block).filter(|b| b.times.contains(time)) else { return false };
        let left = b.times.iter().filter(|t| *t != time).cloned().collect();
        self.history.barrier();
        self.run(EditIntent::Other, now, |ed, steps| ed.times_step(steps, block, left));
        self.history.barrier();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BlockKind, Position, Video, markdown};

    fn at(secs: u32) -> VideoTime {
        VideoTime::new(secs, Video::YouTube("aqz-KE-bpKQ".into()), "Big Buck Bunny")
    }

    impl Editor {
        /// Types with the video at `secs`, as someone who watches it.
        fn writes(&mut self, text: &str, secs: u32) {
            for c in text.chars() {
                self.watching(Some(at(secs)));
                match c {
                    '\n' => self.split_block(Instant::now()),
                    c => self.type_text(&c.to_string(), Instant::now()),
                }
            }
        }

        /// The paragraphs with their times, after the file was written and read again.
        fn timed(&self) -> Vec<(String, Vec<u32>)> {
            let md = self.to_markdown();
            markdown::verify(&self.doc, &md).expect("reopens as it is");
            self.doc.blocks.iter().map(|b| (b.text().to_owned(), b.times.iter().map(|t| t.secs).collect())).collect()
        }

        fn at_place(&mut self, ix: usize, offset: usize) {
            let place = Position { block: self.doc.blocks[ix].id, offset };
            self.set_selection(Selection::caret(place));
        }

        /// What Copy takes from there to there.
        fn selection_of(&mut self, from: (usize, usize), to: (usize, usize)) -> String {
            self.selects(from, to);
            self.selection_markdown()
        }

        fn selects(&mut self, from: (usize, usize), to: (usize, usize)) {
            let place = |(ix, offset): (usize, usize)| Position { block: self.doc.blocks[ix].id, offset };
            self.set_selection(Selection { anchor: place(from), head: place(to) });
        }
    }

    fn want(all: &[(&str, &[u32])]) -> Vec<(String, Vec<u32>)> {
        all.iter().map(|(text, times)| ((*text).to_owned(), times.to_vec())).collect()
    }

    /// Two paragraphs, written at ten and at twenty seconds.
    fn two() -> Editor {
        let mut ed = Editor::from_markdown("");
        ed.writes("One two", 10);
        ed.writes("\nthree four", 20);
        assert_eq!(ed.timed(), want(&[("One two", &[10]), ("three four", &[20])]));
        ed
    }

    #[test]
    fn a_paragraph_has_the_time_of_its_first_letter() {
        let mut ed = Editor::from_markdown("");
        ed.writes("1.", 5);
        assert!(ed.doc.blocks[0].times.is_empty(), "no letter yet");
        ed.writes(" W", 6);
        ed.writes("hy?", 30);
        assert_eq!(ed.timed(), want(&[("1. Why?", &[6])]));
        assert!(ed.undo());
        assert_eq!(ed.timed(), want(&[("", &[])]), "one undo takes both");
        assert!(ed.redo());
        assert_eq!(ed.timed(), want(&[("1. Why?", &[6])]));
        // A video that is no longer watched counts no more.
        ed.watching(Some(at(40)));
        ed.split_block(Instant::now());
        ed.insert_text("So", Instant::now());
        assert!(ed.doc.blocks[1].times.is_empty());
    }

    #[test]
    fn what_was_written_already_gets_no_time() {
        let md = "# On boredom\n\nIt is a mood.\n";
        let mut ed = Editor::from_markdown(md);
        ed.at_place(1, 0);
        ed.writes("I think: ", 10);
        ed.at_place(1, 9);
        ed.writes("\n", 10);
        ed.writes("then ", 20);
        ed.at_place(0, 0);
        ed.writes("So ", 30);
        ed.selects((1, 0), (1, 1));
        ed.writes("We", 40);
        assert!(ed.timed().iter().all(|(_, times)| times.is_empty()), "{:?}", ed.timed());
        // Written over as a whole it is another paragraph.
        ed.selects((1, 0), (1, ed.doc.blocks[1].text().len()));
        ed.writes("New", 50);
        assert_eq!(ed.timed()[1], ("New".to_owned(), vec![50]));
        while ed.undo() {}
        assert_eq!(ed.to_markdown(), md);
    }

    #[test]
    fn headings_notes_and_code_get_none_and_bullets_do() {
        let mut ed = Editor::from_markdown("```\n\n```\n");
        ed.writes("let", 10);
        assert!(ed.timed()[0].1.is_empty());
        let mut ed = Editor::from_markdown("");
        ed.set_block_kind(BlockKind::Heading(1), Instant::now());
        ed.writes("Mood\nIt is", 10);
        assert_eq!(ed.timed(), want(&[("Mood", &[]), ("It is", &[10])]));
        ed.insert_footnote(Instant::now());
        ed.writes("See", 20);
        assert_eq!(ed.timed()[2], ("See".to_owned(), vec![]));
        let mut ed = Editor::from_markdown("- one\n");
        ed.at_place(0, 3);
        ed.writes("\ntwo\nthree", 30);
        assert_eq!(ed.timed(), want(&[("one", &[]), ("two", &[30]), ("three", &[30])]));
        // On a line across the page a new paragraph is begun.
        let mut ed = Editor::from_markdown("One\n\n---\n");
        ed.at_place(1, 0);
        ed.writes("two", 40);
        assert_eq!(ed.timed()[2], ("two".to_owned(), vec![40]));
    }

    #[test]
    fn a_composition_has_the_time_it_began_at() {
        let mut ed = Editor::from_markdown("");
        ed.begin_composition();
        ed.watching(Some(at(10)));
        ed.insert_text_with("\u{306b}", EditIntent::Composition, Instant::now());
        ed.selects((0, 0), (0, 3));
        ed.insert_text_with("\u{65e5}\u{672c}", EditIntent::Composition, Instant::now());
        ed.end_composition();
        assert_eq!(ed.timed(), want(&[("\u{65e5}\u{672c}", &[10])]));
        ed.undo();
        assert_eq!(ed.timed(), want(&[("", &[])]));
        // Broken off it leaves nothing.
        let mut ed = Editor::from_markdown("");
        ed.begin_composition();
        ed.watching(Some(at(10)));
        ed.insert_text_with("k", EditIntent::Composition, Instant::now());
        ed.selects((0, 0), (0, 1));
        ed.insert_text_with("", EditIntent::Composition, Instant::now());
        ed.end_composition();
        assert_eq!(ed.timed(), want(&[("", &[])]));
        assert!(!ed.history.can_undo());
    }

    #[test]
    fn times_go_where_the_words_go() {
        // Enter in the middle: the time stays with the beginning.
        let mut ed = two();
        ed.at_place(0, 3);
        ed.split_block(Instant::now());
        assert_eq!(ed.timed(), want(&[("One", &[10]), (" two", &[]), ("three four", &[20])]));
        ed.undo();
        // Enter at the beginning moves all of it down.
        ed.at_place(1, 0);
        ed.split_block(Instant::now());
        assert_eq!(ed.timed(), want(&[("One two", &[10]), ("", &[]), ("three four", &[20])]));
        // Two become one, and it has the times of both.
        ed.delete_backward(Instant::now());
        ed.delete_backward(Instant::now());
        assert_eq!(ed.timed(), want(&[("One twothree four", &[10, 20])]));
        ed.undo();
        ed.undo();
        assert_eq!(ed.timed(), two().timed());
        // Deleted across: of each what is left.
        ed.selects((0, 3), (1, 5));
        ed.delete_selection_now(Instant::now());
        assert_eq!(ed.timed(), want(&[("One four", &[10, 20])]));
        ed.undo();
        ed.selects((0, 0), (1, 6));
        ed.delete_selection_now(Instant::now());
        assert_eq!(ed.timed(), want(&[("four", &[20])]));
        ed.undo();
        ed.selects((0, 3), (1, 10));
        ed.delete_selection_now(Instant::now());
        assert_eq!(ed.timed(), want(&[("One", &[10])]));
    }

    #[test]
    fn a_passage_that_is_put_back_is_only_words_among_others() {
        let passage = markdown::parse_fragment(two().selection_of((1, 0), (1, 10)).as_str()).remove(0).2;
        for (into, offset, lead, want_text, times) in [
            ("He said so.\n", 11, " ", "He said so. three four", vec![]),
            ("# Mood\n", 4, " ", "Mood three four", vec![]),
            ("\u{2003}\u{2003}\u{2003}x\n", 9, "", "\u{2003}\u{2003}\u{2003}three fourx", vec![20]),
            ("", 0, "", "three four", vec![20]),
        ] {
            let mut ed = Editor::from_markdown(into);
            let place = Position { block: ed.doc.blocks[0].id, offset };
            ed.insert_words_at(place, &passage, lead, "", Instant::now());
            assert_eq!(ed.timed()[0], (want_text.to_owned(), times), "{into:?}");
            ed.undo();
            assert_eq!(ed.timed(), Editor::from_markdown(into).timed());
        }
    }

    #[test]
    fn words_that_take_the_place_of_all_others_have_their_own_time() {
        // Another paragraph is pasted over the first.
        let mut ed = two();
        let other = ed.selection_of((1, 0), (1, 10));
        ed.selects((0, 0), (0, 7));
        ed.paste_markdown(&other, Instant::now());
        assert_eq!(ed.timed(), want(&[("three four", &[20]), ("three four", &[20])]));
        while ed.timed() != two().timed() {
            assert!(ed.undo());
        }
        // Nobody watches any more.
        ed.selects((0, 0), (0, 7));
        ed.watching(None);
        for c in ["N", "e", "w"] {
            ed.type_text(c, Instant::now());
        }
        assert_eq!(ed.timed()[0], ("New".to_owned(), vec![]));
        while ed.timed() != two().timed() {
            assert!(ed.undo());
        }
        // The same with letters that are put together, which replace each other.
        ed.selects((0, 0), (0, 7));
        ed.begin_composition();
        ed.watching(None);
        ed.insert_text_with("n", EditIntent::Composition, Instant::now());
        ed.selects((0, 0), (0, 1));
        ed.insert_text_with("\u{306b}", EditIntent::Composition, Instant::now());
        ed.end_composition();
        assert_eq!(ed.timed()[0], ("\u{306b}".to_owned(), vec![]));
        ed.undo();
        assert_eq!(ed.timed(), two().timed());
    }

    #[test]
    fn a_selection_that_ends_at_a_line_or_in_a_note_takes_the_time_too() {
        for (after, last) in [("---\n", 0), ("[^1]: See Locke.\n", 10)] {
            let mark = if last > 0 { "[^1]" } else { "" };
            let first = two().selection_of((0, 0), (0, 7));
            let whole = || Editor::from_markdown(&format!("{}{mark}\n\n{after}", first.trim_end()));
            // Nobody watches: what is written over it has no time.
            let mut ed = whole();
            ed.selects((0, 0), (1, last));
            ed.type_text("N", Instant::now());
            assert_eq!(ed.timed()[0], ("N".to_owned(), vec![]), "{after}");
            ed.undo();
            assert_eq!(ed.timed(), whole().timed());
            // Another paragraph that is pasted over it has its own.
            ed.selects((0, 0), (1, last));
            ed.paste_markdown(&two().selection_of((1, 0), (1, 10)), Instant::now());
            assert_eq!(ed.timed()[0], ("three four".to_owned(), vec![20]), "{after}");
            // Some words of it are left.
            let mut ed = whole();
            ed.selects((0, 3), (1, last));
            ed.type_text("N", Instant::now());
            assert_eq!(ed.timed()[0], ("OneN".to_owned(), vec![10]), "{after}");
        }
    }

    #[test]
    fn words_after_a_line_across_the_page_keep_the_space_after_them() {
        let mut ed = Editor::from_markdown("---\n");
        let place = Position { block: ed.doc.blocks[0].id, offset: 0 };
        ed.insert_words_at(place, &Inline::plain("[0:20]"), "", " ", Instant::now());
        ed.type_text("W", Instant::now());
        assert_eq!(ed.doc.blocks[1].text(), "[0:20] W");
    }

    #[test]
    fn a_link_within_a_sentence_is_moved_with_it() {
        let link = two().selection_of((1, 0), (1, 10));
        let link = link.trim_end().strip_suffix(" three four").unwrap().to_owned();
        let md = format!("First. {link} Second. Third.\n");
        let mut ed = Editor::from_markdown(&md);
        assert_eq!(ed.timed(), want(&[("First. 0:20 Second. Third.", &[])]));
        let words = ed.selection_of((0, 7), (0, 19));
        ed.delete_selection_now(Instant::now());
        let end = ed.doc.blocks[0].text().len();
        ed.at_place(0, end);
        ed.paste_markdown(&words, Instant::now());
        assert_eq!(ed.timed(), want(&[("First.  Third. 0:20 Second.", &[])]));
        assert!(ed.to_markdown().contains(&link), "it is a link still");
    }

    #[test]
    fn all_the_words_of_an_indented_paragraph_take_its_time_along() {
        let mut ed = two();
        ed.at_place(1, 0);
        assert!(ed.indent(Instant::now()));
        let gap = crate::edit::INDENT.len();
        assert!(ed.selection_of((1, gap), (1, gap + 10)).contains("youtu.be"));
        assert!(!ed.selection_of((1, gap), (1, gap + 5)).contains("youtu.be"));
        ed.at_place(1, gap);
        ed.split_block(Instant::now());
        assert_eq!(ed.timed()[2], ("three four".to_owned(), vec![20]), "it goes down with its words");
    }

    #[test]
    fn a_link_to_a_time_that_comes_to_begin_a_paragraph_is_never_lost() {
        let mut ed = Editor::from_markdown(&format!("So {}\n", two().selection_of((1, 0), (1, 10)).trim()));
        assert_eq!(ed.timed(), want(&[("So 0:20 three four", &[])]), "within a sentence it is a link like any other");
        ed.selects((0, 0), (0, 2));
        ed.delete_selection_now(Instant::now());
        ed.at_place(0, 1);
        ed.split_block(Instant::now());
        assert_eq!(ed.timed().last(), Some(&("three four".to_owned(), vec![20])));
    }

    #[test]
    fn an_emptied_paragraph_and_a_heading_have_none() {
        let mut ed = two();
        ed.selects((1, 0), (1, 10));
        ed.delete_selection_now(Instant::now());
        assert_eq!(ed.timed()[1], (String::new(), vec![]));
        ed.writes("anew", 90);
        assert_eq!(ed.timed()[1], ("anew".to_owned(), vec![90]));
        ed.undo();
        ed.undo();
        assert_eq!(ed.timed()[1], ("three four".to_owned(), vec![20]));
        ed.set_block_kind(BlockKind::Heading(1), Instant::now());
        assert_eq!(ed.timed()[1], ("three four".to_owned(), vec![]));
        ed.undo();
        assert_eq!(ed.timed(), two().timed());
        assert!(ed.remove_time(ed.doc.blocks[0].id, &at(10), Instant::now()));
        assert!(!ed.remove_time(ed.doc.blocks[0].id, &at(10), Instant::now()));
        assert_eq!(ed.timed()[0], ("One two".to_owned(), vec![]));
        ed.undo();
        assert_eq!(ed.timed(), two().timed());
    }

    #[test]
    fn copied_and_moved_paragraphs_keep_their_times() {
        let mut ed = two();
        ed.selects((0, 0), (1, 10));
        let both = ed.selection_markdown();
        ed.selects((1, 0), (1, 10));
        let whole = ed.selection_markdown();
        ed.selects((1, 0), (1, 5));
        let part = ed.selection_markdown();
        assert_eq!((both.matches("youtu.be").count(), whole.matches("youtu.be").count(), part.as_str()), (2, 1, "three\n"));
        let pasted = |into: &str, offset: usize, md: &str| {
            let mut ed = Editor::from_markdown(into);
            ed.at_place(0, offset);
            ed.paste_markdown(md, Instant::now());
            let timed = ed.timed();
            ed.undo();
            assert_eq!(ed.to_markdown(), into);
            timed
        };
        assert_eq!(pasted("", 0, &both), want(&[("", &[]), ("One two", &[10]), ("three four", &[20])]));
        assert_eq!(pasted("", 0, &whole), want(&[("three four", &[20])]));
        assert_eq!(pasted("He said so.\n", 3, &whole), want(&[("He three foursaid so.", &[])]), "only words");
        assert_eq!(pasted("# Title\n", 3, &whole)[0], ("Titthree fourle".to_owned(), vec![]));
        // Whole paragraphs moved past each other.
        ed.selects((0, 0), (0, 7));
        let first = ed.selection_markdown();
        ed.delete_selection_now(Instant::now());
        ed.at_place(1, 10);
        ed.split_block(Instant::now());
        ed.paste_markdown(&first, Instant::now());
        assert_eq!(ed.timed()[1..], want(&[("three four", &[20]), ("One two", &[10])]));
    }

    #[test]
    fn a_link_that_comes_to_stand_first_is_a_time() {
        let link = "[0:10](https://youtu.be/aqz-KE-bpKQ?t=10 \"At 0:10 in Big Buck Bunny\")";
        let mut ed = Editor::from_markdown(&format!("So {link} he says\n"));
        assert!(ed.doc.blocks[0].times.is_empty());
        ed.selects((0, 0), (0, 3));
        ed.delete_selection_now(Instant::now());
        assert_eq!(ed.timed(), want(&[("he says", &[10])]));
        assert_eq!(ed.selection().head.offset, 0);
        ed.undo();
        assert_eq!(ed.to_markdown(), format!("So {link} he says\n"));
    }
}
