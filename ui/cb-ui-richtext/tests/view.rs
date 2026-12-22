//! Headless gpui tests of the rich-text view: TestPlatform windows (never shown), real key
//! dispatch through the keymap, text through the platform input handler, mouse hit-testing.
//!
//! Text shaping: TestPlatform uses gpui's NoopTextSystem, where every character advances
//! 0.6 x font size. That makes geometry exact and lets the tests assert caret x across blocks of
//! different sizes. `real_directwrite_shaping` repeats the key checks with DirectWrite.

use std::time::Instant;

use gpui_kit::test::{TestInput, TestWindowExt as _};
use gpui_kit::{
    AppContext as _, Bounds, ElementInputHandler, Entity, FocusHandle, Focusable as _, FontStyle, FontWeight, Modifiers,
    Pixels, TestAppContext, VisualTestContext, WindowHandle, point, px, size,
};
use cb_richtext::{BlockKind, Container, Marks, Position, Selection};
use cb_ui_richtext::{RichTextView, keymap};

const SAMPLE: &str = "# Field Notes\n\n### Reading\n\nA paragraph with **bold** and *italic* words that is long enough to wrap across more than one visual row.\n\n- first point\n- second point\n\n> A quoted line.\n";

struct T {
    cx: TestAppContext,
    win: WindowHandle<RichTextView>,
}

impl T {
    fn open(md: &str) -> T {
        Self::open_in(TestAppContext::single(), md)
    }

    fn open_in(mut cx: TestAppContext, md: &str) -> T {
        cx.update(|cx| cx.bind_keys(keymap()));
        let md = md.to_string();
        let win = cx.open_window(size(px(800.), px(600.)), move |window, cx| RichTextView::new(&md, window, cx));
        let focus: FocusHandle = win.update(&mut cx, |v, _, cx| v.focus_handle(cx)).unwrap();
        cx.update_window(win.into(), |_, window, cx| {
            window.focus(&focus, cx);
            window.render_frame(cx);
        })
        .unwrap();
        T { cx, win }
    }

    fn frame(&mut self) {
        self.cx.update_window(self.win.into(), |_, window, cx| window.render_frame(cx)).unwrap();
    }

    fn press(&mut self, keys: &str) {
        for k in keys.split(' ') {
            self.cx.update_window(self.win.into(), |_, window, cx| window.press(k, cx)).unwrap();
        }
    }

    fn input(&mut self, text: &str) {
        self.cx.update_window(self.win.into(), |_, window, cx| window.input(text, cx)).unwrap();
    }

    fn with<R>(&mut self, f: impl FnOnce(&mut RichTextView) -> R) -> R {
        self.win.update(&mut self.cx, |v, _, _| f(v)).unwrap()
    }

    fn entity(&mut self) -> Entity<RichTextView> {
        self.win.update(&mut self.cx, |_, _, cx| cx.entity()).unwrap()
    }

    fn caret(&mut self) -> (usize, usize) {
        self.with(|v| {
            let h = v.editor.selection().head;
            (v.editor.ix(h.block), h.offset)
        })
    }

    fn set_caret(&mut self, ix: usize, offset: usize) {
        self.with(|v| {
            let id = v.editor.doc.blocks[ix].id;
            v.editor.set_selection(Selection::caret(Position { block: id, offset }));
        });
        self.frame();
    }

    /// Caret x in window coordinates, from the last frame's layout.
    fn caret_x(&mut self) -> Pixels {
        self.with(|v| {
            let h = v.editor.selection().head;
            let sh = v.shared.borrow();
            let p = sh.placed(h.block).expect("caret block is visible");
            p.origin.x + p.layout.text_origin.x + p.layout.position(h.offset, v.affinity).x
        })
    }

    fn markdown(&mut self) -> String {
        self.with(|v| v.markdown())
    }

    fn text(&mut self, ix: usize) -> String {
        self.with(|v| v.editor.doc.blocks[ix].text().to_string())
    }

    fn input_bounds(&mut self) -> Bounds<Pixels> {
        self.with(|v| v.shared.borrow().bounds.unwrap())
    }
}

