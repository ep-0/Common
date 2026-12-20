//! The text box a name turns into while it is changed: Enter or clicking elsewhere keeps the new name, Escape the old.

use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, Focusable as _, InteractiveElement as _, IntoElement, KeyBinding,
    KeyDownEvent, ParentElement as _, Render, SharedString, Styled as _, Subscription, Window, div,
};

pub const CONTEXT: &str = "NameBox";

/// The box is done with and should go.
#[derive(Clone, Debug, PartialEq)]
pub struct NameBoxDone {
    /// The new name, if it was changed to something.
    pub name: Option<String>,
    /// Enter or Escape was pressed: the keyboard should go back to the page. After a click it is where the click was.
    pub by_key: bool,
}

pub struct NameBox {
    input: Entity<InputState>,
    label: SharedString,
    was: String,
    done: bool,
    _sub: Subscription,
}

impl EventEmitter<NameBoxDone> for NameBox {}

impl NameBox {
    /// `label` is what a screen reader says. Takes the keyboard, with the whole name selected.
    pub fn new(name: &str, label: impl Into<SharedString>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::with(name, name, label.into(), window, cx)
    }

    /// For a folder that is called `was`, or a new one if that is empty. `typed` is in the box: a name it can't have is
    /// given back this way.
    pub fn for_folder(was: &str, typed: &str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::with(was, typed, "Name of the folder".into(), window, cx)
    }

    fn with(was: &str, name: &str, label: SharedString, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hint = label.clone();
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(hint).default_value(name.to_owned()));
        let sub = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, _, cx| match ev {
            InputEvent::PressEnter { .. } => this.finish(true, true, cx),
            InputEvent::Blur => this.finish(true, false, cx),
            _ => {}
        });
        // Later, because a menu this was chosen from first gives the keyboard back to where it was.
        let len = name.len();
        cx.defer_in(window, move |this, window, cx| {
            this.input.update(cx, |s, cx| s.set_selected_range(0..len, cx));
            let focus = this.input.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
        });
        NameBox { input, label, was: was.to_owned(), done: false, _sub: sub }
    }

    pub fn input(&self) -> &Entity<InputState> {
        &self.input
    }

    fn finish(&mut self, keep: bool, by_key: bool, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.done, true) {
            return;
        }
        let now = self.input.read(cx).value().trim().to_string();
        let name = (keep && !now.is_empty() && now != self.was).then_some(now);
        cx.emit(NameBoxDone { name, by_key });
    }
}

impl Render for NameBox {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("name-box")
            .key_context(CONTEXT)
            .flex_1()
            .min_w_0()
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                if ev.keystroke.key == "escape" {
                    cx.stop_propagation();
                    this.finish(false, true, cx);
                }
            }))
            .child(Input::new(&self.input).small().aria_label(self.label.clone()))
    }
}

pub(crate) fn keymap() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("tab", crate::workspace::NextControl, Some("NameBox > Input")),
        KeyBinding::new("shift-tab", crate::workspace::PreviousControl, Some("NameBox > Input")),
    ]
}
