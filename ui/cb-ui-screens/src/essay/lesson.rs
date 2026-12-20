//! An essay that was begun from a chapter of the lessons for a book leads back there.

use cb_types::WorkRef;
use gpui_kit::{Context, Window};

use super::EssayScreen;
use crate::from_lesson;

impl EssayScreen {
    /// Finds out whether there is a chapter to go back to. Again when the lessons were changed.
    pub(super) fn look_for_chapter(&mut self, cx: &mut Context<Self>) {
        let Some(essay) = self.doc.as_ref().map(|d| WorkRef::Essay(d.id)) else { return };
        let found = from_lesson::made_from(cb_ui_kit::core(cx), essay);
        cx.spawn(async move |this, cx| {
            let there = found.await.is_some_and(|made| made.course.is_some());
            this.update(cx, |_, cx| {
                from_lesson::remember(essay, there, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn go_to_chapter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(doc) = self.doc.as_ref().map(|d| d.id) {
            from_lesson::go_back(WorkRef::Essay(doc), window, cx);
        }
    }
}
