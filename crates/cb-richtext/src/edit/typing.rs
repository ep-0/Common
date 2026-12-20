//! Proper marks while typing: curly quotation marks, dashes and the ellipsis take the place of what the keyboard has.
//! What was typed is put in first and changed after that, as an undo step of its own, so Ctrl+Z or Backspace gives it
//! back. Nothing else that comes into the text, such as a paste, passes through here.

use std::ops::Range;
use std::time::Instant;

use super::{Anchor, EditIntent, Editor, Position, Selection, Step};
use crate::{BlockId, Marks};

const EN_DASH: &str = "\u{2013}";
const EM_DASH: &str = "\u{2014}";
const ELLIPSIS: &str = "\u{2026}";
const OPENING: &str = "\u{2018}";
/// Also the apostrophe.
const CLOSING: &str = "\u{2019}";

/// The last change made here.
#[derive(Clone, Copy, Debug)]
pub(super) struct Changed {
    /// The text and the caret right after it. Once either is another, it is no longer given back.
    version: u64,
    caret: Position,
    /// "--" became a dash. A third one makes it longer.
    en_dash: bool,
}

/// Words whose first letters are left out, and years without their century: "'tis", "the '90s", "May '68".
fn is_shortened(word: &str) -> bool {
    const WORDS: [&str; 12] =
        ["tis", "twas", "twere", "twill", "twould", "twixt", "tisn't", "twasn't", "tweren't", "twouldn't", "em", "til"];
    if word.len() > 12 {
        return false;
    }
    let word = word.to_lowercase().replace(CLOSING, "'");
    let year = word.strip_suffix('s').unwrap_or(&word);
    WORDS.contains(&word.as_str()) || (year.len() == 2 && year.bytes().all(|b| b.is_ascii_digit()))
}

/// Whether a quotation begun in `before` has not ended there.
fn is_open(before: &str, double: bool) -> bool {
    if double {
        return before.matches('\u{201c}').count() > before.matches('\u{201d}').count();
    }
    let Some((_, inside)) = before.rsplit_once('\u{2018}') else { return false };
    // Between two letters it is an apostrophe.
    let letter = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    !inside.match_indices('\u{2019}').any(|(i, mark)| {
        !(letter(inside[..i].chars().next_back()) && letter(inside[i + mark.len()..].chars().next()))
    })
}

/// Whether a quotation begins after `before`.
fn opens(before: &str, double: bool) -> bool {
    match before.chars().next_back() {
        None => true,
        // Two of the same: a quotation with nothing in it yet.
        Some('\u{201c}') => !double,
        Some('\u{2018}') => double,
        // "Wait\u{2014}" breaks off; what follows a dash otherwise begins.
        Some('-' | '\u{2010}' | '\u{2011}' | '\u{2013}' | '\u{2014}') => !is_open(before, double),
        Some(c) => c.is_whitespace() || "([{/\u{ab}".contains(c),
    }
}

/// Whether the caret is in the address of a page, which has to stay as it is.
fn in_address(before: &str) -> bool {
    let word = before.rsplit(char::is_whitespace).next().unwrap_or(before);
    word.contains("://") || word.trim_start_matches(|c: char| !c.is_alphanumeric()).starts_with("www.")
}

impl Editor {
    /// Types `text` as it is: without proper marks, but a number in brackets still refers to the premise that has it.
    pub fn type_plainly(&mut self, text: &str, now: Instant) {
        self.insert_text(text, now);
        let Position { block, offset } = self.sel.head;
        let Some(b) = self.doc.block(block).filter(|_| text == ")") else { return };
        if b.kind.is_textual() && !b.inline.style_at(offset).marks.contains(Marks::CODE) {
            self.refer(block, offset, now);
        }
    }

    /// Puts a reference in place of the number in brackets before `end`, if there is such a premise.
    fn refer(&mut self, block: BlockId, end: usize, now: Instant) {
        if let Some((range, with)) = self.typed_reference(block, end) {
            self.change_to(now, |ed, steps| ed.text_step(steps, block, range, with));
        }
    }

