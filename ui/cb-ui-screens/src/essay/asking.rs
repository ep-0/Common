//! Two texts of one essay: what another program wrote in its file, what Common had not saved when it stopped, and an older
//! version that is brought back. A bar above the text asks where a person has to choose. Whatever they choose is one step
//! that Ctrl+Z takes back, and the other text stays in Version history.

use cb_types::{FileText, NoticeLevel, RecoveryChoice, SaveReason};
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors, px};
use cb_ui_kit::Workspace;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::Button;
use gpui_kit::{
    AnyElement, App, Context, Focusable as _, InteractiveElement as _, IntoElement, ParentElement as _, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div,
};

use super::EssayScreen;
use crate::{say, set_status};

/// What is asked, and what waits for the essay to be open.
#[derive(Default)]
pub(super) struct Asking {
    /// Another program changed the file while something here was not saved.
    pub(super) elsewhere: bool,
    /// Text from before Common stopped that is not in the file.
    pub(super) unsaved: Option<String>,
    /// An older version to bring back once the essay is open.
    restoring: Option<String>,
    /// The number of changes when it was last settled. An answer to a save from before that says nothing new.
    pub(super) settled: u64,
    /// The file is being looked at.
    looking: bool,
}

impl EssayScreen {
    /// Puts `text` in the editor in place of what is there.
    fn replace_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) -> String {
        let before = self.editor.read(cx).save_markdown();
        if before != text {
            self.editor.update(cx, |v, cx| v.replace_text(text, window, cx));
            self.stands.update(cx, |s, cx| s.text_replaced(cx));
            self.edits += 1;
        }
        self.autosave = None;
        before
    }

    /// The file's text is the editor's from here on.
    fn take(&mut self, file: FileText, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.doc.as_ref().map(|d| d.id) else { return };
        let before = self.replace_text(&file.text, window, cx);
        (self.saved, self.asking.settled, self.asking.elsewhere) = (self.edits, self.edits, false);
        (self.unsaved_since, self.error) = (None, None);
        self.editor.update(cx, |v, _| v.read_only = file.read_only.is_some());
        self.read_only = file.read_only;
        let taken = cb_ui_kit::core(cx).took_text(doc, file.text, before);
        cx.spawn_in(window, async move |_, cx| {
            if let Err(e) = taken.await {
                // Nothing is lost: the core asks again before it writes.
                cx.update(|window, cx| set_status(window, cx, e.title)).ok();
            }
        })
        .detach();
        self.refresh_panel(cx);
        cx.notify();
    }

    /// Whether a person has to choose between two texts.
    pub fn is_asking(&self) -> bool {
        self.asking.elsewhere || self.asking.unsaved.is_some()
    }

    /// Looks whether another program changed the essay: the window or the tab came to the front. A text with nothing
    /// unsaved is replaced by the new one; otherwise the bar asks.
    pub fn look_outside(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.doc.as_ref().map(|d| d.id) else { return };
        if self.asking.elsewhere || std::mem::replace(&mut self.asking.looking, true) {
            return;
        }
        let there = cb_ui_kit::core(cx).text_in_file(doc);
        cx.spawn_in(window, async move |this, cx| {
            let there = there.await;
            this.update_in(cx, |s, window, cx| {
                s.asking.looking = false;
                // A file that is gone is written again with the next change.
                let Some(file) = there.ok().filter(|f| f.changed && !s.asking.elsewhere) else { return };
                if s.saved != s.edits {
                    s.save(SaveReason::Autosave, window, cx);
                    return;
                }
                s.take(file, window, cx);
                s.say_in_sight("Updated: this essay was changed in another program.", window, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Says something in the status bar if this essay is in sight.
    fn say_in_sight(&self, text: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let me = cx.entity_id();
        crate::with_workspace(window, cx, move |ws: &mut Workspace, _, cx| {
            if ws.in_sight(me) {
                ws.tell(text, NoticeLevel::Info, cx);
            }
        });
    }

    pub fn use_that_version(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.doc.as_ref().map(|d| d.id) else { return };
        let there = cb_ui_kit::core(cx).text_in_file(doc);
        cx.spawn_in(window, async move |this, cx| {
            let there = there.await;
            this.update_in(cx, |s, window, cx| match there {
                Ok(file) => {
                    s.take(file, window, cx);
                    say(window, cx, "Your text is in Version history. Ctrl+Z brings it back.");
                }
                Err(e) => set_status(window, cx, format!("{}: {}", e.title, e.detail)),
            })
            .ok();
        })
        .detach();
        self.back_to_text(window, cx);
    }

    pub fn keep_mine(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.write(SaveReason::KeepMine, window, cx, |_, _, window, cx| {
            say(window, cx, "Saved. The other text is in Version history.");
        });
        self.back_to_text(window, cx);
    }

    pub fn bring_back_unsaved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = self.asking.unsaved.take() else { return };
        if let Some(doc) = self.doc.as_ref().filter(|_| self.edits > 0) {
            let kept = cb_ui_kit::core(cx).snapshot_now(doc.id, self.editor.read(cx).save_markdown());
            // Undo has it too, so this may fail.
            cx.spawn(async move |_, _| kept.await.ok()).detach();
        }
        self.replace_text(&text, window, cx);
        self.save(SaveReason::Autosave, window, cx);
        self.refresh_panel(cx);
        self.back_to_text(window, cx);
        cx.notify();
    }

    pub fn discard_unsaved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.doc.as_ref().map(|d| d.id) else { return };
        let Some(text) = self.asking.unsaved.take() else { return };
        let gone = cb_ui_kit::core(cx).resolve_recovery(doc, RecoveryChoice::Discard);
        cx.spawn_in(window, async move |this, cx| {
            let gone = gone.await;
            this.update_in(cx, |s, window, cx| match gone {
                Ok(_) => say(window, cx, "Discarded. It stays in Version history."),
                Err(e) => {
                    s.asking.unsaved = Some(text);
                    set_status(window, cx, format!("Not discarded: {}", e.title));
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        self.back_to_text(window, cx);
        cx.notify();
    }

    /// Puts an older version in place of the text. What it replaces is saved first, and kept as a version.
    pub fn restore_version(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.doc.is_none() {
            self.asking.restoring = Some(text);
            return;
        }
        if self.read_only.is_some() {
            return set_status(window, cx, "Not restored: this essay can only be read.");
        }
        if self.asking.elsewhere {
            return set_status(window, cx, "Not restored: choose above the text which version to keep first.");
        }
        if self.saved != self.edits {
            self.write(SaveReason::Autosave, window, cx, move |s, _, window, cx| s.put_version(&text, window, cx));
        } else {
            self.put_version(&text, window, cx);
        }
    }

    fn put_version(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.replace_text(text, window, cx);
        self.write(SaveReason::Restored, window, cx, |_, _, window, cx| {
            say(window, cx, "Restored. Ctrl+Z goes back to the text you had.");
        });
        self.refresh_panel(cx);
        cx.notify();
    }

    /// The essay was opened: what waited for that.
    pub(super) fn ask_what_is_left(&mut self, unsaved: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.asking.unsaved = unsaved.filter(|_| self.read_only.is_none());
        if let Some(text) = self.asking.restoring.take() {
            self.restore_version(text, window, cx);
        }
    }

    pub(super) fn back_to_text(&self, window: &mut Window, cx: &mut App) {
        let text = self.editor.focus_handle(cx);
        window.focus(&text, cx);
    }

    /// The bar above the text, while there is something to choose.
    pub(super) fn asking_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let button = |id: &'static str, label: &'static str, f: fn(&mut Self, &mut Window, &mut Context<Self>)| {
            Button::new(id).label(label).small().outline().on_click(cx.listener(move |s, _, window, cx| f(s, window, cx)))
        };
        if self.asking.elsewhere {
            return Some(bar(
                "This essay was changed in another program.",
                Some("The other one stays in Version history."),
                button("use-that-version", "Use that version", Self::use_that_version),
                button("keep-mine", "Keep mine", Self::keep_mine),
            ));
        }
        self.asking.unsaved.as_ref()?;
        Some(bar(
            concat!(cb_types::app_name!(), " has newer text that was not saved."),
            None,
            button("bring-it-back", "Bring it back", Self::bring_back_unsaved),
            button("discard-unsaved", "Discard", Self::discard_unsaved),
        ))
    }
}

pub(crate) fn bar(asks: &'static str, more: Option<&'static str>, yes: Button, no: Button) -> AnyElement {
    let name: SharedString = asks.into();
    div()
        .id("asking")
        .role(Role::Group)
        .aria_label(name.clone())
        .flex_none()
        .px(px(20.))
        .py(px(8.))
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_x(px(12.))
        .gap_y(px(6.))
        .bg(c(colors::POPOVER))
        .border_b_1()
        .border_color(c(colors::BORDER))
        .child(div().text_size(px(13.)).text_color(c(colors::TEXT)).child(name))
        .children(more.map(shell::muted))
        .child(div().flex_1())
        .child(div().flex().flex_row().gap(px(8.)).child(yes).child(no))
        .into_any_element()
}
