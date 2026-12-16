//! Adversarial tests from the correctness review of docs/design/richtext-editor.md.
//!
//! Each test targets a place where the design (not only the probe) is weak. They are expected to
//! FAIL against the probe as written; each failure message names the design section to fix.
//!
//! Run: CARGO_TARGET_DIR=<probe>/target cargo test -j 12 --test adversarial

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::Instant;

use gpui_kit::test::{TestInput, TestWindowExt as _};
use gpui_kit::{
    AppContext as _, Bounds, ElementInputHandler, Entity, FocusHandle, Focusable as _, Modifiers, Pixels,
    TestAppContext, VisualTestContext, WindowHandle, point, px, size,
};
use pulldown_cmark::{Event, Parser, Tag};
use richtext_probe::doc::{Block, BlockKind, Container, Editor, Inline, Position, Selection, markdown};
use richtext_probe::view::{RichTextView, keymap};

fn caret(ed: &mut Editor, ix: usize, offset: usize) {
    let id = ed.doc.blocks[ix].id;
    ed.set_selection(Selection::caret(Position { block: id, offset }));
}

fn select(ed: &mut Editor, from: (usize, usize), to: (usize, usize)) {
    let a = Position { block: ed.doc.blocks[from.0].id, offset: from.1 };
    let h = Position { block: ed.doc.blocks[to.0].id, offset: to.1 };
    ed.set_selection(Selection { anchor: a, head: h });
}

fn describe(blocks: &[&Block]) -> String {
    blocks.iter().map(|b| format!("  {:?} path={:?} text={:?}\n", b.kind, b.path, b.inline.text)).collect()
}

fn blockquote_count(md: &str) -> usize {
    Parser::new_ext(md, markdown::options()).filter(|e| matches!(e, Event::Start(Tag::BlockQuote(_)))).count()
}

// -------------------------------------------------------------------------------------------------
// 1. Codec: the app's own citation syntax is escaped on every edit (§6.3 "escape [ ] everywhere").
//    DESIGN.md F4 inserts `[@key]`; reconcile and export read `[@key]` from the saved text.
// -------------------------------------------------------------------------------------------------
#[test]
fn pandoc_citation_keys_survive_editing_their_paragraph() {
    let now = Instant::now();
    let mut ed = Editor::from_markdown("As Seneca wrote [@seneca-letters-13], time is short.\n");
    caret(&mut ed, 0, "As Seneca".len());
    ed.insert_text(" once", now);
    let md = ed.to_markdown();
    assert!(md.contains("[@seneca-letters-13]"), "typing in a paragraph rewrote its citation key: {md:?}");

    // The Book's "citation key only" insert (F4, Ctrl+Enter) into an existing paragraph.
    let mut ed = Editor::from_markdown("Time is short.\n");
    let at = Position { block: ed.doc.blocks[0].id, offset: "Time is short".len() };
    ed.insert_inline_at(at, Inline::plain(" [@seneca-letters-13]"), now);
    let md = ed.to_markdown();
    assert!(md.contains("[@seneca-letters-13]"), "a Book citation insert is saved escaped: {md:?}");
}

// -------------------------------------------------------------------------------------------------
// 2. Editing semantics: Delete/Backspace at a block edge merge text into a neighbouring Raw block
//    (§8.3 rule 5 does not exempt Raw/Code; D7 promises verbatim preservation).
// -------------------------------------------------------------------------------------------------
#[test]
fn delete_and_backspace_next_to_a_table_keep_the_table() {
    let now = Instant::now();
    let table = "| a | b |\n|---|---|\n| 1 | 2 |";
    let src = format!("Intro\n\n{table}\n\nSee **this** [link](https://u.example).\n");

    // Delete at the end of the paragraph above the table.
    let mut ed = Editor::from_markdown(&src);
    caret(&mut ed, 0, "Intro".len());
    ed.delete_forward(now);
    let md = ed.to_markdown();
    let back = markdown::parse(&md);
    assert!(
        back.blocks.iter().any(|b| b.kind == BlockKind::Raw && b.text() == table),
        "one Delete at the end of a paragraph turned the table into escaped paragraph text: {md:?}"
    );

    // Backspace at the start of the paragraph below the table.
    let mut ed = Editor::from_markdown(&src);
    caret(&mut ed, 2, 0);
    ed.delete_backward(now);
    let md = ed.to_markdown();
    assert!(
        md.contains("**this** [link](https://u.example)") && markdown::parse(&md).blocks.iter().any(|b| b.text() == table),
        "one Backspace merged a formatted paragraph into the table's source: {md:?}"
    );
}

