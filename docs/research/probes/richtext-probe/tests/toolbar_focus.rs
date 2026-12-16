//! Feasibility check for design §10 "Focus stays in the editor": a gpui-component Toolbar with
//! a Button (Italic) and a Toggle (Bold) above the RichTextView. Clicking each control must run
//! its command and leave keyboard focus (and so the IME input handler) on the editor.

use gpui_kit::component::button::{Button, Toggle};
use gpui_kit::component::toolbar::{Toolbar, ToolbarGroup};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AppContext as _, Context, Entity, FocusHandle, Focusable as _, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Styled as _, TestAppContext, Window, div, px, size,
};
use richtext_probe::doc::{Marks, Position, Selection};
use richtext_probe::view::{RichTextView, keymap};

struct Host {
    editor: Entity<RichTextView>,
    wrap_toggle: bool,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let ed = self.editor.clone();
        let ed2 = self.editor.clone();
        let bold_on = self.editor.read(_cx).editor.active_state().marks.contains(Marks::BOLD);
        let toggle = Toggle::new("bold").label("B").checked(bold_on).on_click(move |_, window, cx| {
            ed.update(cx, |v, cx| {
                v.editor.toggle_mark(Marks::BOLD, std::time::Instant::now());
                let _ = window;
                cx.notify();
            });
        });
        let group = ToolbarGroup::new("fmt")
            .child(toggle)
            .child(Button::new("italic").label("I").on_click(move |_, _, cx| {
                ed2.update(cx, |v, cx| {
                    v.editor.toggle_mark(Marks::ITALIC, std::time::Instant::now());
                    cx.notify();
                });
            }));
        let bar = Toolbar::new("tb").child(group);
        let bar = if self.wrap_toggle {
            // Proposed fix: stop focus transfer for every press inside the toolbar, in the
            // capture phase (before the Toggle's own focus-on-mouse-down listener runs).
            div().id("tb-wrap").capture_any_mouse_down(|_, window, _| window.prevent_default()).child(bar).into_any_element()
        } else {
            bar.into_any_element()
        };
        div().size_full().flex().flex_col().child(bar).child(div().flex_1().child(self.editor.clone()))
    }
}

fn run(wrap_toggle: bool) -> (bool, bool, bool, String) {
    let mut cx = TestAppContext::single();
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.bind_keys(keymap());
    });
    let win = cx.open_window(size(px(800.), px(600.)), move |window, cx| {
        let editor = cx.new(|cx| RichTextView::new("Hello world\n", window, cx));
        Host { editor, wrap_toggle }
    });
    let editor = win.update(&mut cx, |h, _, _| h.editor.clone()).unwrap();
    let focus: FocusHandle = cx.update(|cx| editor.read(cx).focus_handle(cx));
    cx.update_window(win.into(), |_, window, cx| {
        window.focus(&focus, cx);
        window.render_frame(cx);
    })
    .unwrap();
    // Select "world".
    editor.update(&mut cx, |v, _| {
        let id = v.editor.doc.blocks[0].id;
        v.editor.set_selection(Selection { anchor: Position { block: id, offset: 6 }, head: Position { block: id, offset: 11 } });
    });
    let after_button = cx
        .update_window(win.into(), |_, window, cx| {
            window.click("italic", cx);
            window.render_frame(cx);
            focus.is_focused(window)
        })
        .unwrap();
    let after_toggle = cx
        .update_window(win.into(), |_, window, cx| {
            window.click("bold", cx);
            window.render_frame(cx);
            focus.is_focused(window)
        })
        .unwrap();
    // Does typing still reach the editor?
    cx.update_window(win.into(), |_, window, cx| window.input("!", cx)).unwrap();
    let typed = cx.update(|cx| editor.read(cx).editor.doc.blocks[0].inline.text.contains('!'));
    let md = cx.update(|cx| editor.read(cx).markdown());
    (after_button, after_toggle, typed, md)
}

#[test]
fn toolbar_controls_and_editor_focus() {
    let (b, t, typed, md) = run(false);
    eprintln!("plain Toolbar: focus kept after Button={b} after Toggle={t}; typing reached editor={typed}; md={md:?}");
    let (b2, t2, typed2, md2) = run(true);
    eprintln!("capture-phase prevent_default wrapper: Button={b2} Toggle={t2}; typing={typed2}; md={md2:?}");
    assert!(b, "a gpui-component Button prevents default on mouse down, so focus stays in the editor");
    assert!(t2 && typed2, "with the wrapper, focus stays in the editor after clicking the Toggle");
}