#[test]
fn renders_paragraph_styles_at_their_own_sizes() {
    let mut t = T::open(SAMPLE);
    let rows = t.with(|v| {
        let sh = v.shared.borrow();
        sh.visible
            .iter()
            .map(|p| {
                let b = &v.editor.doc.blocks[p.ix];
                let line_size = p.layout.first_wrapped().map(|l| l.unwrapped_layout.font_size);
                (b.kind.clone(), b.path.len(), p.layout.m.font_size, line_size, p.layout.m.indent, p.layout.rows.len(), p.origin.y)
            })
            .collect::<Vec<_>>()
    });
    assert_eq!(rows.len(), 6, "title, heading, paragraph, two items, quote: {rows:?}");
    let sizes: Vec<f32> = rows.iter().map(|r| r.2.as_f32()).collect();
    assert_eq!(sizes, vec![36., 20., 17., 17., 17., 19.]);
    for r in &rows {
        assert_eq!(r.3, Some(r.2), "each block is shaped at its own font size");
    }
    assert_eq!(rows[0].0, BlockKind::Title);
    assert_eq!(rows[1].0, BlockKind::Heading(2));
    assert!(rows[2].5 >= 2, "the long paragraph wraps to the 680 px column: {} rows", rows[2].5);
    assert_eq!(rows[3].4, px(28.), "list items are indented");
    assert_eq!(rows[5].4, px(22.), "quotes are indented");
    assert!(rows.windows(2).all(|w| w[0].6 < w[1].6), "blocks stack downwards");

    // Inline marks become text runs: bold weight on "bold", italic style on "italic".
    let (bold, italic) = t.with(|v| {
        let b = &v.editor.doc.blocks[2];
        let m = cb_ui_richtext::layout::metrics(b, &v.typography);
        let runs = cb_ui_richtext::layout::text_runs(b, &m, &v.typography, &v.palette);
        let mut at = 0;
        let (mut bold, mut italic) = (String::new(), String::new());
        for r in runs {
            let s = &b.text()[at..at + r.len];
            if r.font.weight == FontWeight::SEMIBOLD {
                bold.push_str(s);
            }
            if r.font.style == FontStyle::Italic {
                italic.push_str(s);
            }
            at += r.len;
        }
        (bold, italic)
    });
    assert_eq!((bold.as_str(), italic.as_str()), ("bold", "italic"));
    assert_eq!(t.markdown(), SAMPLE, "load then save without edits is byte-identical");
}

#[test]
fn caret_moves_across_blocks_of_different_sizes() {
    let mut t = T::open(SAMPLE);
    // Title 36 px: Noop advance 21.6 px. Offset 4 -> x = 86.4 from the column edge.
    t.set_caret(0, 4);
    let x0 = t.caret_x();
    t.press("down");
    assert_eq!(t.caret(), (1, 7), "heading 2 20 px (12/char): nearest to 86.4 is offset 7 (84.0)");
    t.press("down");
    assert_eq!(t.caret(), (2, 8), "paragraph 17 px (10.2/char): nearest to 86.4 is offset 8 (81.6)");
    let row_len = t.with(|v| v.shared.borrow().placed(v.editor.doc.blocks[2].id).unwrap().layout.rows[0].end);
    t.press("down");
    let (ix, off) = t.caret();
    assert_eq!(ix, 2, "second visual row of the wrapped paragraph");
    assert_eq!(off, row_len + 8, "same goal x on the next row");
    t.press("down");
    assert_eq!(t.caret(), (3, 6), "list item text starts 28 px in: (86.4-28)/10.2 -> 6");
    t.press("up up up up");
    assert_eq!(t.caret(), (0, 4), "goal x survives the trip through four blocks");
    assert_eq!(t.caret_x(), x0);

    // Left/right cross block boundaries.
    t.set_caret(1, 0);
    t.press("left");
    assert_eq!(t.caret(), (0, "Field Notes".len()));
    t.press("right");
    assert_eq!(t.caret(), (1, 0));
    // Up from the first row of the first block goes to its start; down from the last to its end.
    t.set_caret(0, 3);
    t.press("up");
    assert_eq!(t.caret(), (0, 0));
}

#[test]
fn typing_through_the_input_handler_and_enter_backspace() {
    let mut t = T::open(SAMPLE);
    let para = t.text(2);
    t.set_caret(2, para.len());
    // Keystrokes carrying characters reach EntityInputHandler::replace_text_in_range.
    t.input("Hi!");
    assert_eq!(t.text(2), format!("{para}Hi!"));
    // A platform commit (as from WM_CHAR / IME) through ElementInputHandler.
    let (entity, bounds) = (t.entity(), t.input_bounds());
    t.cx.update_window(t.win.into(), |_, window, cx| {
        TestInput::new(ElementInputHandler::new(bounds, entity), window).commit_text(" there", cx);
    })
    .unwrap();
    assert_eq!(t.text(2), format!("{para}Hi! there"));

    let n = t.with(|v| v.editor.doc.blocks.len());
    t.press("enter");
    assert_eq!(t.with(|v| v.editor.doc.blocks.len()), n + 1, "Enter splits");
    assert_eq!(t.caret(), (3, 0));
    t.input("New");
    assert_eq!(t.text(3), "New");
    t.press("backspace backspace backspace");
    assert_eq!(t.text(3), "");
    t.press("backspace");
    assert_eq!(t.with(|v| v.editor.doc.blocks.len()), n, "Backspace at a block start merges");
    assert_eq!(t.caret(), (2, format!("{para}Hi! there").len()));

    // Enter in the middle of a heading, then Backspace, restores it.
    t.set_caret(1, 4);
    t.press("enter");
    assert_eq!((t.text(1), t.text(2)), ("Read".to_string(), "ing".to_string()));
    t.press("backspace");
    assert_eq!(t.text(1), "Reading");
}

