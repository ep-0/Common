//! Insert from Common Book (studio-ui.md §4.6): search notes, pick a format, insert at the caret.
//!
//! TODO(prototype): keyboard navigation of the list, preview pane, footnote definitions,
//! source (resource) targets, cite-style setting.

use cb_types::{CiteStyle, DocId, EntryKind, EntryQuery, EntrySummary, InsertFormat, InsertTarget};
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors};
use cb_ui_richtext::RichTextView;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, FocusHandle, Focusable as _, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window,
    div, px,
};

use crate::{set_status, with_workspace};

/// Formats a note through the core and inserts it at the editor's caret (one undo step), then
/// records the use.
pub fn insert_entry(
    editor: Entity<RichTextView>,
    doc: Option<DocId>,
    target: InsertTarget,
    format: InsertFormat,
    style: CiteStyle,
    window: &mut Window,
    cx: &mut App,
) {
    let core = cb_ui_kit::core(cx);
    let pending = core.format_insert(target, format, style);
    window
        .spawn(cx, async move |cx| {
            match pending.await {
                Ok(payload) => {
                    let record = cx.update(|window, cx| {
                        let mut text = payload.text.clone();
                        if let Some(def) = &payload.footnote_definition {
                            // TODO(prototype): put footnote definitions at the end of the document.
                            text.push_str("\n\n");
                            text.push_str(def);
                        }
                        editor.update(cx, |v, cx| v.insert_at_caret(&text, window, cx));
                        if let Some(w) = &payload.warning {
                            set_status(window, cx, w.clone());
                        }
                        doc.map(|doc| core.record_insertion(doc, payload.clone()))
                    });
                    if let Ok(Some(p)) = record {
                        let _ = p.await;
                    }
                }
                Err(e) => {
                    cx.update(|window, cx| set_status(window, cx, format!("Couldn't insert: {}", e.title))).ok();
                }
            }
        })
        .detach();
}


pub struct InsertPicker {
    editor: Entity<RichTextView>,
    doc: Option<DocId>,
    input: Entity<InputState>,
    results: Vec<EntrySummary>,
    _search: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

impl InsertPicker {
    pub fn new(editor: Entity<RichTextView>, doc: Option<DocId>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search your Common Book…"));
        let sub = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::Change => this.search(cx),
            InputEvent::PressEnter { .. } => {
                if let Some(first) = this.results.first().cloned() {
                    this.pick(&first, default_format(&first), window, cx);
                }
            }
            _ => {}
        });
        let mut p = InsertPicker { editor, doc, input, results: Vec::new(), _search: None, _subs: vec![sub] };
        p.search(cx);
        p
    }

    pub fn focus(&self, cx: &App) -> FocusHandle {
        self.input.focus_handle(cx)
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().to_string();
        let q = EntryQuery { text: (!text.trim().is_empty()).then_some(text), limit: 30, ..EntryQuery::default() };
        let pending = cb_ui_kit::core(cx).query_entries(q);
        self._search = Some(cx.spawn(async move |this, cx| {
            if let Ok(page) = pending.await {
                this.update(cx, |p, cx| {
                    p.results = page.items;
                    cx.notify();
                })
                .ok();
            }
        }));
    }

    fn pick(&mut self, e: &EntrySummary, format: InsertFormat, window: &mut Window, cx: &mut Context<Self>) {
        insert_entry(self.editor.clone(), self.doc, InsertTarget::Entry(e.id), format, CiteStyle::Pandoc, window, cx);
        let focus = self.editor.focus_handle(cx);
        with_workspace(window, cx, move |ws, window, cx| {
            ws.close_overlay(window, cx);
            window.focus(&focus, cx);
        });
    }
}

fn default_format(e: &EntrySummary) -> InsertFormat {
    if matches!(e.kind, EntryKind::Quote | EntryKind::Excerpt) {
        InsertFormat::BlockQuote
    } else {
        InsertFormat::OwnWords { force_original: false }
    }
}

impl Render for InsertPicker {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.results.iter().enumerate().map(|(ix, e)| {
            let (e1, e2, e3) = (e.clone(), e.clone(), e.clone());
            div()
                .id(("insert-row", ix))
                .p(px(10.))
                .rounded(px(8.))
                .hover(|s| s.bg(c(colors::HOVER)))
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .justify_between()
                        .child(div().font_weight(FontWeight::MEDIUM).child(e.title.clone()))
                        .child(shell::muted(format!("{:?}", e.kind))),
                )
                .child(div().text_size(px(12.5)).text_color(c(colors::TEXT_NAV)).line_clamp(3).child(e.display_text.clone()))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(4.))
                        .child(Button::new(("ins-default", ix)).label("Insert").xsmall().primary().on_click(cx.listener(
                            move |p, _, window, cx| p.pick(&e1, default_format(&e1), window, cx),
                        )))
                        .child(Button::new(("ins-cite", ix)).label("Citation").xsmall().ghost().on_click(cx.listener(
                            move |p, _, window, cx| p.pick(&e2, InsertFormat::CitationKey, window, cx),
                        )))
                        .child(Button::new(("ins-link", ix)).label("Link").xsmall().ghost().on_click(cx.listener(
                            move |p, _, window, cx| p.pick(&e3, InsertFormat::Link, window, cx),
                        ))),
                )
        });
        div()
            .w(px(640.))
            .h(px(520.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(12.))
            .rounded(px(12.))
            .border_1()
            .border_color(c(colors::BORDER))
            .bg(c(colors::POPOVER))
            .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child("Insert from Common Book"))
            .child(Input::new(&self.input))
            .child(div().id("insert-list").flex_1().overflow_y_scroll().flex().flex_col().gap(px(2.)).children(rows))
    }
}
