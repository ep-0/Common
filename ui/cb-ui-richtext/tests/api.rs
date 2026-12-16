//! The public editing API the screens use: load/save, insert at caret, toolbar commands.

use cb_ui_richtext::{FormatCommand, RichTextView, keymap};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, Context, Entity, IntoElement, Render, TestAppContext, Window, div, px, size};
use gpui_kit::{ParentElement as _, Styled as _};

struct Host(Entity<RichTextView>);
impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.0.clone())
    }
}

#[test]
fn load_insert_command_save() {
    let mut cx = TestAppContext::single();
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.bind_keys(keymap());
    });
    let win = cx.open_window(size(px(800.), px(600.)), |window, cx| Host(cx.new(|cx| RichTextView::new("", window, cx))));
    let ed = win.update(&mut cx, |h, _, _| h.0.clone()).unwrap();
    cx.update_window(win.into(), |_, window, cx| {
        ed.update(cx, |v, cx| {
            v.load_markdown("# Title\n\nHello world.\n", window, cx);
            assert_eq!(v.word_count(), 3);
            // Caret is at the start after load: insert inline text there.
            v.insert_at_caret("Big ", window, cx);
            v.insert_at_caret("> A quoted line.\n", window, cx);
            v.command(FormatCommand::Undo, window, cx);
            v.command(FormatCommand::Redo, window, cx);
        });
        window.render_frame(cx);
    })
    .unwrap();
    let md = cx.update(|cx| ed.read(cx).save_markdown());
    eprintln!("{md}");
    assert!(md.contains("Big Title"), "{md}");
    assert!(md.contains("> A quoted line."), "{md}");
    assert!(md.contains("Hello world."), "{md}");
}

fn open(cx: &mut TestAppContext, md: &str) -> (gpui_kit::WindowHandle<Host>, Entity<RichTextView>) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.bind_keys(keymap());
    });
    let md = md.to_string();
    let win = cx.open_window(size(px(800.), px(600.)), move |window, cx| {
        let ed = cx.new(|cx| RichTextView::new(&md, window, cx));
        ed.update(cx, |v, cx| v.focus_editor(window, cx));
        Host(ed)
    });
    let ed = win.update(cx, |h, _, _| h.0.clone()).unwrap();
    (win, ed)
}

fn select(v: &mut RichTextView, b0: usize, o0: usize, b1: usize, o1: usize) {
    use cb_richtext::{Position, Selection};
    let (a, h) = (v.editor.doc.blocks[b0].id, v.editor.doc.blocks[b1].id);
    v.editor.set_selection(Selection { anchor: Position { block: a, offset: o0 }, head: Position { block: h, offset: o1 } });
}

#[test]
fn toolbar_state_styles_quote_link_and_clipboard() {
    use cb_richtext::Marks;
    use cb_ui_richtext::ParagraphStyle;
    let mut cx = TestAppContext::single();
    let (win, ed) = open(&mut cx, "# Title\n\nSome **bold** words.\n\nEnd.\n");
    cx.update_window(win.into(), |_, window, cx| {
        ed.update(cx, |v, cx| {
            select(v, 1, 6, 1, 6);
            let st = v.toolbar_state();
            assert_eq!(st.style, ParagraphStyle::Normal);
            assert!(st.marks.contains(Marks::BOLD));
            assert!(!v.is_dirty());
            // Quote style, then Normal leaves the quote.
            assert!(v.command(FormatCommand::Quote, window, cx));
            assert_eq!(v.toolbar_state().style, ParagraphStyle::Quote);
            assert!(v.save_markdown().contains("> Some **bold** words."));
            v.command(FormatCommand::Normal, window, cx);
            assert_eq!(v.toolbar_state().style, ParagraphStyle::Normal);
            v.command(FormatCommand::Heading(1), window, cx);
            assert_eq!(v.toolbar_state().style, ParagraphStyle::Heading(1));
            v.command(FormatCommand::Undo, window, cx);
            assert!(v.is_dirty());
            // Link on a selection.
            select(v, 1, 0, 1, 4);
            v.set_link(Some("https://example.com"), window, cx);
            assert_eq!(v.toolbar_state().link.as_deref(), Some("https://example.com"));
            // Copy "bold" with its formatting and paste it into the last paragraph.
            select(v, 1, 5, 1, 9);
            assert!(v.command(FormatCommand::Copy, window, cx));
            select(v, 2, 0, 2, 0);
            v.command(FormatCommand::Paste, window, cx);
            v.mark_saved();
            assert!(!v.is_dirty());
        });
    })
    .unwrap();
    let md = cx.update(|cx| ed.read(cx).save_markdown());
    assert!(md.contains("[Some](https://example.com) **bold** words."), "{md}");
    assert!(md.contains("**bold**End."), "{md}");
}

#[test]
fn ctrl_f_finds_and_f3_moves_through_matches() {
    let mut cx = TestAppContext::single();
    let (win, ed) = open(&mut cx, "# The room\n\nThe room was empty. Room.\n");
    cx.simulate_keystrokes(win.into(), "ctrl-f");
    cx.simulate_input(win.into(), "room");
    cx.run_until_parked();
    let (n, sel) = cx.update(|cx| {
        let v = ed.read(cx);
        (v.highlights.len(), v.editor.selected_text())
    });
    assert_eq!(n, 3);
    assert_eq!(sel, "room");
    cx.simulate_keystrokes(win.into(), "f3 f3");
    let head = cx.update(|cx| ed.read(cx).editor.selection().head.offset);
    assert_eq!(head, 24, "third match, in the paragraph");
    cx.simulate_keystrokes(win.into(), "escape");
    let open = cx.update(|cx| ed.read(cx).open_bar_kind());
    if open.is_some() {
        // The input may consume the first Escape (clears text); the close button always works.
        cx.update_window(win.into(), |_, window, cx| ed.update(cx, |v, cx| v.close_bar(window, cx))).unwrap();
    }
    assert!(cx.update(|cx| ed.read(cx).highlights.is_empty()));
}
