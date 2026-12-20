//! A few lines typed in place: a remark, a step or an objection. Enter keeps them, Escape leaves what was there, and so
//! does going elsewhere keep them.

use cb_ui_kit::theme::px;
use gpui_kit::component::input::{Escape, InputEvent, Textarea, TextareaState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, Focusable as _, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, Styled as _, Subscription, Window, div,
};

#[derive(Clone, Debug, PartialEq)]
pub enum JotDone {
    /// By a key the keyboard goes back to the page; after a click it is where the click was.
    Keep { text: String, by_key: bool },
    Leave { by_key: bool },
}

pub struct Jot {
    pub input: Entity<TextareaState>,
    name: SharedString,
    was: String,
    /// It stays for the next one after Enter.
    stays: bool,
    done: bool,
    _sub: Subscription,
}

impl EventEmitter<JotDone> for Jot {}

impl Jot {
    /// With `text` in it, which is being changed, or empty. It takes the keyboard.
    pub fn new(text: &str, hint: &'static str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let jot = Self::with(text, hint, false, window, cx);
        let len = text.len();
        // Later, because a menu this was chosen from first gives the keyboard back to where it was.
        cx.defer_in(window, move |this, window, cx| {
            this.input.update(cx, |s, cx| s.set_selected_range(len..len, cx));
            this.focus(window, cx);
        });
        jot
    }

    /// An empty one that is always there.
    pub fn staying(hint: &'static str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::with("", hint, true, window, cx)
    }

    fn with(text: &str, hint: &'static str, stays: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 14).submit_on_enter(true).placeholder(hint));
        if !text.is_empty() {
            input.update(cx, |s, cx| s.set_value(text.to_owned(), window, cx));
        }
        let sub = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::PressEnter { shift: false, .. } => this.finish(true, true, window, cx),
            // Not when somebody only looks something up in another program: they go on with it when they come back.
            InputEvent::Blur if !this.stays && window.is_window_active() => this.finish(true, false, window, cx),
            _ => {}
        });
        Jot { input, name: hint.trim_end_matches('…').to_owned().into(), was: text.to_owned(), stays, done: false, _sub: sub }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = self.input.focus_handle(cx);
        window.focus(&focus, cx);
    }

    pub fn has_keyboard(&self, window: &Window, cx: &App) -> bool {
        self.input.focus_handle(cx).is_focused(window)
    }

    /// What is typed in it and not kept yet.
    pub fn typed(&self, cx: &App) -> Option<String> {
        let text = self.input.read(cx).value().trim().to_owned();
        (!self.done && !text.is_empty() && text != self.was).then_some(text)
    }

    /// Whether what it was opened with was taken out, and nothing typed instead, and that is not kept yet.
    pub fn emptied(&self, cx: &App) -> bool {
        !self.done && !self.was.trim().is_empty() && self.input.read(cx).value().trim().is_empty()
    }

    fn finish(&mut self, keep: bool, by_key: bool, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().trim().to_owned();
        if self.stays {
            if keep && !text.is_empty() {
                self.input.update(cx, |s, cx| s.set_value("", window, cx));
                cx.emit(JotDone::Keep { text, by_key });
            } else if !keep {
                cx.emit(JotDone::Leave { by_key });
            }
            return;
        }
        if std::mem::replace(&mut self.done, true) {
            return;
        }
        let changed = keep && text != self.was;
        cx.emit(if changed { JotDone::Keep { text, by_key } } else { JotDone::Leave { by_key } });
    }
}

impl Render for Jot {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("jot")
            .key_context("Jot")
            .w_full()
            .text_size(px(13.))
            .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                cx.stop_propagation();
                this.finish(false, true, window, cx);
            }))
            .child(Textarea::new(&self.input).aria_label(self.name.clone()))
    }
}