#[test]
fn bold_toggle_on_a_selection_then_undo_redo() {
    let mut t = T::open(SAMPLE);
    t.set_caret(2, 2);
    t.press("shift-right shift-right shift-right shift-right shift-right shift-right shift-right shift-right shift-right");
    assert_eq!(t.with(|v| v.editor.selected_text()), "paragraph");
    t.press("ctrl-b");
    assert!(t.with(|v| v.editor.active_state().marks.contains(Marks::BOLD)), "toolbar state reports bold");
    let bolded = SAMPLE.replace("A paragraph", "A **paragraph**");
    assert_eq!(t.markdown(), bolded);
    t.press("ctrl-z");
    assert_eq!(t.markdown(), SAMPLE, "undo restores the original bytes");
    t.press("ctrl-y");
    assert_eq!(t.markdown(), bolded);

    // Paragraph styles and lists through the Word-like keymap.
    t.set_caret(2, 0);
    t.press("ctrl-alt-1");
    assert_eq!(t.with(|v| v.editor.doc.blocks[2].kind.clone()), BlockKind::Heading(1));
    t.press("ctrl-alt-0 ctrl-shift-8");
    assert!(t.with(|v| matches!(v.editor.doc.blocks[2].path.last(), Some(Container::Item(_)))));
    t.press("ctrl-z ctrl-z ctrl-z");
    assert_eq!(t.markdown(), bolded);
}

#[test]
fn ime_composition_is_one_undo_step() {
    let mut t = T::open(SAMPLE);
    t.set_caret(1, 7);
    let (entity, bounds) = (t.entity(), t.input_bounds());
    let marked = t
        .cx
        .update_window(t.win.into(), |_, window, cx| {
            let mut ime = TestInput::new(ElementInputHandler::new(bounds, entity), window);
            ime.compose_text(None, "ni", Some(2..2), cx);
            let m1 = ime.marked_text_range(cx);
            ime.compose_text(None, "\u{4f60}", Some(1..1), cx);
            ime.commit_text("\u{4f60}\u{597d}", cx);
            (m1, ime.marked_text_range(cx))
        })
        .unwrap();
    assert_eq!(marked, (Some(7..9), None), "preedit is marked in leaf-local UTF-16, then cleared");
    assert_eq!(t.text(1), "Reading\u{4f60}\u{597d}");
    t.press("ctrl-z");
    assert_eq!(t.text(1), "Reading", "the whole composition undoes at once");
}

#[test]
fn mouse_clicks_hit_test_into_blocks() {
    let mut t = T::open(SAMPLE);
    let target = |t: &mut T, ix: usize, offset: usize| {
        t.with(|v| {
            let sh = v.shared.borrow();
            let p = sh.visible.iter().find(|p| p.ix == ix).unwrap();
            let l = &p.layout;
            let c = l.position(offset, v.affinity);
            point(p.origin.x + l.text_origin.x + c.x + px(1.), p.origin.y + l.text_origin.y + c.y + l.m.line_height / 2.)
        })
    };
    let pos = target(&mut t, 1, 3);
    let mut vcx = VisualTestContext::from_window(t.win.into(), &t.cx);
    vcx.simulate_click(pos, Modifiers::default());
    assert_eq!(t.caret(), (1, 3));
    let pos = target(&mut t, 4, 2);
    let mut vcx = VisualTestContext::from_window(t.win.into(), &t.cx);
    vcx.simulate_click(pos, Modifiers::default());
    assert_eq!(t.caret(), (4, 2));
}

#[test]
fn a_footnote_is_written_and_its_number_goes_there_and_back() {
    let mut t = T::open("One two.\n");
    t.set_caret(0, 3);
    t.press("ctrl-alt-f");
    assert_eq!(t.caret(), (1, 0), "in the new note");
    t.input("Seneca.");
    t.frame();
    assert_eq!(t.markdown(), "One[^1] two.\n\n[^1]: Seneca.\n");
    let targets = t.with(|v| {
        // The space the number is in is as long as the mark, so every offset is where it was.
        let sh = v.shared.borrow();
        assert!(sh.visible.iter().zip(&v.editor.doc.blocks).all(|(p, b)| p.layout.text.len() == b.inline.len()));
        let mark = sh.visible[0].layout.text.find('\u{2004}').expect("room for the number");
        let at = |ix: usize, offset: usize| {
            let p = &sh.visible[ix];
            let c = p.layout.position(offset, v.affinity);
            point(p.origin.x + p.layout.text_origin.x + c.x, p.origin.y + p.layout.text_origin.y + c.y + px(8.))
        };
        let (number, note) = (at(0, mark), at(1, 0));
        [point(number.x + px(1.), number.y), point(note.x - px(20.), note.y)]
    });
    for (pos, expected) in [(targets[0], (1, "Seneca.".len())), (targets[1], (0, "One\u{fffc}".len()))] {
        let mut vcx = VisualTestContext::from_window(t.win.into(), &t.cx);
        vcx.simulate_click(pos, Modifiers::default());
        assert_eq!(t.caret(), expected);
    }
    // Enter at the end of a note goes back to the text; Ctrl+End is the end of the text, and then of the notes.
    t.press("ctrl-end ctrl-end");
    assert_eq!(t.caret(), (1, "Seneca.".len()));
    t.press("enter");
    assert_eq!(t.caret().0, 0);
    t.press("backspace");
    assert_eq!(t.markdown(), "One two.\n");
    t.press("ctrl-z");
    assert_eq!(t.markdown(), "One[^1] two.\n\n[^1]: Seneca.\n");
}

