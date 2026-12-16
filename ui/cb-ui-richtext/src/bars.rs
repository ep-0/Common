//! Find bar (Ctrl+F, F3 / Shift+F3) and link bar (Ctrl+K), floating at the top right of the
//! editor. They sit outside the `RichText` key context so editor chords do not fire while typing
//! in them.
//!
//! TODO(prototype): replace, match case / whole word, link popover anchored at the selection.

use std::time::Instant;

use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
    Subscription, Window, div, px, rgb,
};

use cb_richtext::{Position, Selection};

use crate::{BAR_CONTEXT, CloseBar, FindNext, FindPrevious, RichTextView};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarKind {
    Find,
    Link,
}

pub(crate) struct Bar {
    pub kind: BarKind,
    pub input: Entity<InputState>,
    /// Index of the current find match in `RichTextView::highlights`.
    pub current: Option<usize>,
    _sub: Subscription,
}

impl RichTextView {
    /// Which bar is open, if any.
    pub fn open_bar_kind(&self) -> Option<BarKind> {
        self.bar.as_ref().map(|b| b.kind)
    }

    /// The find bar's query ("" when it is closed).
    pub fn find_query(&self, cx: &gpui_kit::App) -> String {
        match &self.bar {
            Some(b) if b.kind == BarKind::Find => b.input.read(cx).value().to_string(),
            _ => String::new(),
        }
    }

    /// Opens the find bar (prefilled with a short one-block selection) or the link bar
    /// (prefilled with the link under the caret), and focuses it.
    pub fn open_bar(&mut self, kind: BarKind, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_composition();
        if let Some(b) = &self.bar
            && b.kind == kind
        {
            let input = b.input.clone();
            input.update(cx, |s, cx| s.focus(window, cx));
            return;
        }
        if kind == BarKind::Link && self.read_only {
            return;
        }
        let initial = match kind {
            BarKind::Find => {
                let sel = self.editor.selection();
                let t = self.editor.selected_text();
                if sel.anchor.block == sel.head.block && !t.is_empty() && t.len() < 100 { t } else { String::new() }
            }
            BarKind::Link => self.editor.link_at_caret().map(|(_, _, l)| l.url.clone()).unwrap_or_default(),
        };
        let placeholder = if kind == BarKind::Find { "Find in essay" } else { "Paste or type a link" };
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        if !initial.is_empty() {
            input.update(cx, |s, cx| s.set_value(initial, window, cx));
        }
        let sub = cx.subscribe_in(&input, window, move |this, _, ev: &InputEvent, window, cx| match (kind, ev) {
            (BarKind::Find, InputEvent::Change) => {
                this.refresh_find(cx);
                this.find_from_caret(window, cx);
            }
            (BarKind::Find, InputEvent::PressEnter { shift, .. }) => this.find_step(!*shift, window, cx),
            (BarKind::Link, InputEvent::PressEnter { .. }) => this.apply_link(window, cx),
            _ => {}
        });
        input.update(cx, |s, cx| s.focus(window, cx));
        self.bar = Some(Bar { kind, input, current: None, _sub: sub });
        if kind == BarKind::Find {
            self.refresh_find(cx);
        }
        cx.notify();
    }