// -------------------------------------------------------------------------------------------------
// 3. Model: `Container::Quote` has no identity (D3), so two adjacent quotations are one quote once
//    either is rewritten, and a second Book quote inserted after a first joins it (§6.2 separator).
// -------------------------------------------------------------------------------------------------
#[test]
fn adjacent_quotations_stay_separate_blockquotes() {
    let now = Instant::now();
    let src = "> Quote one.\n> \u{2014} Seneca\n\n> Quote two.\n> \u{2014} Marcus\n";
    assert_eq!(blockquote_count(src), 2);
    let mut ed = Editor::from_markdown(src);
    let len = ed.doc.blocks[0].inline.len();
    caret(&mut ed, 0, len);
    ed.insert_text("!", now);
    let md = ed.to_markdown();
    assert_eq!(blockquote_count(&md), 2, "editing one quotation merged it with the next: {md:?}");

    let mut ed = Editor::from_markdown("Intro.\n\n> First quote.\n");
    let at = Position { block: ed.doc.blocks[1].id, offset: ed.doc.blocks[1].inline.len() };
    ed.insert_blocks_at(at, vec![(BlockKind::Paragraph, vec![Container::quote()], Inline::plain("Second quote."))], now);
    let md = ed.to_markdown();
    assert_eq!(blockquote_count(&md), 2, "a second Book quotation was saved inside the first: {md:?}");
}

// -------------------------------------------------------------------------------------------------
// 4. Model invariants (D3, §3.1 I1-I6): structural edits leave leaves whose container path the
//    Markdown cannot express (orphan continuations, stale ancestor copies, a heading in a task
//    item). The editor renders them one way; the file reopens another way. The proptest builder
//    only generates "nice" documents, so G3 is unproven for documents the editor can reach.
// -------------------------------------------------------------------------------------------------
fn file_reopens_as_model(ed: &Editor) -> Result<(), String> {
    let md = ed.to_markdown();
    let back = markdown::parse(&md);
    // Empty top-level paragraphs are dropped on save by design (§6.2).
    let model: Vec<&Block> = ed
        .doc
        .blocks
        .iter()
        .filter(|b| !(b.kind == BlockKind::Paragraph && b.inline.is_empty() && b.path.is_empty()))
        .collect();
    let reopened: Vec<&Block> = back.blocks.iter().collect();
    if model.len() == reopened.len() && model.iter().zip(&reopened).all(|(a, b)| a.same_content(b)) {
        Ok(())
    } else {
        Err(format!("markdown: {md:?}\nmodel:\n{}reopened:\n{}", describe(&model), describe(&reopened)))
    }
}

#[test]
fn structural_edits_keep_model_and_file_in_agreement() {
    let now = Instant::now();
    let mut failures = Vec::new();
    let mut check = |what: &str, ed: &Editor| {
        if let Err(e) = file_reopens_as_model(ed) {
            failures.push(format!("--- {what}\n{e}"));
        }
    };

    let mut ed = Editor::from_markdown("Intro text here\n\n- item one\n\n  continued para\n");
    select(&mut ed, (0, 5), (1, 4));
    ed.delete_backward(now);
    check("cross-block delete from a paragraph into a loose list item (orphan continuation)", &ed);

    let mut ed = Editor::from_markdown("Intro\n\n- parent\n  - child\n");
    select(&mut ed, (0, 5), (1, 6));
    ed.delete_backward(now);
    check("cross-block delete into a parent item (orphan nested item)", &ed);

    let mut ed = Editor::from_markdown("- one\n- two\n  - child\n");
    caret(&mut ed, 1, 0);
    ed.outdent(now);
    check("Shift+Tab on a parent item", &ed);

    let mut ed = Editor::from_markdown("- one\n  - nested\n- two\n");
    select(&mut ed, (0, 0), (2, 3));
    ed.toggle_list(richtext_probe::doc::edit::ListChoice::Numbered, now);
    check("Numbered list on a nested bulleted list (ancestor copies keep the old marker)", &ed);

    let mut ed = Editor::from_markdown("- parent\n  - child item text\n  - sibling\n- next\n");
    let at = Position { block: ed.doc.blocks[1].id, offset: 5 };
    ed.insert_blocks_at(at, vec![(BlockKind::Paragraph, vec![Container::quote()], Inline::plain("Quote."))], now);
    check("Book quote inserted at a caret inside a nested item", &ed);

    let mut ed = Editor::from_markdown("- [ ] task\n");
    caret(&mut ed, 0, 2);
    ed.set_block_kind(BlockKind::Heading(1), now);
    check("Heading 1 on a checklist item", &ed);

    assert!(failures.is_empty(), "{} of 6 structural edits do not round-trip:\n{}", failures.len(), failures.join("\n"));
}

