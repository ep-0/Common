//! Edit-sequence fuzz (design §16, review resolution R1-4): random command sequences on a corpus
//! of essays. After every command: invariants I1-I9 hold (`Editor` runs `debug_check` in debug
//! builds), and the saved Markdown reopens as the model (`markdown::verify`). After the sequence:
//! undoing everything restores the original file byte for byte, and redoing everything restores
//! the final document.
//!
//! Run: CARGO_TARGET_DIR=<probe>/target cargo test -j 12 --test edit_sequences
//! Seeds: FUZZ_SEEDS (default 400), ops per seed: FUZZ_OPS (default 25).

use std::time::{Duration, Instant};

use richtext_probe::doc::edit::ListChoice;
use richtext_probe::doc::{BlockKind, Container, EditIntent, Editor, Inline, Marks, Position, Selection, markdown};

const CORPUS: &[&str] = &[
    "# On Time\n\nAs Seneca wrote [@seneca-letters-13], time is short.\n\n## The argument\n\nFirst *point* and **second** point,\nwrapped by hand.\n\n- one\n- two\n  - nested\n- [ ] task\n\n> A quote\n> continues here.\n\n> \u{2014} Seneca, *Moral Letters* 13 [@seneca-letters-13]\n\n---\n\nEnd.\n",
    "---\ntitle: x\n---\n\n# Title\n\n1. first\n2. second\n\n   continued para\n3. third\n\n```rust\nfn main() {}\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\nSee [the docs][1] and <https://example.com>.\n\n[1]: https://docs.example\n",
    "Plain start.\n\n- parent\n  - child item text\n  - sibling\n- next\n\n> outer\n>\n> - item in quote\n> - another\n\nA footnote[^1] and ![img](x.png).\n\n[^1]: The note.\n",
    "# A\n\n# B\n\n- [x] done\n- [ ] todo\n\n  more about todo\n\n* star list\n\n+ plus list\n\nsnake_case AT&T 5 < 6 a*b*c [x] <span>raw</span> `code`\n",
    "\u{feff}Line one\r\n\r\n- a\r\n- b\r\n\r\n> q\r\n",
    "caf\u{e9} au lait \u{1F600} na\u{efe}ve\n\n## H\n\ntext\n",
];

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        if n == 0 { 0 } else { (self.next() % n as u64) as usize }
    }
    fn pick<'a, T>(&mut self, xs: &'a [T]) -> &'a T {
        &xs[self.below(xs.len())]
    }
}

fn random_pos(ed: &Editor, rng: &mut Rng) -> Position {
    let b = &ed.doc.blocks[rng.below(ed.doc.blocks.len())];
    // Deliberately unsnapped offsets (inside UTF-8 characters, past the end).
    Position { block: b.id, offset: rng.below(b.inline.len() + 3) }
}

fn op(ed: &mut Editor, rng: &mut Rng, now: Instant, stale: &mut Vec<Position>) -> String {
    let k = rng.below(24);
    match k {
        0..=3 => {
            let p = random_pos(ed, rng);
            ed.set_selection(Selection::caret(p));
            format!("caret {p:?}")
        }
        4 | 5 => {
            let (a, h) = (random_pos(ed, rng), random_pos(ed, rng));
            ed.set_selection(Selection { anchor: a, head: h });
            format!("select {a:?}..{h:?}")
        }
        6..=8 => {
            let t = *rng.pick(&["x", "Hello ", " ", "*", "_", "[", "]", "#", "- ", "1. ", "a\nb", "\u{e9}", "\u{1F600}", "`", "<", "&", "\\", "[@k]", "> "]);
            ed.insert_text(t, now);
            format!("type {t:?}")
        }
        9 => {
            ed.split_block(now);
            "enter".into()
        }
        10 => {
            ed.insert_line_break(now);
            "shift-enter".into()
        }
        11 => {
            ed.delete_backward(now);
            "backspace".into()
        }
        12 => {
            ed.delete_forward(now);
            "delete".into()
        }
        13 => {
            let m = *rng.pick(&[Marks::BOLD, Marks::ITALIC, Marks::UNDERLINE, Marks::STRIKE]);
            ed.toggle_mark(m, now);
            format!("mark {m:?}")
        }
        14 => {
            let kind = rng.pick(&[BlockKind::Paragraph, BlockKind::Title, BlockKind::Heading(1), BlockKind::Heading(2), BlockKind::Heading(3)]).clone();
            ed.set_block_kind(kind.clone(), now);
            format!("style {kind:?}")
        }
        15 => {
            let c = *rng.pick(&[ListChoice::Bulleted, ListChoice::Numbered, ListChoice::Checklist]);
            ed.toggle_list(c, now);
            format!("list {c:?}")
        }
        16 => {
            ed.indent(now);
            "tab".into()
        }
        17 => {
            ed.outdent(now);
            "shift-tab".into()
        }
        18 => {
            let at = if stale.is_empty() || rng.below(2) == 0 { random_pos(ed, rng) } else { *rng.pick(stale) };
            let frag = vec![
                (BlockKind::Paragraph, vec![Container::quote()], Inline::plain("Quoted text.")),
                (BlockKind::Paragraph, vec![Container::quote()], Inline::plain("\u{2014} Seneca [@seneca]")),
            ];
            ed.insert_blocks_at(at, frag, now);
            format!("insert quote at {at:?}")
        }
        19 => {
            let at = if stale.is_empty() || rng.below(2) == 0 { random_pos(ed, rng) } else { *rng.pick(stale) };
            ed.insert_inline_at(at, Inline::plain(" [@key, p. 3]"), now);
            format!("insert cite at {at:?}")
        }
        20 => {
            ed.undo();
            "undo".into()
        }
        21 => {
            ed.redo();
            "redo".into()
        }
        22 => {
            // An IME composition: preedit updates, then commit or cancel.
            ed.begin_composition();
            ed.insert_text_with("k", EditIntent::Composition, now);
            let h = ed.selection().head;
            ed.set_selection(Selection { anchor: Position { block: h.block, offset: h.offset.saturating_sub(1) }, head: h });
            let commit = rng.below(2) == 0;
            ed.insert_text_with(if commit { "\u{304b}" } else { "" }, EditIntent::Composition, now);
            ed.end_composition();
            format!("ime commit={commit}")
        }
        _ => {
            stale.push(random_pos(ed, rng));
            ed.select_all();
            "select all (and remember a position)".into()
        }
    }
}