    /// Closes the bar, clears find highlights and returns focus to the text.
    pub fn close_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.bar = None;
        self.highlights.clear();
        self.focus_editor(window, cx);
        cx.notify();
    }

    /// Applies the link bar's address to the selection (empty removes the link).
    pub fn apply_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let url = match &self.bar {
            Some(b) if b.kind == BarKind::Link => b.input.read(cx).value().to_string(),
            _ => return,
        };
        self.set_link(Some(&url), window, cx);
        self.close_bar(window, cx);
    }

    /// Sets (Some) or removes (None) the link on the selection or under the caret.
    pub fn set_link(&mut self, url: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        self.commit_composition();
        self.editor.set_link(url, Instant::now());
        self.edited(window, cx);
    }

    /// Recomputes find matches for the current query (after edits and query changes).
    pub(crate) fn refresh_find(&mut self, cx: &mut Context<Self>) {
        let Some(bar) = &self.bar else { return };
        if bar.kind != BarKind::Find {
            return;
        }
        let q = bar.input.read(cx).value().to_string();
        self.highlights = self.editor.find(&q);
        if let Some(b) = &mut self.bar {
            b.current = b.current.filter(|c| *c < self.highlights.len());
        }
    }

    fn select_match(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some((block, r)) = self.highlights.get(ix).cloned() else { return };
        self.editor.set_selection(Selection {
            anchor: Position { block, offset: r.start },
            head: Position { block, offset: r.end },
        });
        if let Some(b) = &mut self.bar {
            b.current = Some(ix);
        }
        self.shared.borrow_mut().autoscroll = true;
        window.invalidate_character_coordinates();
        cx.emit(crate::RichTextEvent::SelectionChanged);
        cx.notify();
    }

    /// First match at or after the selection start.
    fn find_from_caret(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.highlights.is_empty() {
            if let Some(b) = &mut self.bar {
                b.current = None;
            }
            cx.notify();
            return;
        }
        let (s, _) = self.editor.ordered();
        let at = self.editor.ix(s.block);
        let ix = self
            .highlights
            .iter()
            .position(|(id, r)| {
                let bi = self.editor.ix(*id);
                bi > at || (bi == at && r.start >= s.offset)
            })
            .unwrap_or(0);
        self.select_match(ix, window, cx);
    }

    /// Next (or previous) match, wrapping around (F3 / Shift+F3, Enter / Shift+Enter).
    pub fn find_step(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.bar.as_ref().is_none_or(|b| b.kind != BarKind::Find) {
            self.open_bar(BarKind::Find, window, cx);
            return;
        }
        let n = self.highlights.len();
        if n == 0 {
            return;
        }
        let cur = self.bar.as_ref().and_then(|b| b.current);
        let ix = match cur {
            Some(c) if forward => (c + 1) % n,
            Some(c) => (c + n - 1) % n,
            None => {
                return self.find_from_caret(window, cx);
            }
        };
        self.select_match(ix, window, cx);
    }

    pub(crate) fn render_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let bar = self.bar.as_ref()?;
        let kind = bar.kind;
        let label = match kind {
            BarKind::Find => {
                let n = self.highlights.len();
                match bar.current {
                    Some(c) if n > 0 => format!("{} of {}", c + 1, n),
                    _ if n == 0 && !bar.input.read(cx).value().is_empty() => "No results".to_string(),
                    _ => format!("{n} found"),
                }
            }
            BarKind::Link => "Link".to_string(),
        };
        let mut row = div()
            .id("richtext-bar")
            .key_context(BAR_CONTEXT)
            .on_action(cx.listener(|this, _: &CloseBar, window, cx| this.close_bar(window, cx)))
            .on_action(cx.listener(|this, _: &FindNext, window, cx| this.find_step(true, window, cx)))
            .on_action(cx.listener(|this, _: &FindPrevious, window, cx| this.find_step(false, window, cx)))
            .absolute()
            .top(px(8.))
            .right(px(16.))
            .w(px(400.))
            .p(px(6.))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.))
            .bg(rgb(0x1A1B20))
            .border_1()
            .border_color(rgb(0x2A2B31))
            .rounded(px(8.))
            .child(div().flex_1().min_w_0().child(Input::new(&bar.input).small()))
            .child(div().text_size(px(12.)).text_color(rgb(0x9A9AA4)).child(label));
        row = match kind {
            BarKind::Find => row
                .child(
                    Button::new("find-prev")
                        .label("↑")
                        .xsmall()
                        .ghost()
                        .tooltip("Previous (Shift+F3)")
                        .on_click(cx.listener(|this, _, window, cx| this.find_step(false, window, cx))),
                )
                .child(
                    Button::new("find-next")
                        .label("↓")
                        .xsmall()
                        .ghost()
                        .tooltip("Next (F3)")
                        .on_click(cx.listener(|this, _, window, cx| this.find_step(true, window, cx))),
                ),
            BarKind::Link => row
                .child(
                    Button::new("link-apply")
                        .label("Apply")
                        .xsmall()
                        .primary()
                        .on_click(cx.listener(|this, _, window, cx| this.apply_link(window, cx))),
                )
                .child(
                    Button::new("link-remove")
                        .label("Remove")
                        .xsmall()
                        .ghost()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.set_link(None, window, cx);
                            this.close_bar(window, cx);
                        })),
                ),
        };
        let row = row.child(
            Button::new("bar-close")
                .label("✕")
                .xsmall()
                .ghost()
                .tooltip("Close (Esc)")
                .on_click(cx.listener(|this, _, window, cx| this.close_bar(window, cx))),
        );
        Some(row.into_any_element())
    }
}
