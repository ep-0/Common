//! Insert from Common Book (studio-ui.md §4.6): search notes, pick a format, insert at the caret.
//!
//! TODO(prototype): keyboard navigation of the list, preview pane, source (resource) targets.

use std::collections::HashMap;

use cb_types::{EntryId, EntryKind, EntryQuery, EntrySummary, InsertFormat, InsertTarget};
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors, px};
use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    App, AppContext as _, Context, ElementId, Entity, FocusHandle, Focusable as _, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window,
    div,
};

use crate::book::bears::BearsOn;
use crate::essay::used_in;
use crate::{EssayScreen, set_status, with_workspace};

/// Formats a note through the core and inserts it at the essay's caret (one undo step), with its source in a footnote,
/// then records the use.
pub fn insert_entry(
    essay: Entity<EssayScreen>,
    target: InsertTarget,
    format: InsertFormat,
    window: &mut Window,
    cx: &mut App,
) {
    // The essay itself may be asking for this, and cannot be read until it is done.
    window.defer(cx, move |window, cx| {
        let before = essay.read(cx).editor.read(cx).labels_before_caret();
        let pending = cb_ui_kit::core(cx).insert_cited(target, format, before);
        let inserting = window.spawn(cx, async move |cx| {
            let formatted = pending.await;
            cx.update(|window, cx| match formatted {
                Ok(payload) => essay.update(cx, |e, cx| {
                    let mut text = payload.text.clone();
                    if let Some(def) = &payload.footnote_definition {
                        text.push_str("\n\n");
                        text.push_str(def);
                    }
                    e.editor.update(cx, |v, cx| v.insert_at_caret(&text, window, cx));
                    if let Some(w) = &payload.warning {
                        set_status(window, cx, w.clone());
                    }
                    e.inserted(payload, window, cx);
                }),
                Err(e) => set_status(window, cx, format!("Couldn't insert: {}", e.title)),
            })
            .ok();
        });
        inserting.detach();
    });
}

/// What a note is picked for.
enum For {
    Essay(Entity<EssayScreen>),
    /// The notes that bear on a question; the question itself is not offered.
    Question(Entity<BearsOn>, EntryId),
}

pub struct InsertPicker {
    to: For,
    input: Entity<InputState>,
    results: Vec<EntrySummary>,
    /// For the results that are in an essay: "Used in: On time".
    used: HashMap<EntryId, String>,
    _search: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

impl InsertPicker {
    pub fn new(essay: Entity<EssayScreen>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::open(For::Essay(essay), window, cx)
    }

    /// Picks a note that bears on `question`.
    pub fn for_question(bears: Entity<BearsOn>, question: EntryId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::open(For::Question(bears, question), window, cx)
    }

    fn open(to: For, window: &mut Window, cx: &mut Context<Self>) -> Self {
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
        let mut p = InsertPicker { to, input, results: Vec::new(), used: HashMap::new(), _search: None, _subs: vec![sub] };
        p.search(cx);
        p
    }

    pub fn focus(&self, cx: &App) -> FocusHandle {
        self.input.focus_handle(cx)
    }

    /// The notes found, in the order they are shown.
    pub fn found(&self) -> Vec<EntryId> {
        self.results.iter().map(|e| e.id).collect()
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().to_string();
        let q = EntryQuery { text: (!text.trim().is_empty()).then_some(text), limit: 30, ..EntryQuery::default() };
        let pending = cb_ui_kit::core(cx).query_entries(q);
        self._search = Some(cx.spawn(async move |this, cx| {
            let Ok(page) = pending.await else { return };
            let placed: Vec<EntryId> = page.items.iter().filter(|e| e.placed_in_docs > 0).map(|e| e.id).collect();
            this.update(cx, |p, cx| {
                p.results = page.items;
                if let For::Question(_, question) = p.to {
                    p.results.retain(|e| e.id != question);
                }
                cx.notify();
            })
            .ok();
            for id in placed {
                let Ok(detail) = this.read_with(cx, |_, cx| cb_ui_kit::core(cx).entry_detail(id)) else { return };
                let Some(used) = detail.await.ok().flatten().and_then(|d| used_in(&d.placements)) else { continue };
                this.update(cx, |p, cx| {
                    p.used.insert(id, used);
                    cx.notify();
                })
                .ok();
            }
        }));
    }

    fn pick(&mut self, e: &EntrySummary, format: InsertFormat, window: &mut Window, cx: &mut Context<Self>) {
        let focus = match &self.to {
            For::Essay(essay) => {
                insert_entry(essay.clone(), InsertTarget::Entry(e.id), format, window, cx);
                Some(essay.focus_handle(cx))
            }
            For::Question(bears, _) => {
                bears.update(cx, |b, cx| b.put(e.clone(), window, cx));
                bears.read(cx).back(cx)
            }
        };
        with_workspace(window, cx, move |ws, window, cx| {
            ws.close_overlay(window, cx);
            if let Some(focus) = focus {
                window.focus(&focus, cx);
            }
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

/// A quiet sign that the note is in an essay already; its tooltip says which.
pub(crate) fn used_mark(id: impl Into<ElementId>, used: String) -> impl IntoElement {
    let name = SharedString::from(used);
    div()
        .id(id)
        .role(Role::Image)
        .aria_label(name.clone())
        .tooltip(move |window, cx| Tooltip::new(name.clone()).build(window, cx))
        .child(shell::icon(IconName::FileText, 14., colors::TEXT_MUTED))
}

impl Render for InsertPicker {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let for_essay = matches!(self.to, For::Essay(_));
        let (heading, add) = if for_essay { ("Insert from Common Book", "Insert") } else { ("Add a note", "Add") };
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
                        .gap(px(8.))
                        .child(div().flex_1().min_w_0().font_weight(FontWeight::MEDIUM).child(e.title.clone()))
                        .children(self.used.get(&e.id).cloned().map(|used| used_mark(("used-in", ix), used)))
                        .child(shell::muted(crate::kind_name(e.kind))),
                )
                .child(div().text_size(px(12.5)).text_color(c(colors::TEXT_NAV)).line_clamp(3).child(e.display_text.clone()))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(4.))
                        .child(Button::new(("ins-default", ix)).label(add).accessibility_label(format!("{add}: {}", e.title)).xsmall().primary().on_click(cx.listener(
                            move |p, _, window, cx| p.pick(&e1, default_format(&e1), window, cx),
                        )))
                        .children(for_essay.then(|| Button::new(("ins-cite", ix)).label("Citation").accessibility_label(format!("Insert a citation: {}", e.title)).xsmall().ghost().on_click(cx.listener(
                            move |p, _, window, cx| p.pick(&e2, InsertFormat::Footnote, window, cx),
                        ))))
                        .children(for_essay.then(|| Button::new(("ins-link", ix)).label("Link").accessibility_label(format!("Insert a link: {}", e.title)).xsmall().ghost().on_click(cx.listener(
                            move |p, _, window, cx| p.pick(&e3, InsertFormat::Link, window, cx),
                        )))),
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
            .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child(heading))
            .child(Input::new(&self.input).aria_label("Search your Common Book"))
            .child(cb_ui_kit::scrolls(div().id("insert-list").flex_1().flex().flex_col().gap(px(2.)).children(rows)))
    }
}