#[test]
fn long_documents_lay_out_only_visible_blocks() {
    let md: String = (0..3000).map(|i| format!("Paragraph {i} with a few words of text.\n\n")).collect();
    let started = Instant::now();
    let mut t = T::open(&md);
    let first_frame = started.elapsed();
    let (visible, shaped) = t.with(|v| (v.shared.borrow().visible.len(), v.shared.borrow().shaped));
    assert!(visible < 30, "visible blocks: {visible}");
    assert!(shaped < 40, "shaped on first frame: {shaped}");

    // Scrolling far down shapes only what comes into view.
    t.with(|v| {
        let first = v.editor.doc.blocks[0].id;
        v.shared.borrow_mut().scroll = Some(cb_ui_richtext::ScrollAnchor { block: first, offset: px(90_000.) });
    });
    t.frame();
    let (first_ix, shaped2) = t.with(|v| (v.shared.borrow().visible[0].ix, v.shared.borrow().shaped));
    assert!(first_ix > 1000, "anchor normalized deep into the document: {first_ix}");
    assert!(shaped2 - shaped < 2600, "normalizing walks block heights once: {}", shaped2 - shaped);

    // Typing at the end autoscrolls; the caret block is placed.
    t.set_caret(2999, 0);
    t.input("X");
    let placed = t.with(|v| v.shared.borrow().placed(v.editor.doc.blocks[2999].id).is_some());
    assert!(placed, "caret block is laid out after a far jump");
    let started = Instant::now();
    t.input("Y");
    let keystroke = started.elapsed();
    eprintln!("3000 blocks (debug, Noop text): first frame {first_frame:?}; one keystroke + frame {keystroke:?}");
    assert_eq!(t.text(2999), "XYParagraph 2999 with a few words of text.");
}

/// Real DirectWrite shaping without showing anything: gpui's Windows platform object creates
/// only a hidden, zero-size tool window (no WS_VISIBLE); all windows here are TestPlatform's.
#[cfg(windows)]
#[test]
fn real_directwrite_shaping() {
    let text_system = gpui_platform::current_platform(false).text_system();
    let cx = TestAppContext::build_with_text_system(gpui_kit::TestDispatcher::new(0), None, text_system);
    let mut t = T::open_in(cx, SAMPLE);
    let (widths, rows, sizes) = t.with(|v| {
        let sh = v.shared.borrow();
        let w: Vec<f32> = sh.visible.iter().map(|p| p.layout.first_wrapped().unwrap().unwrapped_layout.width.as_f32()).collect();
        let r: Vec<usize> = sh.visible.iter().map(|p| p.layout.rows.len()).collect();
        let s: Vec<f32> = sh.visible.iter().map(|p| p.layout.m.font_size.as_f32()).collect();
        (w, r, s)
    });
    eprintln!("DirectWrite widths {widths:?} rows {rows:?} sizes {sizes:?}");
    let noop_title = 0.6 * 36. * "Field Notes".len() as f32;
    assert!((widths[0] - noop_title).abs() > 1.0, "real glyph advances, not the Noop 0.6 em");
    assert!(widths[2] > 680.0, "unwrapped paragraph is wider than the column");
    assert!(rows[2] >= 2, "the paragraph wraps with real metrics");
    let row_widths: Vec<f32> = t.with(|v| {
        let sh = v.shared.borrow();
        let l = &sh.visible[2].layout;
        (0..l.rows.len()).map(|r| l.x_for(r, l.rows[r].end).as_f32()).collect()
    });
    eprintln!("DirectWrite paragraph row widths {row_widths:?}");
    assert!(row_widths.iter().all(|w| *w <= 680.5), "every visual row fits the 680 px column");
    t.set_caret(0, 4);
    t.press("down down");
    let (ix, off) = t.caret();
    assert_eq!(ix, 2);
    assert!(off > 0 && off < 20, "landed near the same x in the 17 px paragraph: {off}");
    t.input("Z");
    assert!(t.text(2).contains('Z'));
}