#[test]
fn random_edit_sequences_keep_model_file_and_history_consistent() {
    let seeds: u64 = std::env::var("FUZZ_SEEDS").ok().and_then(|s| s.parse().ok()).unwrap_or(400);
    let ops: usize = std::env::var("FUZZ_OPS").ok().and_then(|s| s.parse().ok()).unwrap_or(25);
    let t0 = Instant::now();
    let mut ran = 0;
    for seed in 1..=seeds {
        let src = CORPUS[(seed as usize) % CORPUS.len()];
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut ed = Editor::from_markdown(src);
        assert_eq!(ed.to_markdown(), src, "seed {seed}: untouched round trip");
        let mut log = Vec::new();
        let mut stale = Vec::new();
        for i in 0..ops {
            let now = t0 + Duration::from_millis(1000 * (seed * 100 + i as u64));
            let what = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| op(&mut ed, &mut rng, now, &mut stale)));
            let what = match what {
                Ok(w) => w,
                Err(e) => panic!("seed {seed}: op {i} panicked after {log:#?}: {:?}", e.downcast_ref::<String>()),
            };
            log.push(what);
            let saved = ed.to_markdown();
            if let Err(e) = markdown::verify(&ed.doc, &saved) {
                panic!("seed {seed}: after {log:#?}\nsaved: {saved:?}\n{e}");
            }
            ran += 1;
        }
        // Redo whatever the sequence left undone, then: undo everything gives the original
        // bytes; redo everything gives that final document again.
        while ed.redo() {}
        let final_md = ed.to_markdown();
        while ed.undo() {}
        assert_eq!(ed.to_markdown(), src, "seed {seed}: undo-all after {log:#?}");
        while ed.redo() {}
        assert_eq!(ed.to_markdown(), final_md, "seed {seed}: redo-all after {log:#?}");
    }
    eprintln!("{ran} commands over {seeds} seeds in {:?}", t0.elapsed());
}

#[test]
fn citation_atoms_match_the_apps_citation_scanner() {
    // DESIGN.md cb_text::md::cite_keys reads `[@key]` and `[@key, p. 3]` from saved text; the
    // editor must save them unescaped whatever happens to the paragraph.
    let mut ed = Editor::from_markdown("Time is short.\n");
    let at = Position { block: ed.doc.blocks[0].id, offset: "Time is short".len() };
    ed.insert_inline_at(at, Inline::plain(" [@seneca-letters-13, p. 3]"), Instant::now());
    assert!(ed.doc.blocks[0].inline.spans().any(|(_, s)| s.atom.as_deref() == Some("[@seneca-letters-13, p. 3]")));
    let id = ed.doc.blocks[0].id;
    ed.set_selection(Selection { anchor: Position { block: id, offset: 0 }, head: Position { block: id, offset: 4 } });
    ed.toggle_mark(Marks::BOLD, Instant::now());
    assert_eq!(ed.to_markdown(), "**Time** is short [@seneca-letters-13, p. 3].\n");
}
