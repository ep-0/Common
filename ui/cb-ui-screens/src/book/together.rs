//! Several notes picked in the list, and what can be done with them together: begin an essay with them, or set them
//! aside for one.

use cb_types::{EntryId, EntryKind, EntrySummary, InsertPayload, InsertTarget, NoticeLevel};
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors, px};
use cb_ui_kit::{Screen, Workspace};
use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{
    AnyElement, ClickEvent, Context, ElementId, InteractiveElement as _, IntoElement, KeyboardButton, ParentElement as _,
    Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
};

use super::BookScreen;
use crate::essay::{default_format, last_essay};
use crate::{EssayScreen, cut, kind_icon};

/// Notes shown in the panel; the rest are only counted.
const SHOWN: usize = 50;

impl BookScreen {
    /// A click on a row, or Enter or Space on it. With Ctrl or Space a note is picked or left out, with Shift all from the
    /// last one; otherwise it is opened.
    pub(super) fn on_row(&mut self, id: EntryId, ev: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let held = ev.modifiers();
        let space = matches!(ev, ClickEvent::Keyboard(k) if k.button == KeyboardButton::Space);
        if held.shift {
            self.pick_to(id, held.control || held.platform, cx);
        } else if space || held.control || held.platform {
            self.pick(id, cx);
        } else {
            self.pick_from = Some(id);
            self.select(id, cx);
            if ev.is_keyboard() {
                self.came_from = window.focused(cx);
                return self.panel.focus(window, cx);
            }
        }
        if !ev.is_keyboard() {
            self.came_from = None;
            self.focus.focus(window, cx);
        }
    }

    pub(super) fn is_picked(&self, id: EntryId) -> bool {
        self.picked.iter().any(|e| e.id == id)
    }

    /// Picks a note, or leaves it out again. The open note is the first of them.
    pub fn pick(&mut self, id: EntryId, cx: &mut Context<Self>) {
        self.pick_from = Some(id);
        if self.picked.is_empty()
            && let Some(open) = self.entries.iter().find(|e| Some(e.id) == self.selected)
        {
            self.picked.push(open.clone());
            if open.id == id {
                return cx.notify();
            }
        }
        if self.is_picked(id) {
            self.picked.retain(|e| e.id != id);
        } else if let Some(e) = self.entries.iter().find(|e| e.id == id) {
            self.picked.push(e.clone());
        }
        self.show_picked(cx);
    }

    /// Picks the notes from the one picked last to this one, as they stand in the list; `more` keeps the others.
    pub fn pick_to(&mut self, id: EntryId, more: bool, cx: &mut Context<Self>) {
        let at = |id: EntryId| self.entries.iter().position(|e| e.id == id);
        let Some(to) = at(id) else { return };
        let from = self.pick_from.or(self.selected).and_then(at).unwrap_or(to);
        self.pick_from = Some(self.entries[from].id);
        if !more {
            self.picked.clear();
        }
        for ix in from.min(to)..=from.max(to) {
            if !self.is_picked(self.entries[ix].id) {
                self.picked.push(self.entries[ix].clone());
            }
        }
        self.show_picked(cx);
    }

    /// One note is shown as always; several take its place in the panel.
    fn show_picked(&mut self, cx: &mut Context<Self>) {
        match self.picked.as_slice() {
            [] => (self.selected, self.detail) = (None, None),
            [one] if self.selected == Some(one.id) => {}
            [one] => self.select(one.id, cx),
            _ => {
                (self.selected, self.detail, self.bears) = (None, None, None);
                self.menu_open = false;
            }
        }
        cx.notify();
    }