/// Timing probe (run in release): `cargo test --release --test view perf -- --ignored --nocapture`.
/// ~100k words, real DirectWrite shaping, TestPlatform window (no rasterization).
#[cfg(windows)]
#[test]
#[ignore]
fn perf_long_document_directwrite() {
    use cb_richtext::markdown;
    let para = "The commonplace book gathers what we read and what we make of it, one careful paragraph at a time, with quotations, notes and second thoughts kept close at hand for writing.";
    let md: String = (0..3000).map(|i| if i % 25 == 0 { format!("## Section {i}\n\n") } else { format!("{para} ({i})\n\n") }).collect();
    let words = md.split_whitespace().count();
    let t0 = Instant::now();
    let doc = markdown::parse(&md);
    let parse = t0.elapsed();
    let t0 = Instant::now();
    let out = markdown::serialize(&doc);
    let save_clean = t0.elapsed();
    assert_eq!(out, md);

    let text_system = gpui_platform::current_platform(false).text_system();
    let cx = TestAppContext::build_with_text_system(gpui_kit::TestDispatcher::new(0), None, text_system);
    let t0 = Instant::now();
    let mut t = T::open_in(cx, &md);
    let open = t0.elapsed();
    t.set_caret(1500, 40);
    let mut samples = Vec::new();
    for _ in 0..60 {
        let t0 = Instant::now();
        t.input("a");
        samples.push(t0.elapsed());
    }
    samples.sort();
    let median = samples[samples.len() / 2];
    let p95 = samples[samples.len() * 95 / 100];
    let t0 = Instant::now();
    t.press("enter");
    let enter = t0.elapsed();
    let t0 = Instant::now();
    t.press("backspace");
    let merge = t0.elapsed();
    let t0 = Instant::now();
    let saved = t.markdown();
    let save_dirty = t0.elapsed();
    let shaped = t.with(|v| v.shared.borrow().shaped);
    eprintln!(
        "words={words} blocks=3000 parse={parse:?} save_clean={save_clean:?} open+first_frame={open:?} \
         keystroke(input+2 frames) median={median:?} p95={p95:?} enter={enter:?} backspace_merge={merge:?} \
         save_after_edit={save_dirty:?} blocks_shaped_total={shaped} saved_len={}",
        saved.len()
    );
}

