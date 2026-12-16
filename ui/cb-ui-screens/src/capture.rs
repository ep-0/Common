//! Capture a thought (studio-ui.md §4.4): a multi-line field, kind and context chips; Ctrl+Enter
//! keeps it in the Common Book (retry reuses the id).
//!
//! TODO(prototype): capture grammar chips (author/work), draft autosave (save_draft), private
//! toggle, kind menu (Ctrl+Shift+K cycles), Alt+Enter keep-and-open, the Kept pill.

use cb_types::{Capture, CaptureContext, EntryId, EntryKind, EntryOrigin};
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors};
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, FocusHandle, Focusable as _, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, Styled as _, Window, div, px,
};

use crate::{Submit, set_status, with_workspace};

pub const CONTEXT: &str = "Capture";

pub struct CaptureOverlay {
    input: Entity<TextareaState>,
    _subs: Vec<gpui_kit::Subscription>,
    /// Minted once so a retry never duplicates (capture() is idempotent by id).
    id: EntryId,
    busy: bool,
    error: Option<String>,
    pub kind: Option<EntryKind>,
    /// Set once the note was kept.
    pub kept: bool,
    /// "from {essay}" when an essay was open.
    pub context: Option<CaptureContext>,
}

impl CaptureOverlay {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx).rows(4).placeholder("A thought, a quote or a question")
        });
        let sub = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { secondary: true, .. } = ev {
                this.submit(window, cx);
            }
        });
        let context = crate::essay::last_essay(cx).and_then(|e| {
            let e = e.read(cx);
            e.doc.as_ref().map(|d| CaptureContext { doc: d.id, paragraph: 0, doc_title: d.title.clone() })
        });
        cb_ui_kit::core(cx).prewarm(cb_types::ModelRole::Primary);
        CaptureOverlay { input, _subs: vec![sub], id: EntryId::new(), busy: false, error: None, kind: None, kept: false, context }
    }

    pub fn focus(&self, cx: &App) -> FocusHandle {
        self.input.focus_handle(cx)
    }

    pub fn set_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |i, cx| i.set_value(text.to_string(), window, cx));
    }

    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().trim().to_string();
        if text.is_empty() || self.busy {
            return;
        }
        self.busy = true;
        let capture = Capture {
            id: self.id,
            text,
            origin: EntryOrigin::QuickCapture,
            kind_hint: self.kind.map(|k| (k, cb_types::Provenance::User)),
            author: None,
            work: None,
            locator: None,
            user_source: None,
            tags: Vec::new(),
            private: false,
            enrich: true,
            context: self.context.clone(),
        };
        let pending = cb_ui_kit::core(cx).capture(capture);
        cx.spawn_in(window, async move |this, cx| {
            let r = pending.await;
            this.update_in(cx, |s, window, cx| {
                s.busy = false;
                match r {
                    Ok(e) => {
                        s.kept = true;
                        set_status(window, cx, format!("✓ Kept · {}", crate::kind_name(e.kind)));
                        with_workspace(window, cx, |ws, window, cx| ws.close_overlay(window, cx));
                    }
                    Err(e) => s.error = Some(format!("Not kept yet: {}. Press Ctrl+Enter to try again.", e.title)),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }
}

impl Render for CaptureOverlay {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let chip = |id: &'static str, label: String| {
            Button::new(id).label(label).xsmall().ghost()
        };
        let kind_label = self.kind.map(crate::kind_name).unwrap_or("Automatic").to_string();
        div()
            .id("capture")
            .key_context(CONTEXT)
            .on_action(cx.listener(|s, _: &Submit, window, cx| s.submit(window, cx)))
            .w(px(688.))
            .mt(px(164.))
            .flex()
            .flex_col()
            .rounded(px(12.))
            .border_1()
            .border_color(c(colors::BORDER))
            .bg(c(colors::POPOVER))
            .child(div().px(px(16.)).pt(px(16.)).pb(px(8.)).child(Textarea::new(&self.input)))
            .child(
                div()
                    .px(px(20.))
                    .pb(px(12.))
                    .flex()
                    .flex_row()
                    .gap(px(6.))
                    .child(chip("capture-kind", kind_label).tooltip("Kind, detected automatically · click to change").on_click(
                        cx.listener(|s, _, _, cx| {
                            // Thought → Quote → Question → … → Automatic.
                            const ORDER: [EntryKind; 7] = [
                                EntryKind::Thought,
                                EntryKind::Quote,
                                EntryKind::Question,
                                EntryKind::Excerpt,
                                EntryKind::Observation,
                                EntryKind::Insight,
                                EntryKind::Reference,
                            ];
                            s.kind = match s.kind {
                                None => Some(ORDER[0]),
                                Some(k) => ORDER.iter().position(|o| *o == k).and_then(|i| ORDER.get(i + 1).copied()),
                            };
                            cx.notify();
                        }),
                    ))
                    .children(self.context.as_ref().map(|ctx| {
                        chip("capture-context", format!("from {}  ✕", ctx.doc_title)).on_click(cx.listener(|s, _, _, cx| {
                            s.context = None;
                            cx.notify();
                        }))
                    })),
            )
            .children(self.error.clone().map(|e| div().px(px(24.)).pb(px(8.)).text_size(px(12.)).text_color(c(colors::ERROR)).child(e)))
            .child(
                div()
                    .h(px(48.))
                    .px(px(20.))
                    .border_t_1()
                    .border_color(c(0x222329))
                    .flex()
                    .flex_row()
                    .justify_between()
                    .items_center()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.))
                            .child(shell::kbd("Enter"))
                            .child(shell::muted("New line"))
                            .child(shell::kbd("Esc"))
                            .child(shell::muted("Close")),
                    )
                    .child(
                        Button::new("capture-save")
                            .label(if self.busy { "Keeping…" } else { "Keep  Ctrl+Enter" })
                            .small()
                            .primary()
                            .on_click(cx.listener(|s, _, window, cx| s.submit(window, cx))),
                    ),
            )
    }
}
