//! Showing a passage that something beside the text points at.

use cb_richtext::Selection;
use gpui_kit::{Context, Window};

use crate::{RichTextEvent, RichTextView};

impl RichTextView {
    /// Selects `passage`, brings it into view and gives the text the keyboard.
    pub fn show_passage(&mut self, passage: Selection, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_composition();
        self.editor.set_selection(passage);
        self.shared.borrow_mut().autoscroll = true;
        window.focus(&self.focus, cx);
        window.invalidate_character_coordinates();
        cx.emit(RichTextEvent::SelectionChanged);
        cx.notify();
    }
}