    /// Types `text`. One character may change what stands before the caret.
    pub fn type_text(&mut self, text: &str, now: Instant) {
        let mut chars = text.chars();
        let (Some(typed), None) = (chars.next(), chars.next()) else { return self.insert_text(text, now) };
        if typed == '-' && self.just_changed().is_some_and(|c| c.en_dash) {
            // The two it was made of, so that all three are given back.
            self.undo();
        }
        self.insert_text(text, now);
        let Position { block, offset } = self.sel.head;
        let Some(b) = self.doc.block(block) else { return };
        if !b.kind.is_textual() || b.inline.style_at(offset).marks.contains(Marks::CODE) {
            return;
        }
        let all = &b.inline.text[..offset];
        let Some(before) = all.strip_suffix(typed) else { return };
        let same = all.len() - all.trim_end_matches(typed).len();
        let last = |n: usize| offset - n..offset;
        match typed {
            '"' => {
                let mark = if opens(before, true) { "\u{201c}" } else { "\u{201d}" };
                let end = before.len();
                self.shorten(block, end, now);
                self.change(block, last(1), mark, now);
            }
            _ if in_address(all) => {}
            '\'' => {
                let opening = opens(before, false);
                self.change(block, last(1), if opening { OPENING } else { CLOSING }, now);
                if opening {
                    self.opened = Some(self.anchor_at(Position { block, offset: offset - 1 }));
                }
            }
            c if !c.is_alphanumeric() && self.shorten(block, before.len(), now) => {}
            ')' => {
                self.refer(block, offset, now);
            }
            '-' if same == 2 => {
                self.change(block, last(2), EN_DASH, now);
                if let Some(changed) = &mut self.changed {
                    changed.en_dash = true;
                }
            }
            '-' if same == 3 => self.change(block, last(3), EM_DASH, now),
            '.' if same == 3 => self.change(block, last(3), ELLIPSIS, now),
            _ => {}
        }
    }

    /// Once a word is finished: the opening mark typed before it was an apostrophe.
    fn shorten(&mut self, block: BlockId, end: usize, now: Instant) -> bool {
        let Some(opened) = self.opened.map(|a: Anchor| self.resolve_anchor(a)).filter(|p| p.block == block) else { return false };
        let text = self.doc.block(block).and_then(|b| b.inline.text.get(opened.offset..end));
        let Some(word) = text.and_then(|t| t.strip_prefix(OPENING)) else { return false };
        if !is_shortened(word) {
            return false;
        }
        // By way of what was typed, which is what one step back gives.
        self.change(block, opened.offset..opened.offset + OPENING.len(), "'", now);
        self.change(block, opened.offset..opened.offset + 1, CLOSING, now);
        self.opened = None;
        true
    }

    fn change(&mut self, block: BlockId, range: Range<usize>, with: &str, now: Instant) {
        self.change_to(now, |ed, steps| ed.replace_in(steps, block, range, with));
    }

    fn change_to(&mut self, now: Instant, change: impl FnOnce(&mut Self, &mut Vec<Step>)) {
        let caret = self.anchor_at(self.sel.head);
        self.history.barrier();
        self.run(EditIntent::Other, now, |ed, steps| {
            change(ed, steps);
            ed.sel = Selection::caret(ed.resolve_anchor(caret));
        });
        self.history.barrier();
        self.changed = Some(Changed { version: self.version(), caret: self.sel.head, en_dash: false });
    }

    fn just_changed(&self) -> Option<Changed> {
        let here = |c: &Changed| c.version == self.version() && Selection::caret(c.caret) == self.sel;
        self.changed.filter(here)
    }