/// D13 (§7.2): a long hard line shaped in fixed segments and wrapped by our port of gpui's rule
/// has exactly the rows, x positions and hit-testing of one whole-line `shape_text`, with real
/// DirectWrite shaping, across random edits (typing, deleting, marks) laid out incrementally from
/// the previous layout. Each edit re-shapes at most two segments, even when the re-wrap cascades
/// through the rest of the paragraph.
#[cfg(windows)]
#[test]
fn segmented_layout_matches_whole_line_layout() {
    use cb_ui_richtext::layout::{BlockLayout, SEGMENT_MIN_LINE, layout_block_with};
    use std::rc::Rc;
    let mut seed = 0x2545F4914F6CDD1Du64;
    let mut rnd = move |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    const WORDS: [&str; 24] = [
        "the", "commonplace", "book", "keeps", "a", "quotation", "beside", "its", "source,", "and",
        "writers", "return", "to", "it", "often;", "Montaigne", "\"quoted\"", "(aside)", "well-known",
        "either/or", "\u{2014}", "na\u{EF}ve", "\u{201C}curly\u{201D}", "Ren\u{E9}e\u{2019}s",
    ];
    let mut md = String::from("# Long\n\n");
    for i in 0..5_000 {
        let w = WORDS[rnd(WORDS.len())];
        match i % 37 {
            5 => md.push_str(&format!("**{w}**")),
            19 => md.push_str(&format!("*{w}*")),
            _ => md.push_str(w),
        }
        md.push(' ');
    }
    md.push_str("end.\n");
    let text_system = gpui_platform::current_platform(false).text_system();
    let cx = TestAppContext::build_with_text_system(gpui_kit::TestDispatcher::new(0), None, text_system);
    let mut t = T::open_in(cx, &md);
    let win = t.win;
    let mut prev: Option<Rc<BlockLayout>> = None;
    let mut reuse = Vec::new();
    let mut ties: Vec<(usize, String, f32, String)> = Vec::new();
    let rounds: usize = std::env::var("SEG_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(60);
    for round in 0..rounds {
        if round > 0 {
            let len = t.text(1).len();
            let mut at = 1 + rnd(len - 2);
            t.with(|v| {
                let text = v.editor.doc.blocks[1].inline.text.clone();
                while !text.is_char_boundary(at) {
                    at -= 1;
                }
                let id = v.editor.doc.blocks[1].id;
                let now = Instant::now();
                v.editor.set_selection(Selection::caret(Position { block: id, offset: at }));
                match round % 4 {
                    0 | 1 => v.editor.insert_text(["word ", "x", " ", "longerword "][round % 4 + (round / 4) % 2 * 2], now),
                    2 => {
                        for _ in 0..3 {
                            v.editor.delete_backward(now);
                        }
                    }
                    _ => {
                        let mut end = (at + 12).min(text.len());
                        while !text.is_char_boundary(end) {
                            end -= 1;
                        }
                        v.editor.set_selection(Selection {
                            anchor: Position { block: id, offset: at },
                            head: Position { block: id, offset: end },
                        });
                        v.editor.toggle_mark(Marks::BOLD, now);
                    }
                }
            });
        }
        let (whole, seg, fresh) = t
            .cx
            .update_window(win.into(), |root, window, cx| {
                let view = root.downcast::<RichTextView>().unwrap();
                let v = view.read(cx);
                let b = &v.editor.doc.blocks[1];
                assert!(b.inline.text.len() > SEGMENT_MIN_LINE);
                // Alternate between the Studio column and a narrow one.
                let w = if round % 3 == 2 { px(420.) } else { px(680.) };
                let whole = layout_block_with(b, w, &v.typography, &v.palette, window, None, false);
                let seg = layout_block_with(b, w, &v.typography, &v.palette, window, prev.as_deref(), true);
                let fresh = layout_block_with(b, w, &v.typography, &v.palette, window, None, true);
                (whole, seg, fresh)
            })
            .unwrap();
        use cb_ui_richtext::layout::Piece;
        let segs = |l: &BlockLayout| -> Vec<std::sync::Arc<gpui_kit::LineLayout>> {
            l.pieces.iter().flat_map(|p| match p { Piece::Long(ll) => ll.segs.iter().map(|s| s.layout.clone()).collect(), _ => vec![] }).collect()
        };
        assert!(matches!(whole.pieces.as_slice(), [Piece::Wrapped(_)]));
        assert!(segs(&seg).len() > 10, "segmented: {} segments", segs(&seg).len());
        let key = |l: &BlockLayout| l.rows.iter().map(|r| (r.start, r.end, r.last_in_line, r.y)).collect::<Vec<_>>();
        let wrap = (whole.width - whole.m.indent).as_f32();
        // Rows are identical, except after a tie: a row whose width (trailing space included) is
        // within 0.05 px of the wrap width, where one layout keeps the next word and the other
        // wraps it (gpui's own f32 x at 100,000+ px along a line resolves only 1/64 px). After a
        // tie, rows may differ until both start a row at the same offset again.
        let mut check = |l: &BlockLayout, whole: &BlockLayout, label: &str| {
            let (a, b) = (&l.rows, &whole.rows);
            let (mut i, mut j) = (0, 0);
            while i < a.len() && j < b.len() {
                if (a[i].start, a[i].end, a[i].last_in_line) == (b[j].start, b[j].end, b[j].last_in_line) {
                    i += 1;
                    j += 1;
                    continue;
                }
                assert_eq!(a[i].start, b[j].start, "round {round} {label}: rows diverge without a common start");
                let w = if a[i].end > b[j].end { l.x_for(i, a[i].end) } else { whole.x_for(j, b[j].end) }.as_f32();
                assert!((w - wrap).abs() < 0.05, "round {round} {label}: row {i} differs and is not a tie (longer row {w} px): {:?} vs {:?}",
                    &l.text[a[i].start..a[i].end], &whole.text[b[j].start..b[j].end]);
                let at = l.text[a[i].start..a[i].end.min(b[j].end)].to_string();
                if !ties.iter().any(|(_, lb, _, t)| lb == label && *t == at) {
                    ties.push((round, label.to_string(), w, at));
                }
                i += 1;
                j += 1;
                while i < a.len() && j < b.len() && a[i].start != b[j].start {
                    if a[i].start < b[j].start { i += 1 } else { j += 1 }
                }
            }
        };
        check(&seg, &whole, "incremental vs gpui");
        check(&fresh, &whole, "fresh vs gpui");
        // The segmented layout does not depend on its segmentation history.
        check(&seg, &fresh, "incremental vs fresh");
        let exact = key(&seg) == key(&whole);
        for (r, row) in seg.rows.iter().enumerate().filter(|_| exact) {
            // Geometry agrees too: x of each row end, and hit-testing back to the same offset.
            let a = seg.x_for(r, row.end).as_f32();
            let b = whole.x_for(r, row.end).as_f32();
            assert!((a - b).abs() < 0.05, "round {round} row {r}: {a} vs {b}");
            let mut mid = (row.start + row.end) / 2;
            while !seg.text.is_char_boundary(mid) {
                mid -= 1;
            }
            let xm = seg.x_for(r, mid);
            let (hs, hw) = (seg.offset_at(r, xm).0, whole.offset_at(r, whole.x_for(r, mid)).0);
            assert_eq!(hs, hw, "round {round} row {r} hit-test at {mid} (got {hs} / {hw}) x {xm:?} / {:?}: {:?} around {:?}", whole.x_for(r, mid), &seg.text[row.start..row.end], &seg.text[mid.saturating_sub(6)..mid + 6]);
        }
        if let Some(p) = &prev {
            let old = segs(p);
            let new = segs(&seg);
            let hits = new.iter().filter(|n| old.iter().any(|o| std::sync::Arc::ptr_eq(o, n))).count();
            reuse.push((new.len(), new.len() - hits));
        }
        prev = Some(Rc::new(seg));
    }
    eprintln!("segments per layout / re-shaped after each edit: {reuse:?}");
    eprintln!("distinct tie flips (first round, comparison, longer row width, row): {ties:?}");
    assert!(ties.iter().all(|t| !t.1.starts_with("incremental vs fresh")), "segmentation history changed the rows: {ties:?}");
    // Ties with gpui's f32 whole line are rare: at most one distinct row per 100 rounds.
    assert!(ties.len() * 100 <= rounds.max(100) * 2, "{ties:?}");
    // Every edit touches one 12-byte range, so it re-shapes at most two segments, however far
    // the re-wrap cascades; the rest are the held layouts (gpui cache hits).
    assert!(reuse.iter().all(|(_, changed)| *changed <= 2), "{reuse:?}");
}

#[test]
fn a_screen_reader_is_given_the_whole_text_as_it_changes() {
    let mut t = T::open("One paragraph.\n\nAnother one.\n");
    VisualTestContext::from_window(t.win.into(), &t.cx).simulate_accessibility_activation();
    let tree = |t: &mut T| {
        t.frame();
        t.cx.update_window(t.win.into(), |_, window, _| window.debug_a11y_tree_json()).unwrap().expect("a tree")
    };
    assert!(tree(&mut t).contains("One paragraph.\\nAnother one."));
    // Made once while the text stays the same, and again once it changed.
    assert!(tree(&mut t).contains("One paragraph.\\nAnother one."));
    t.set_caret(0, 0);
    t.input("Yes. ");
    assert!(tree(&mut t).contains("Yes. One paragraph.\\nAnother one."));
}

#[test]
fn a_text_that_can_only_be_read_stays_as_it_is() {
    let mut t = T::open(SAMPLE);
    let before = t.with(|v| {
        v.read_only = true;
        v.editor.to_markdown()
    });
    for select in [false, true] {
        t.set_caret(2, 5);
        if select {
            t.press("shift-right shift-right");
        }
        for key in [
            "backspace", "delete", "enter", "shift-enter", "ctrl-b", "ctrl-i", "ctrl-u", "tab", "shift-tab", "ctrl-z", "ctrl-y",
            "ctrl-alt-1", "ctrl-shift-8",
        ] {
            t.press(key);
            assert_eq!(t.with(|v| v.editor.to_markdown()), before, "{key}");
        }
    }
    t.with(|v| v.read_only = false);
    t.press("backspace");
    assert_ne!(t.with(|v| v.editor.to_markdown()), before);
}

#[test]
fn a_paragraph_gets_the_time_at_which_it_was_begun() {
    use cb_richtext::{Video, VideoTime};
    let mut t = T::open("One.\n");
    let asked = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = asked.clone();
    t.with(|v| {
        v.watched = Some(std::rc::Rc::new(move |_| {
            count.set(count.get() + 1);
            Some(VideoTime::new(60 * count.get(), Video::YouTube("aqz-KE-bpKQ".into()), "Big Buck Bunny"))
        }))
    });
    let times = |t: &mut T| t.with(|v| v.editor.doc.blocks.iter().map(|b| b.times.iter().map(|t| t.secs).collect()).collect::<Vec<Vec<u32>>>());
    t.press("ctrl-end");
    t.input(" More.");
    assert_eq!((asked.get(), times(&mut t)), (0, vec![vec![]]), "nobody asks while a paragraph goes on");
    t.press("enter");
    t.input("T");
    t.input("wo");
    assert_eq!((asked.get(), times(&mut t)), (1, vec![vec![], vec![60]]));
    // The same for letters that are put together, of which the last are accepted at once.
    t.press("enter");
    let view = t.entity();
    let put_together = |t: &mut T, all: &[&str]| {
        let (last, before) = all.split_last().unwrap();
        for text in before {
            t.cx.update_window(t.win.into(), |_, window, cx| {
                view.update(cx, |v, cx| gpui_kit::EntityInputHandler::replace_and_mark_text_in_range(v, None, text, None, window, cx));
            })
            .unwrap();
        }
        t.cx.update_window(t.win.into(), |_, window, cx| {
            view.update(cx, |v, cx| gpui_kit::EntityInputHandler::replace_text_in_range(v, None, last, window, cx));
        })
        .unwrap();
    };
    put_together(&mut t, &["n", "\u{306b}", "\u{306b}h", "\u{65e5}\u{672c}"]);
    assert_eq!((asked.get(), times(&mut t)), (2, vec![vec![], vec![60], vec![120]]));
    // It is asked again as long as there is no letter among them.
    t.press("ctrl-z");
    assert_eq!(times(&mut t), [vec![], vec![60], vec![]]);
    asked.set(1);
    put_together(&mut t, &["\u{300c}", "\u{300c}n", "\u{300c}\u{306b}", "\u{300c}\u{65e5}\u{672c}"]);
    assert_eq!((asked.get(), times(&mut t)), (3, vec![vec![], vec![60], vec![180]]));
    t.press("ctrl-z");
    asked.set(1);
    t.input("three");
    // Bullets have theirs too.
    t.press("enter ctrl-shift-8");
    t.input("a");
    t.press("enter");
    t.input("b");
    assert_eq!(times(&mut t), [vec![], vec![60], vec![120], vec![180], vec![240]]);
    // And it all comes back from the file.
    let file = t.with(|v| v.save_markdown());
    let mut again = T::open(&file);
    assert_eq!(times(&mut again), [vec![], vec![60], vec![120], vec![180], vec![240]]);
}

#[test]
fn the_margin_has_room_for_what_stands_in_it() {
    let mut t = T::open(SAMPLE);
    t.with(|v| v.typography.measure = 100_000.);
    t.frame();
    let free = |t: &mut T| {
        t.with(|v| {
            let shared = v.shared.borrow();
            let (page, first) = (shared.bounds.unwrap(), &shared.visible[0]);
            let right = f32::from(page.right() - first.origin.x - shared.column_width.unwrap());
            (right, v.room_beside(f32::from(page.size.width)))
        })
    };
    let (before, _) = free(&mut t);
    t.with(|v| v.least_margin = before + 40.);
    t.frame();
    let (after, says) = free(&mut t);
    assert!((after - before - 40.).abs() < 1., "{before} {after}");
    assert!((after - says).abs() < 1., "{after} {says}");
}

#[test]
fn a_premise_is_numbered_referred_to_and_gone_to() {
    let mut t = T::open("From this it follows.\n\nEvery hole has a host.\n\nNo host is a hole.\n");
    let at = |t: &mut T, ix: usize| t.with(|v| v.editor.doc.blocks[ix].kind.is_premise());
    t.set_caret(1, 0);
    t.press("ctrl-shift-6");
    t.set_caret(2, 0);
    t.press("ctrl-shift-6");
    assert!(!at(&mut t, 0) && at(&mut t, 1) && at(&mut t, 2));
    t.set_caret(0, 4);
    for c in ["(", "2", ")"] {
        t.input(c);
    }
    assert!(t.with(|v| v.editor.doc.blocks[0].text().contains('\u{fffc}')), "it refers to the premise");
    t.press("ctrl-a");
    let copied = t.with(|v| v.editor.selected_plain());
    assert!(copied.contains("From(2) this") && copied.contains("(1) Every hole") && copied.contains("(2) No host"), "{copied}");
    t.frame();
    let target = t.with(|v| {
        let label = v.editor.doc.blocks[2].premise_label().map(str::to_owned).expect("a premise");
        v.editor.premise_of(&label).map(|p| p.block)
    });
    let (x, y) = t.with(|v| {
        let sh = v.shared.borrow();
        let placed = sh.placed(v.editor.doc.blocks[0].id).expect("on the page");
        let l = &placed.layout;
        let p = placed.origin + l.text_origin + l.position(4, cb_richtext::Affinity::Downstream);
        (p.x + px(3.), p.y + l.m.line_height / 2.)
    });
    let mut vcx = VisualTestContext::from_window(t.win.into(), &t.cx);
    vcx.simulate_click(point(x, y), Modifiers::default());
    assert_eq!(t.with(|v| Some(v.editor.selection().head.block)), target, "a click goes to the premise");
}

#[test]
fn gaps_are_marked_and_gone_through() {
    let mut t = T::open("One two.\n\nThree.\n");
    assert!(!t.with(|v| v.has_gaps()));
    t.set_caret(1, 5);
    t.press("ctrl-shift-g");
    assert_eq!(t.with(|v| v.save_markdown()), "One two.\n\nThree[?].\n");
    t.input("why?");
    assert_eq!(t.with(|v| v.save_markdown()), "One two.\n\nThree[?why?].\n");
    t.press("ctrl-shift-g");
    t.input(" More");
    assert!(t.with(|v| v.save_markdown()).contains("[?why?] More."));
    t.press("ctrl-home ctrl-g");
    assert_eq!(t.with(|v| v.editor.selected_text()), "[?why?]");
    t.frame();
}

#[test]
fn a_word_is_followed_and_left_again() {
    let filler = "Nothing of the kind is said in this paragraph, which goes on for a while.\n\n".repeat(40);
    let md = format!("## First\n\nA substance lasts.\n\n{filler}## Second\n\n{filler}Of substances there are many.\n\n## Third\n\nEnd.\n");
    let mut t = T::open(&md);
    t.with(|v| v.is_essay = true);
    let shown = |t: &mut T| {
        t.frame();
        t.with(|v| {
            let sh = v.shared.borrow();
            let on_page = v.editor.doc.blocks.iter().filter(|b| sh.placed(b.id).is_some());
            on_page.map(|b| b.text().to_owned()).collect::<Vec<_>>()
        })
    };
    t.set_caret(1, 4);
    t.press("ctrl-shift-f");
    assert_eq!(t.with(|v| v.followed().map(str::to_owned)).as_deref(), Some("substance"));
    assert_eq!(shown(&mut t), ["First", "A substance lasts.", "Second", "Of substances there are many."]);
    // Nothing is written meanwhile.
    t.input("x");
    t.press("backspace");
    assert_eq!(t.with(|v| v.save_markdown()), md);
    t.press("down");
    assert_eq!(t.with(|v| v.editor.selected_text()), "substances");
    t.press("escape");
    assert_eq!(t.with(|v| (v.followed().is_some(), v.editor.selection().head.offset)), (false, 4), "back where it began");
    assert!(shown(&mut t).len() > 4);

    t.press("ctrl-shift-f down enter");
    assert!(t.with(|v| v.followed().is_none()));
    let here = t.with(|v| v.editor.caret_paragraph().1);
    assert_eq!(here, "Of substances there are many.");
    assert!(shown(&mut t).contains(&here), "it is on the page");
    t.input("x");
    assert!(t.with(|v| v.save_markdown()).contains("Of xsubstances"));
    // Between words there is nothing to follow.
    t.set_caret(1, 0);
    t.press("ctrl-shift-f");
    assert!(t.with(|v| v.followed().is_none()), "\"A\" says nothing");
}
