//! Showing a passage that something beside the text points at.

use cb_richtext::Selection;
use gpui_kit::{Context, Pixels, Window};

use crate::{RichTextEvent, RichTextView};

impl RichTextView {
    /// Selects `passage`, brings it into view and gives the text the keyboard.
    pub fn show_passage(&mut self, passage: Selection, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_composition();
        self.stop_following();
        self.editor.set_selection(passage);
        self.shared.borrow_mut().autoscroll = true;
        window.focus(&self.focus, cx);
        window.invalidate_character_coordinates();
        cx.emit(RichTextEvent::SelectionChanged);
        cx.notify();
    }

    /// Scrolls so that the line with the caret is in sight, with room under it for a box.
    pub fn make_room_under_caret(&self, room: Pixels, cx: &mut Context<Self>) {
        let mut sh = self.shared.borrow_mut();
        let head = self.editor.selection().head;
        let line = sh.placed(head.block).map(|p| p.origin.y + p.layout.text_origin.y + p.layout.position(head.offset, self.affinity).y);
        sh.centre = sh.bounds.zip(line).is_some_and(|(page, line)| line + room > page.bottom());
        sh.autoscroll = true;
        drop(sh);
        cx.notify();
    }
}