    /// Backspace right after a change: what was typed comes back. False when nothing was just changed.
    pub(super) fn give_back(&mut self) -> bool {
        self.just_changed().is_some() && self.undo()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown;

    fn editor(md: &str) -> Editor {
        let mut ed = Editor::from_markdown(md);
        ed.check_invariants = true;
        ed.move_to_end();
        ed
    }

    impl Editor {
        fn move_to_end(&mut self) {
            let b = &self.doc.blocks[self.doc.notes_start() - 1];
            self.set_selection(Selection::caret(Position { block: b.id, offset: b.inline.len() }));
        }

        fn keys(&mut self, text: &str) {
            for c in text.chars() {
                self.type_text(&c.to_string(), Instant::now());
            }
        }

        fn here(&self) -> &str {
            self.doc.block(self.sel.head.block).expect("a block").text()
        }
    }

    fn typed(text: &str) -> String {
        let mut ed = editor("");
        ed.keys(text);
        let md = ed.to_markdown();
        markdown::verify(&ed.doc, &md).expect("reopens as it is");
        ed.here().to_owned()
    }

    #[test]
    fn marks_follow_from_what_stands_before_them() {
        for (keys, text) in [
            ("\"What is 'time'?\" he asked.", "“What is ‘time’?” he asked."),
            ("It isn't Kant's; the students' is.", "It isn’t Kant’s; the students’ is."),
            ("(\"so\") [\"x\"] --\"y\"", "(“so”) [“x”] –“y”"),
            ("\"'Being' is said\" -- or not---who knows...", "“‘Being’ is said” – or not—who knows…"),
            ("\"\" and ''", "“” and ‘’"),
            ("'Tis so, in the '90s; May '68.", "’Tis so, in the ’90s; May ’68."),
            ("\"in the '90s\"", "“in the ’90s”"),
            ("the word 'em' and 'tissue' and '90 percent'", "the word ‘em’ and ‘tissue’ and ’90 percent’"),
            ("a-b - c ---- d ....", "a-b - c —- d …."),
            ("see https://example.org/a--b'c... now...", "see https://example.org/a--b'c... now…"),
            ("\"https://example.org\"", "“https://example.org”"),
            ("\"Wait---\" they said, --\"no\"", "“Wait—” they said, –“no”"),
            ("\"un-\" and \"'not'--\"", "“un-” and “‘not’–”"),
            ("'Wait---' and 'don't--'", "‘Wait—’ and ‘don’t–’"),
        ] {
            assert_eq!(typed(keys), text, "{keys}");
        }
    }

    #[test]
    fn one_step_back_gives_what_was_typed() {
        for (keys, text) in [("say \"", "say \""), ("don'", "don'"), ("a--", "a--"), ("a---", "a---"), ("a...", "a..."), ("'tis ", "'tis ")] {
            let mut ed = editor("");
            ed.keys(keys);
            assert_ne!(ed.here(), text);
            ed.delete_backward(Instant::now());
            assert_eq!(ed.here(), text, "Backspace");
            assert_eq!(ed.sel.head.offset, text.len());
            ed.redo();
            assert_ne!(ed.here(), text);
            ed.undo();
            assert_eq!(ed.here(), text, "Ctrl+Z");
            // After that Backspace deletes, and what was given back is not changed again.
            ed.delete_backward(Instant::now());
            assert_eq!(ed.here(), &text[..text.len() - 1]);
            while ed.undo() {}
            assert_eq!(ed.here(), "");
        }
        // Not once the caret was elsewhere.
        let mut ed = editor("");
        ed.keys("a\"");
        ed.move_left(false);
        ed.move_right(false);
        ed.delete_backward(Instant::now());
        assert_eq!(ed.here(), "a");
    }

    #[test]
    fn code_and_text_that_was_not_typed_stay_as_they_are() {
        let mut ed = editor("```\nx\n```\n");
        ed.keys("\"a\" -- 'b'...");
        assert_eq!(ed.here(), "x\"a\" -- 'b'...");
        let mut ed = editor("run `ls`\n");
        ed.keys("\"--");
        assert_eq!(ed.here(), "run ls\"--");
        let mut ed = editor("");
        ed.paste_plain("\"a\" -- 'tis 'b'... ", Instant::now());
        ed.keys("x ");
        assert_eq!(ed.here(), "\"a\" -- 'tis 'b'... x ");
    }

    #[test]
    fn they_are_saved_as_typed() {
        let mut ed = editor("Some **bold**\n");
        ed.keys(" \"x\"");
        ed.split_block(Instant::now());
        ed.keys("---");
        ed.split_block(Instant::now());
        ed.keys("--");
        ed.split_block(Instant::now());
        ed.keys("...and 'so'");
        let md = ed.to_markdown();
        markdown::verify(&ed.doc, &md).expect("reopens as it is");
        assert!(md.contains("bold “x”") && md.ends_with("\n\n—\n\n–\n\n…and ‘so’\n"), "{md}");
    }
}
