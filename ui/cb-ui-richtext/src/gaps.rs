//! Gaps on the page: marking what is still to be written, and going from one to the next.

use std::time::Instant;

use gpui_kit::{Context, Window};

use crate::RichTextView;

impl RichTextView {
    /// Marks a gap at the caret or around the selection. In a gap the caret goes on after it.
    pub fn mark_gap(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.commit_composition();
        let before = self.editor.version();
        if self.locked() || !self.editor.mark_gap(Instant::now()) {
            return false;
        }
        if self.editor.version() == before { self.moved(false, window, cx) } else { self.edited(window, cx) }
        true
    }

    /// Selects the next gap. False if there is none.
    pub fn next_gap(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(gap) = self.editor.next_gap() else { return false };
        self.show_passage(gap, window, cx);
        true
    }

    pub fn has_gaps(&self) -> bool {
        self.editor.doc.blocks.iter().any(|b| !b.gaps().is_empty())
    }
}
