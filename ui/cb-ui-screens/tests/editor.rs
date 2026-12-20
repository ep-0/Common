//! The page itself: the outline beside it, the marks put in while typing, and how essays look.

mod common;

use cb_richtext::BlockId;
use cb_types::SettingsEdit;
use cb_ui_kit::Screen;
use cb_ui_richtext::{FormatCommand, RichTextView};
use cb_ui_screens::essay::Pane;
use common::*;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, Entity, Focusable as _, point, px};

const ESSAY: &str = "# On time\n\nBefore.\n\n## One\n\nFirst.\n\n### Deeper\n\nSecond.\n\n## Two\n\nThird.\n";

/// Where the rows of the outline are: the left of their text, the top of the first, and the height of each.
const ROWS: (f32, f32, f32) = (1170., 185., 28.);

fn row(ix: usize, part: f32) -> gpui_kit::Point<gpui_kit::Pixels> {
    point(px(ROWS.0), px(ROWS.1 + ROWS.2 * (ix as f32 + part)))
}

/// An essay with headings and its outline beside it, and the headings.
fn outlined(h: &mut H) -> (Entity<RichTextView>, Vec<BlockId>) {
    let (essay, editor) = essay_with_text(h);
    h.with(&editor, |v, window, cx| v.load_markdown(ESSAY, window, cx));
    h.with(&essay, |e, _, cx| e.set_pane(Pane::Outline, cx));
    h.render();
    let headings = h.cx.update(|cx| editor.read(cx).outline().iter().map(|o| o.block).collect());
    (editor, headings)
}

fn markdown(h: &mut H, editor: &Entity<RichTextView>) -> String {
    h.cx.update(|cx| editor.read(cx).save_markdown())
}

fn focused_name(h: &mut H) -> Option<String> {
    let any = h.any();
    gpui_kit::VisualTestContext::from_window(any, &h.cx).simulate_accessibility_activation();
    h.render();
    h.render();
    let tree = h.cx.update_window(any, |_, window, _| window.debug_a11y_tree_json()).unwrap().expect("a tree");
    let tree: serde_json::Value = serde_json::from_str(&tree).unwrap();
    tree["nodes"][tree["gpui_focus"].as_str()?]["aria"]["label"].as_str().map(str::to_owned)
}

#[test]
fn the_outline_goes_to_a_heading_and_moves_its_section() {
    let mut h = open(Screen::Essay { doc: None });
    let (editor, headings) = outlined(&mut h);
    let any = h.any();
    let two = headings[3];

    // A click puts the caret, and the keyboard, there.
    let at = row(3, 0.5);
    click(&mut h, at.x.into(), at.y.into());
    assert_eq!(h.cx.update(|cx| editor.read(cx).editor.selection().head.block), two);
    assert!(h.with(&editor, |v, window, cx| v.focus_handle(cx).is_focused(window)));

    // Dragged over the heading before it, everything under it goes along. Between that heading and a deeper one there is
    // no place for it.
    let moved = "# On time\n\nBefore.\n\n## Two\n\nThird.\n\n## One\n\nFirst.\n\n### Deeper\n\nSecond.\n";
    h.cx.update_window(any, |_, window, cx| window.drag(row(3, 0.5), row(1, 0.2), cx)).unwrap();
    h.render();
    assert_eq!(markdown(&mut h, &editor), moved);
    h.with(&editor, |v, window, cx| v.command(FormatCommand::Undo, window, cx));
    h.render();
    assert_eq!(markdown(&mut h, &editor), ESSAY);

    // The same from the keyboard, which stays on the heading that moves.
    let mut tabs = 0;
    while focused_name(&mut h).as_deref() != Some("Two") {
        tabs += 1;
        assert!(tabs < 80, "Tab reaches the headings");
        h.cx.update_window(any, |_, window, cx| window.focus_next(cx)).unwrap();
    }
    h.press("alt-up");
    assert_eq!(markdown(&mut h, &editor), moved);
    h.press("alt-up");
    assert_eq!(markdown(&mut h, &editor), moved, "the title and what is before the first heading stay");
    h.press("alt-down");
    assert_eq!(markdown(&mut h, &editor), ESSAY);
}

#[test]
fn typing_puts_in_the_proper_marks_unless_they_are_turned_off() {
    let mut h = open(Screen::Essay { doc: None });
    let (_, editor) = essay_with_text(&mut h);
    h.with(&editor, |v, window, cx| {
        v.load_markdown("", window, cx);
        v.focus_editor(window, cx);
    });
    h.render();
    type_text(&mut h, "\"It's\" -- so\"");
    assert_eq!(markdown(&mut h, &editor), "“It’s” – so”\n");
    h.press("backspace");
    assert_eq!(markdown(&mut h, &editor), "“It’s” – so\"\n", "what was typed comes back");
    h.press("backspace");
    assert_eq!(markdown(&mut h, &editor), "“It’s” – so\n");

    // Pasted text stays as it is.
    h.cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(" \"as is\"...".into()));
    h.press("ctrl-v");
    assert_eq!(markdown(&mut h, &editor), "“It’s” – so \"as is\"...\n");

    futures_block(h.core.update_settings(SettingsEdit::set("/editor/smart_punctuation", false.into())));
    h.settle("the setting arrives", |cx| !editor.read(cx).smart_punctuation);
    type_text(&mut h, " \"a\"");
    assert!(markdown(&mut h, &editor).ends_with("\"as is\"... \"a\"\n"));
}

#[test]
fn an_open_essay_takes_the_chosen_font_size_and_width() {
    let mut h = open(Screen::Essay { doc: None });
    let (_, editor) = essay_with_text(&mut h);
    // As essays always looked: a column of 604 in 700.
    assert_eq!(h.cx.update(|cx| editor.read(cx).page_width()), 700.);
    let column = |h: &mut H| {
        h.render();
        h.cx.update(|cx| f32::from(editor.read(cx).shared.borrow().column_width.expect("drawn")))
    };
    assert!((column(&mut h) - 604.).abs() < 1.);

    for (field, value) in [
        ("/editor/font_family", serde_json::Value::from("Georgia")),
        ("/editor/font_size", 21.5.into()),
        ("/editor/measure_chars", 62.into()),
    ] {
        futures_block(h.core.update_settings(SettingsEdit::set(field, value)));
    }
    h.settle("the look arrives", |cx| editor.read(cx).page_width() != 700. && editor.read(cx).typography.body == "Georgia");
    h.settle("the width too", |cx| (editor.read(cx).page_width() - (604. * 62. / 75. + 96.) * 21.5 / 17.).abs() < 0.1);
    assert!((column(&mut h) - 604. * 62. / 75. * 21.5 / 17.).abs() < 1.);
}
