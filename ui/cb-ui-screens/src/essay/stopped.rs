//! "Where I stopped": one line the writer leaves with an essay for next time, such as "Next: answer Lewis's objection".
//! Nothing asks for it: it is left by a command, in a box at the bottom of the page. The next time the essay is opened it
//! stands above the text in the writer's own words, until they type in the essay or close it. The core keeps it, never
//! the file, so it is in nothing that is exported or printed.

use cb_types::DocId;
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors, px};
use cb_ui_richtext::{RichTextEvent, RichTextView};
use gpui_kit::assets::IconName;
use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Role, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div,
};

use super::EssayScreen;
use super::jot::{Jot, JotDone};
use crate::set_status;

/// What the box says while it is empty; its name for a screen reader is the same without the dots.
const HINT: &str = "A note for next time…";

#[derive(Default)]
pub struct Stopped {
    /// The note found when the essay was opened. It stands above the text until the writer types or closes it.
    pub shown: Option<String>,
    /// The note as it is kept now: the one found, or the one left since.
    kept: Option<String>,
    /// The box the note is written in.
    writing: Option<(Entity<Jot>, Subscription)>,
}

impl Stopped {
    /// Whether the box is open.
    pub fn is_writing(&self) -> bool {
        self.writing.is_some()
    }
}

/// Typing in the essay takes away the note that was there from last time: it was read.
pub(super) fn follow(editor: &Entity<RichTextView>, cx: &mut Context<EssayScreen>) -> Subscription {
    cx.subscribe(editor, |s: &mut EssayScreen, _, ev: &RichTextEvent, cx| {
        if let RichTextEvent::Changed { .. } = ev
            && s.stopped.shown.is_some()
        {
            s.take_note_away(cx);
        }
    })
}

impl EssayScreen {
    /// Looks for the note left the last time, as the essay opens. Opening it does not take the note away.
    pub(super) fn look_for_note(&mut self, doc: DocId, cx: &mut Context<Self>) {
        let note = cb_ui_kit::core(cx).where_stopped(doc);
        cx.spawn(async move |this, cx| {
            let Ok(Some(note)) = note.await else { return };
            this.update(cx, |s, cx| {
                // One was left already in the meantime.
                if s.stopped.kept.is_some() || s.stopped.writing.is_some() {
                    return;
                }
                s.stopped.kept = Some(note.clone());
                s.stopped.shown = Some(note);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Opens the box for the note at the bottom of the page, with the note that is kept now in it to be changed.
    pub fn leave_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((jot, _)) = &self.stopped.writing {
            return jot.update(cx, |j, cx| j.focus(window, cx));
        }
        if self.doc.is_none() {
            return set_status(window, cx, "Write something first: the note is kept with the essay.");
        }
        let text = self.stopped.kept.clone().unwrap_or_default();
        let jot = cx.new(|cx| Jot::new(&text, HINT, window, cx));
        let sub = cx.subscribe_in(&jot, window, |s, _, done: &JotDone, window, cx| s.note_done(done, window, cx));
        self.stopped.writing = Some((jot, sub));
        cx.notify();
    }

    /// Enter keeps what is in the box, and so does going elsewhere in the window; Escape leaves the note as it was.
    fn note_done(&mut self, done: &JotDone, window: &mut Window, cx: &mut Context<Self>) {
        if self.stopped.writing.take().is_none() {
            return;
        }
        let by_key = match done {
            JotDone::Keep { text, by_key } => {
                self.keep_note(text, window, cx);
                *by_key
            }
            JotDone::Leave { by_key } => *by_key,
        };
        if by_key {
            let text = gpui_kit::Focusable::focus_handle(self.editor.read(cx), cx);
            window.focus(&text, cx);
        }
        cx.notify();
    }

    /// Keeps this as the note; an empty line takes the note away.
    fn keep_note(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.doc.as_ref().map(|d| d.id) else { return };
        let note = Some(text.trim().to_owned()).filter(|t| !t.is_empty());
        // The one from last time is answered by this one.
        self.stopped.shown = None;
        self.stopped.kept = note.clone();
        let said = if note.is_some() { "Kept for next time." } else { "The note is taken away." };
        let kept = cb_ui_kit::core(cx).set_where_stopped(doc, note);
        cx.spawn_in(window, async move |_, cx| {
            let kept = kept.await;
            cx.update(|window, cx| match kept {
                Ok(()) => set_status(window, cx, said),
                Err(e) => set_status(window, cx, format!("The note was not kept: {}", e.title)),
            })
            .ok();
        })
        .detach();
    }

    /// The note from last time goes, from the page and from the store.
    pub(super) fn take_note_away(&mut self, cx: &mut Context<Self>) {
        if self.stopped.shown.take().is_none() {
            return;
        }
        self.stopped.kept = None;
        if let Some(doc) = self.doc.as_ref().map(|d| d.id) {
            let gone = cb_ui_kit::core(cx).set_where_stopped(doc, None);
            cx.spawn(async move |_, _| gone.await.ok()).detach();
        }
        cx.notify();
    }

    /// What is typed in the open box, kept as the note: the tab or the window is closing. A box emptied of the note it
    /// opened with takes the note away, as Enter would.
    pub(crate) fn note_at_the_end(&self, cx: &App) -> Option<cb_api::Pending<()>> {
        let (jot, _) = self.stopped.writing.as_ref()?;
        let jot = jot.read(cx);
        let note = match jot.typed(cx) {
            Some(text) => Some(text),
            None if jot.emptied(cx) => None,
            None => return None,
        };
        let doc = self.doc.as_ref()?.id;
        Some(cb_ui_kit::core(cx).set_where_stopped(doc, note))
    }

    /// The note from last time, as one line above the text of a page `width` wide with `around` at its sides.
    pub(super) fn note_line(&self, width: f32, around: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        let note = self.stopped.shown.clone()?;
        let close = shell::icon_button("close-note", IconName::X, 20., colors::TEXT_MUTED, "Close the note from last time")
            .on_click(cx.listener(|s, _: &ClickEvent, _, cx| s.take_note_away(cx)));
        let line = div()
            .id("note-from-last-time")
            .role(Role::Note)
            .aria_label(format!("Note from last time: {note}"))
            .w_full()
            .max_w(px(width))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.))
            .child(div().flex_1().min_w_0().truncate().text_size(px(13.)).text_color(c(colors::TEXT)).child(note))
            .child(close);
        Some(div().w_full().pt(px(12.)).px(px(around)).flex().justify_center().child(line).into_any_element())
    }

    /// The box at the bottom of the page while the note is being written.
    pub(super) fn note_box(&self) -> Option<AnyElement> {
        let (jot, _) = self.stopped.writing.as_ref()?;
        let card = div()
            .id("note-for-next-time")
            .w_full()
            .max_w(px(520.))
            .occlude()
            .p(px(8.))
            .rounded(px(8.))
            .border_1()
            .border_color(c(colors::BORDER))
            .bg(c(colors::POPOVER))
            .shadow_lg()
            .child(jot.clone());
        Some(div().absolute().left_0().right_0().bottom(px(20.)).px(px(16.)).flex().justify_center().child(card).into_any_element())
    }
}
