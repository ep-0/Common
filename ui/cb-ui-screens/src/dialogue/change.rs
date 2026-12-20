//! Changing the last message: it goes back into the box, and sending it replaces the message and the reply to it.

use cb_types::{DialogueView, Turn, TurnId, TurnRole, TurnStatus};
use cb_ui_kit::shell;
use cb_ui_kit::theme::{colors, px};
use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Escape, MoveUp};
use gpui_kit::{
    Context, Focusable as _, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div,
};

use super::{DialogueScreen, shown};

/// The message that is being changed in the box.
pub(super) struct Changing {
    pub turn: TurnId,
    /// What was in the box before, which comes back.
    pub before: String,
}

impl DialogueScreen {
    /// The message that can be changed: the last one the writer said, unless a reply is being written.
    pub(super) fn changeable(&self) -> Option<&Turn> {
        let v = self.view.as_ref().filter(|_| !self.busy)?;
        shown(v).filter(|t| t.role == TurnRole::User && t.status != TurnStatus::Streaming).last()
    }

    /// Whether the last message is being changed.
    pub fn is_changing(&self) -> bool {
        self.changing.is_some()
    }

    /// Puts the last message into the box to change it.
    pub fn change_last(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.changing.is_none() {
            let Some((turn, text)) = self.changeable().map(|t| (t.id, t.content.clone())) else { return };
            let before = self.composer.read(cx).value().to_string();
            self.changing = Some(Changing { turn, before });
            self.error = None;
            self.put_in_box(text, window, cx);
        }
        let composer = self.composer.focus_handle(cx);
        window.focus(&composer, cx);
        cx.notify();
    }

    /// Leaves the last message as it is. Whatever was in the box before comes back.
    pub fn cancel_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(changing) = self.changing.take() else { return };
        self.error = None;
        self.put_in_box(changing.before, window, cx);
        let composer = self.composer.focus_handle(cx);
        window.focus(&composer, cx);
        cx.notify();
    }

    /// Says why `text` did not go out in place of the message `turn`, and gives it back, still as the change of that
    /// message. If it was stored before something went wrong, as the dialogue is `now`, it is itself the last message,
    /// and sending it again replaces that.
    pub(super) fn not_changed(
        &mut self,
        mut turn: TurnId,
        now: Option<DialogueView>,
        text: String,
        why: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.busy = false;
        if let Some(now) = now.filter(|v| !shown(v).any(|t| t.id == turn)) {
            self.show(now, window, cx);
            turn = self.changeable().map_or(turn, |t| t.id);
        }
        let before = self.composer.read(cx).value().to_string();
        self.changing = Some(Changing { turn, before });
        self.error = Some(why);
        self.put_in_box(text, window, cx);
        cx.notify();
    }

    /// Fills the box, with the caret after the text.
    pub(super) fn put_in_box(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.composer.update(cx, |c, cx| {
            let end = text.len();
            c.set_value(text, window, cx);
            c.set_selected_range(end..end, cx);
        });
    }

    /// Up in an empty box takes the last message back, as in other places where one writes messages.
    pub(super) fn on_up(&mut self, _: &MoveUp, window: &mut Window, cx: &mut Context<Self>) {
        if self.composer.read(cx).value().is_empty() && !self.is_changing() && self.changeable().is_some() {
            self.change_last(window, cx);
            cx.stop_propagation();
        }
    }

    pub(super) fn on_escape(&mut self, _: &Escape, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_changing() {
            self.cancel_change(window, cx);
            cx.stop_propagation();
        }
    }

    /// The line over the box while the last message is in it.
    pub(super) fn render_changing(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        self.changing.as_ref()?;
        let line = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.))
            .child(shell::muted("Changing your last message"))
            .child(
                Button::new("cancel-change")
                    .label("Cancel")
                    .tooltip("Leave it as it is (Escape)")
                    .small()
                    .ghost()
                    .on_click(cx.listener(|s, _, window, cx| s.cancel_change(window, cx))),
            );
        Some(line)
    }

    /// The pencil beside the last message, which shows while the message is pointed at or the pencil has the keyboard.
    pub(super) fn render_pencil(&self, group: SharedString, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        shell::icon_button("change-message", IconName::PenLine, 26., colors::TEXT_MUTED, "Change this message")
            .mr(px(6.))
            .opacity(0.)
            .group_hover(group, |s| s.opacity(1.))
            .focus_visible(|s| s.opacity(1.).border_1().border_color(cb_ui_kit::theme::c(colors::SELECTED_BAR)))
            .on_click(cx.listener(|s, _, window, cx| s.change_last(window, cx)))
    }
}
