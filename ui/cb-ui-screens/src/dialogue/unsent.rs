//! What is typed and not sent outlives its page: it waits (`cb_ui_kit::unsent`) until the dialogue is open again, also
//! after the next start. It comes back as a draft and is never sent by itself.

use cb_types::{DialogueId, Unsent};
use cb_ui_kit::unsent::{self, OnTheWay};
use gpui_kit::{App, AsyncWindowContext, Context, WeakEntity, Window};

use super::DialogueScreen;

impl DialogueScreen {
    /// Fills the box with what was left in it, and leaves what is in it when the page closes.
    pub(super) fn take_unsent(&mut self, id: Option<DialogueId>, window: &mut Window, cx: &mut Context<Self>) {
        let left = unsent::take(id, cx);
        if !left.text.is_empty() {
            self.put_in_box(left.text, window, cx);
        }
        self.carried = left.points;
        self._subs.push(cx.on_release(|s, cx| unsent::leave(s.unsent(cx), cx)));
    }

    /// What would be lost with this page. A message that is being changed is a draft like the one it took the place of.
    pub(crate) fn unsent(&self, cx: &App) -> Unsent {
        let typed = self.composer.read(cx).value().to_string();
        let text = match &self.changing {
            Some(c) if self.is_as_said(c.turn, &typed) => c.before.clone(),
            Some(c) => crate::put_back(&c.before, &typed, "\n\n"),
            None => typed,
        };
        let dialogue = self.view.as_ref().map(|v| v.id).or(self.opening);
        Unsent { dialogue, text, points: self.reworded(cx) }
    }

    /// The old message is in the box and nobody has touched it.
    fn is_as_said(&self, turn: cb_types::TurnId, typed: &str) -> bool {
        let turns = self.view.iter().flat_map(|v| &v.turns);
        turns.into_iter().any(|t| t.id == turn && t.content.trim() == typed.trim())
    }
}

/// It is known whether the message went out. If it did not and the page is gone, which would have put it back into the
/// box, it waits like any other draft.
pub(super) fn settle(
    sent: Option<OnTheWay>,
    failed: bool,
    page: &WeakEntity<DialogueScreen>,
    cx: &mut AsyncWindowContext,
) {
    let Some(sent) = sent else { return };
    let lost = failed && page.upgrade().is_none();
    cx.update(|_, cx| unsent::arrived(sent, lost, cx)).ok();
}