    pub fn clear_picked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.picked.clear();
        self.keys_to_the_list(window, cx);
        cx.notify();
    }

    /// The panel with the buttons goes, and the keyboard must not go with it.
    fn keys_to_the_list(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.panel.contains_focused(window, cx) {
            self.focus.focus(window, cx);
        }
    }

    /// A note changed or went.
    pub(super) fn follow_picked(&mut self, id: EntryId, now: Option<&EntrySummary>, cx: &mut Context<Self>) {
        let Some(ix) = self.picked.iter().position(|e| e.id == id) else { return };
        match now {
            Some(now) => self.picked[ix].clone_from(now),
            None => {
                self.picked.remove(ix);
                self.show_picked(cx);
            }
        }
        cx.notify();
    }

    /// The arrows with Shift: the rows from where it began to the next one.
    pub(super) fn pick_along(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !matches!(key, "up" | "down") {
            return false;
        }
        if self.picked.is_empty() {
            let Some(id) = self.note_in_hand(window).or(self.selected) else { return false };
            self.pick(id, cx);
        }
        self.walk(key, window, cx);
        if let Some(id) = self.note_in_hand(window) {
            self.pick_to(id, false, cx);
        }
        true
    }

    /// Begins an essay with the picked notes in it, in the order they were picked.
    pub fn essay_from_picked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.essay_from(self.picked.clone(), None, window, cx);
    }

    /// Begins an essay with these notes in it, in this order, and calls it `title`.
    pub(super) fn essay_from(
        &mut self,
        notes: Vec<EntrySummary>,
        title: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if std::mem::replace(&mut self.gathering, true) {
            return;
        }
        let core = cb_ui_kit::core(cx);
        let gathering = cx.spawn_in(window, async move |this, cx| {
            let (mut found, mut missing) = (Vec::<InsertPayload>::new(), Vec::<EntrySummary>::new());
            let mut cited = Vec::new();
            for note in notes {
                // One after the other: a work that was cited before is cited in short.
                match core.insert_cited(InsertTarget::Entry(note.id), default_format(note.kind), cited.clone()).await {
                    Ok(payload) => {
                        cited.extend(payload.footnote_definition.as_ref().and(payload.cite_key.clone()));
                        found.push(payload);
                    }
                    Err(_) => missing.push(note),
                }
            }
            this.update_in(cx, |this, window, cx| {
                this.gathering = false;
                if !found.is_empty() {
                    this.picked.clear();
                    this.keys_to_the_list(window, cx);
                }
                cx.notify();
                crate::with_workspace(window, cx, move |ws, window, cx| begin_essay(ws, found, &missing, title, window, cx));
            })
            .ok();
        });
        gathering.detach();
        cx.notify();
    }

    fn set_picked_aside(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(essay) = last_essay(cx) else { return };
        let ids = self.picked.iter().map(|e| e.id).collect();
        essay.update(cx, |e, cx| e.set_aside(ids, window, cx));
        self.clear_picked(window, cx);
    }

    /// What the panel shows while several notes are picked. `under` the list it has no list of its own.
    pub(super) fn render_picked(&self, under: bool, cx: &mut Context<Self>) -> AnyElement {
        let count = self.picked.len();
        let prose = cb_ui_kit::families(cx).prose;
        let rows = self.picked.iter().take(if under { 0 } else { SHOWN }).map(|e| {
            let id = e.id;
            let quote = matches!(e.kind, EntryKind::Quote | EntryKind::Excerpt);
            let text = div().flex_1().min_w_0().line_clamp(2).text_ellipsis().text_color(c(colors::TEXT_BODY)).child(e.display_text.clone());
            let text = if quote {
                text.font_family(prose.clone()).italic().text_size(px(15.)).line_height(px(22.))
            } else {
                text.text_size(px(13.)).line_height(px(19.))
            };
            let name = ElementId::from(SharedString::from(format!("leave-out-{id}")));
            div()
                .flex()
                .flex_row()
                .gap(px(8.))
                .child(shell::icon(kind_icon(e.kind), 14., colors::TEXT_MUTED))
                .child(text)
                .child(
                    shell::icon_button(name, IconName::X, 20., colors::TEXT_MUTED, format!("Leave out: {}", cut(&e.display_text, 60)))
                        .on_click(cx.listener(move |b, _, window, cx| {
                            b.pick(id, cx);
                            b.keys_to_the_list(window, cx);
                        })),
                )
        });
        let rows: Vec<_> = rows.collect();
        let aside = last_essay(cx).map(|e| format!("Set aside for “{}”", cut(&e.read(cx).title(), 26)));
        let panel = if under { div().w_full() } else { div().size_full() };
        panel
            .flex()
            .flex_col()
            .child(
                div()
                    .id("picked-count")
                    .role(Role::Status)
                    .aria_label(format!("{count} notes"))
                    .flex_none()
                    .h(px(if under { 32. } else { 44. }))
                    .px(px(20.))
                    .flex()
                    .items_center()
                    .text_size(px(12.5))
                    .text_color(c(colors::TEXT_NAV))
                    .child(format!("{count} notes")),
            )
            .children((!under).then(|| {
                cb_ui_kit::scrolls(
                    div()
                        .id("picked-notes")
                        .flex_1()
                        .min_h_0()
                        .px(px(20.))
                        .py(px(6.))
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .children(rows)
                        .children((count > SHOWN).then(|| shell::muted(format!("and {} more", count - SHOWN)))),
                )
            }))
            .child({
                let buttons = div().flex_none().px(px(16.)).py(px(10.));
                let buttons = if under { buttons.pt_0() } else { buttons.border_t_1().border_color(c(colors::BORDER)) };
                buttons
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(6.))
                    .child(
                        Button::new("picked-essay")
                            .label(if self.gathering { "Putting them together…" } else { "New essay from these" })
                            .tooltip("The notes go into a new essay in this order")
                            .small()
                            .primary()
                            .on_click(cx.listener(|b, _, window, cx| b.essay_from_picked(window, cx))),
                    )
                    .children(aside.map(|label| {
                        Button::new("picked-aside")
                            .label(label)
                            .small()
                            .outline()
                            .on_click(cx.listener(|b, _, window, cx| b.set_picked_aside(window, cx)))
                    }))
                    .child(
                        Button::new("picked-clear")
                            .label("Clear")
                            .tooltip("Pick none of them (Esc)")
                            .small()
                            .ghost()
                            .on_click(cx.listener(|b, _, window, cx| b.clear_picked(window, cx))),
                    )
            })
            .into_any_element()
    }
}

/// Opens a new essay with `found` in it and says what is missing.
fn begin_essay(
    ws: &mut Workspace,
    found: Vec<InsertPayload>,
    missing: &[EntrySummary],
    title: Option<String>,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    if !found.is_empty() {
        ws.open(Screen::Essay { doc: None }, window, cx);
        let essay = ws.active.and_then(|ix| ws.tabs.get(ix)).map(|t| t.view.view.clone());
        if let Some(Ok(essay)) = essay.map(|v| v.downcast::<EssayScreen>()) {
            essay.update(cx, |e, cx| e.begin_with(found, title, window, cx));
        }
    }
    let names: Vec<String> = missing.iter().map(|e| format!("“{}”", cut(&e.title, 40))).collect();
    match names.as_slice() {
        [] => {}
        [one] => ws.tell(format!("{one} could not be put into the essay."), NoticeLevel::Warning, cx),
        _ => ws.tell(format!("These could not be put into the essay: {}.", names.join(", ")), NoticeLevel::Warning, cx),
    }
}