// -------------------------------------------------------------------------------------------------
// 5. IME (§8.4, D10): the marked range is stored as bare UTF-16 offsets "in the caret block". When
//    the caret moves to another block mid-composition (a click), the next commit replaces text at
//    those offsets in the NEW block.
// -------------------------------------------------------------------------------------------------
struct T {
    cx: TestAppContext,
    win: WindowHandle<RichTextView>,
}

impl T {
    fn open(md: &str) -> T {
        let mut cx = TestAppContext::single();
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
    fn with<R>(&mut self, f: impl FnOnce(&mut RichTextView) -> R) -> R {
        self.win.update(&mut self.cx, |v, _, _| f(v)).unwrap()
    }
    fn entity(&mut self) -> Entity<RichTextView> {
        self.win.update(&mut self.cx, |_, _, cx| cx.entity()).unwrap()
    }
    fn bounds(&mut self) -> Bounds<Pixels> {
        self.with(|v| v.shared.borrow().bounds.unwrap())
    }
    fn text(&mut self, ix: usize) -> String {
        self.with(|v| v.editor.doc.blocks[ix].text().to_string())
    }
    fn set_caret(&mut self, ix: usize, offset: usize) {
        self.with(|v| {
            let id = v.editor.doc.blocks[ix].id;
            v.editor.set_selection(Selection::caret(Position { block: id, offset }));
        });
        self.cx.update_window(self.win.into(), |_, window, cx| window.render_frame(cx)).unwrap();
    }
    fn point_at(&mut self, ix: usize, offset: usize) -> gpui_kit::Point<Pixels> {
        self.with(|v| {
            let sh = v.shared.borrow();
            let p = sh.visible.iter().find(|p| p.ix == ix).unwrap();
            let l = &p.layout;
            let c = l.position(offset, v.affinity);
            point(p.origin.x + l.text_origin.x + c.x + px(1.), p.origin.y + l.text_origin.y + c.y + l.m.line_height / 2.)
        })
    }
    fn ime<R>(&mut self, f: impl FnOnce(&mut TestInput, &mut gpui_kit::App) -> R) -> R {
        let (entity, bounds) = (self.entity(), self.bounds());
        self.cx
            .update_window(self.win.into(), |_, window, cx| {
                let mut ime = TestInput::new(ElementInputHandler::new(bounds, entity), window);
                f(&mut ime, cx)
            })
            .unwrap()
    }
}

#[test]
fn ime_preedit_does_not_follow_the_caret_into_another_block() {
    let mut t = T::open("First paragraph\n\nSecond paragraph\n");
    t.set_caret(0, 5);
    t.ime(|ime, cx| ime.compose_text(None, "ka", Some(2..2), cx));
    // The user clicks into the second paragraph while the preedit is still open.
    let p = t.point_at(1, 3);
    let mut vcx = VisualTestContext::from_window(t.win.into(), &t.cx);
    vcx.simulate_click(p, Modifiers::default());
    assert_eq!(t.with(|v| (v.editor.ix(v.editor.selection().head.block), v.editor.selection().head.offset)), (1, 3));
    let marked_after_click = t.ime(|ime, cx| ime.marked_text_range(cx));
    // Then types one character (WM_CHAR arrives as replace_text_in_range(None, ..)).
    t.ime(|ime, cx| ime.commit_text("x", cx));
    let (a, b) = (t.text(0), t.text(1));
    assert!(
        a == "First paragraph" || a == "Firstka paragraph",
        "the abandoned preedit must be committed or cancelled in its own block: {a:?}"
    );
    assert_eq!(
        b, "Secxond paragraph",
        "typed text must go to the click position, not replace the old marked UTF-16 range in the new block \
         (marked range after the click: {marked_after_click:?})"
    );
}

/// The two other IME cases from the review's scratch runs (§8.4), pinned as regressions:
/// composing with the caret on a divider made one stray paragraph per preedit update; an
/// explicit-range replace (as TSF sends) over a cross-block selection inserted without deleting it.
#[test]
fn ime_on_a_divider_and_over_a_cross_block_selection() {
    use gpui_kit::EntityInputHandler as _;
    // (a) Caret on a Rule: three preedit updates, then commit.
    let src = "Intro\n\n---\n\nAfter\n";
    let mut t = T::open(src);
    t.set_caret(1, 0);
    t.ime(|ime, cx| {
        ime.compose_text(None, "k", Some(1..1), cx);
        ime.compose_text(None, "ka", Some(2..2), cx);
        ime.compose_text(None, "\u{304b}", Some(1..1), cx);
        ime.unmark_text(cx);
    });
    let (kinds, md) = t.with(|v| {
        (v.editor.doc.blocks.iter().map(|b| (b.kind.clone(), b.text().to_string())).collect::<Vec<_>>(), v.editor.to_markdown())
    });
    assert_eq!(
        kinds,
        vec![
            (BlockKind::Paragraph, "Intro".to_string()),
            (BlockKind::Rule, String::new()),
            (BlockKind::Paragraph, "\u{304b}".to_string()),
            (BlockKind::Paragraph, "After".to_string()),
        ],
        "one paragraph after the divider, holding the committed text"
    );
    assert_eq!(md, "Intro\n\n---\n\n\u{304b}\n\nAfter\n");
    let restored = t.with(|v| {
        while v.editor.undo() {}
        v.editor.to_markdown()
    });
    assert_eq!(restored, src, "undo-all restores the file");

    // (b) Cross-block selection "Alpha |one" .. "Beta |two"; the platform sees it collapsed at the
    // head (5..5 in "Beta two") and replaces that explicit range.
    let src = "Alpha one\n\nBeta two\n";
    let mut t = T::open(src);
    t.with(|v| {
        let (a, b) = (v.editor.doc.blocks[0].id, v.editor.doc.blocks[1].id);
        v.editor.set_selection(Selection { anchor: Position { block: a, offset: 6 }, head: Position { block: b, offset: 5 } });
    });
    let reported = t.ime(|ime, cx| ime.selected_text_range(cx)).map(|s| s.range);
    assert_eq!(reported, Some(5..5), "a cross-block selection is reported collapsed at the head");
    t.win
        .update(&mut t.cx, |v, window, cx| v.replace_text_in_range(Some(5..5), "X", window, cx))
        .unwrap();
    assert_eq!(t.with(|v| v.editor.to_markdown()), "Alpha Xtwo\n", "the selection is replaced, not kept");
    assert!(t.with(|v| v.editor.undo()));
    assert_eq!(t.with(|v| v.editor.to_markdown()), src);

    // (c) The same selection, composed with an explicit range: the deletion is the first step of
    // the composition's group, so one undo restores both blocks.
    t.with(|v| {
        let (a, b) = (v.editor.doc.blocks[0].id, v.editor.doc.blocks[1].id);
        v.editor.set_selection(Selection { anchor: Position { block: a, offset: 6 }, head: Position { block: b, offset: 5 } });
    });
    t.ime(|ime, cx| {
        ime.compose_text(Some(5..5), "ka", Some(2..2), cx);
        ime.commit_text("\u{304b}", cx);
    });
    assert_eq!(t.with(|v| v.editor.to_markdown()), "Alpha \u{304b}two\n");
    assert!(t.with(|v| v.editor.undo()));
    assert_eq!(t.with(|v| v.editor.to_markdown()), src, "one undo step for delete + composition");
}

// -------------------------------------------------------------------------------------------------
// 6. Crash safety: positions that come from outside the editor (the Margin's stored caret, §4
//    "Mapping", §12.1 `insert_markdown_at`) and ordinary keys reach panicking code paths.
// -------------------------------------------------------------------------------------------------
#[test]
fn stale_positions_and_tab_outside_lists_do_not_panic() {
    let now = Instant::now();
    let mut panics = Vec::new();
    let mut attempt = |name: &str, f: &mut dyn FnMut()| {
        if catch_unwind(AssertUnwindSafe(f)).is_err() {
            panics.push(name.to_string());
        }
    };

    attempt("Book insert at a stored caret whose block was merged away", &mut || {
        let mut ed = Editor::from_markdown("One\n\nTwo\n");
        let stored = Position { block: ed.doc.blocks[1].id, offset: 3 };
        caret(&mut ed, 1, 0);
        ed.delete_backward(now); // the user merges "Two" into "One" before pressing I in the Margin
        ed.insert_inline_at(stored, Inline::plain(" [@k]"), now);
    });
    attempt("Book insert at a stored caret past the end of a shortened block", &mut || {
        let mut ed = Editor::from_markdown("Hello world\n");
        let stored = Position { block: ed.doc.blocks[0].id, offset: 11 };
        caret(&mut ed, 0, 11);
        ed.delete_backward(now);
        ed.delete_backward(now);
        ed.insert_inline_at(stored, Inline::plain(" [@k]"), now);
    });
    attempt("typing at a selection offset inside a UTF-8 character", &mut || {
        let mut ed = Editor::from_markdown("caf\u{e9} au lait\n");
        caret(&mut ed, 0, 4); // set_selection clamps to the block length but not to a char boundary
        ed.insert_text("x", now);
    });
    attempt("Tab in a top-level paragraph (§8.3: not handled outside lists)", &mut || {
        let mut ed = Editor::from_markdown("One\n\nTwo\n");
        caret(&mut ed, 1, 0);
        ed.indent(now);
    });
    assert!(panics.is_empty(), "panicked: {panics:#?}");
}
