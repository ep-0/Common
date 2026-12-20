//! Find bar (Ctrl+F, F3 / Shift+F3), with a second row for replacing (Ctrl+H), and link bar (Ctrl+K),
//! floating at the top right of the editor. They sit outside the `RichText` key context so editor
//! chords do not fire while typing in them.
//!
//! TODO(prototype): link popover anchored at the selection.

use std::time::Instant;

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
    Subscription, Window, div,
};

use cb_richtext::{FindOptions, Position, Selection};

use crate::toolbar::u;
use crate::{BAR_CONTEXT, CloseBar, Find, FindNext, FindPrevious, Replace, ReplaceAll, RichTextView};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarKind {
    Find,
    Link,
}

pub(crate) struct Bar {
    pub kind: BarKind,
    pub input: Entity<InputState>,
    /// What to put in its place, while the find bar shows its second row.
    pub with: Option<Entity<InputState>>,
    /// Index of the current find match in `RichTextView::highlights`.
    pub current: Option<usize>,
    /// Said in place of the number of matches, until the next search.
    said: Option<String>,
    _subs: Vec<Subscription>,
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
            input.update(cx, |s, cx| {
                s.focus(window, cx);
                s.set_selected_range(0..s.value().len(), cx);
            });
            return;
        }
        if kind == BarKind::Link && self.locked() {
            return;
        }
        self.stop_following();
        // The words looked for before are offered again, selected, so typing replaces them.
        let initial = match kind {
            BarKind::Find => {
                let sel = self.editor.selection();
                // Without footnote marks and other things that are not letters.
                let t = self.editor.selected_text().replace(cb_richtext::inline::ATOM_CHAR, "");
                if sel.anchor.block == sel.head.block && !t.is_empty() && t.len() < 100 { t } else { self.last_find.clone() }
            }
            BarKind::Link => self.editor.link_at_caret().map(|(_, _, l)| l.url.clone()).unwrap_or_default(),
        };
        let placeholder = if kind == BarKind::Find { "Find in essay" } else { "Paste or type a link" };
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        if !initial.is_empty() {
            input.update(cx, |s, cx| {
                s.set_value(initial, window, cx);
                s.set_selected_range(0..s.value().len(), cx);
            });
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
        self.bar = Some(Bar { kind, input, with: None, current: None, said: None, _subs: vec![sub] });
        if kind == BarKind::Find {
            self.refresh_find(cx);
            self.current_from_selection();
        }
        cx.notify();
    }

    /// Opens the find bar with the row for replacing, and puts the keyboard where there is something to fill in.
    pub fn open_replace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_bar(BarKind::Find, window, cx);
        if self.locked() {
            return;
        }
        let found = !self.highlights.is_empty();
        let Some(bar) = &mut self.bar else { return };
        let with = match &bar.with {
            Some(with) => with.clone(),
            None => {
                let with = cx.new(|cx| InputState::new(window, cx).placeholder("Replace with"));
                bar._subs.push(cx.subscribe_in(&with, window, |this, _, ev: &InputEvent, window, cx| {
                    if let InputEvent::PressEnter { .. } = ev {
                        this.replace_current(window, cx);
                    }
                }));
                bar.with = Some(with.clone());
                with
            }
        };
        if found {
            with.update(cx, |s, cx| s.focus(window, cx));
        }
        cx.notify();
    }

    /// Shows or hides the row for replacing.
    fn toggle_replace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &mut self.bar {
            Some(bar) if bar.with.is_some() => {
                bar.with = None;
                bar._subs.truncate(1);
                let input = bar.input.clone();
                input.update(cx, |s, cx| s.focus(window, cx));
                cx.notify();
            }
            _ => self.open_replace(window, cx),
        }
    }

    /// What replaces a match, if the bar shows that row.
    fn replacement(&self, cx: &gpui_kit::App) -> Option<String> {
        let with = self.bar.as_ref()?.with.as_ref()?;
        // A pasted line break would be one in the middle of a paragraph.
        Some(with.read(cx).value().replace(['\r', '\n'], " "))
    }

    /// Replaces the match that is selected and goes to the next one.
    pub fn replace_current(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(with) = self.replacement(cx).filter(|_| !self.locked()) else { return };
        // The text may have been changed or the caret moved since.
        let Some(current) = self.bar.as_ref().and_then(|b| b.current).filter(|&c| self.is_selected(c)) else {
            return self.find_from_caret(window, cx);
        };
        let at = self.highlights[current].clone();
        self.editor.replace_match(at, &with, Instant::now());
        self.edited(window, cx);
        self.find_from_caret(window, cx);
    }

    /// Replaces every match. Ctrl+Z brings them all back at once.
    pub fn replace_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(with) = self.replacement(cx).filter(|_| !self.locked()) else { return };
        let n = self.editor.replace_all(&self.find_query(cx), self.find_options, &with, Instant::now());
        if n == 0 {
            return;
        }
        self.edited(window, cx);
        if let Some(bar) = &mut self.bar {
            bar.current = None;
            bar.said = Some(format!("{n} replaced"));
        }
        cx.notify();
    }

    /// Changes what counts as a match, and looks again.
    fn set_find_options(&mut self, options: FindOptions, window: &mut Window, cx: &mut Context<Self>) {
        self.find_options = options;
        self.refresh_find(cx);
        self.find_from_caret(window, cx);
    }

    /// Whether match `ix` is what is selected in the text.
    fn is_selected(&self, ix: usize) -> bool {
        let (s, e) = self.editor.ordered();
        self.highlights.get(ix).is_some_and(|(id, r)| s.block == *id && e.block == *id && s.offset == r.start && e.offset == r.end)
    }

    /// Takes the match that is already selected for the current one.
    fn current_from_selection(&mut self) {
        let at = (0..self.highlights.len()).find(|&ix| self.is_selected(ix));
        if let Some(bar) = &mut self.bar {
            bar.current = at;
        }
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
        if self.locked() {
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
        self.highlights = self.editor.find(&q, self.find_options);
        self.last_find = q;
        if let Some(b) = &mut self.bar {
            b.current = b.current.filter(|c| *c < self.highlights.len());
            b.said = None;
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
        let label = match (kind, &bar.said) {
            (BarKind::Link, _) => String::new(),
            (_, Some(said)) => said.clone(),
            _ => {
                let n = self.highlights.len();
                match bar.current {
                    Some(c) if n > 0 => format!("{} of {}", c + 1, n),
                    _ if n == 0 && !bar.input.read(cx).value().is_empty() => "Not found".to_string(),
                    _ if n == 0 => String::new(),
                    _ => format!("{n} found"),
                }
            }
        };
        let name = if kind == BarKind::Find { "Find in this essay" } else { "Link address" };
        let theme = cx.theme();
        let (ground, line, quiet) = (theme.popover, theme.border, theme.muted_foreground);
        let options = self.find_options;
        let option = |id: &'static str, icon: IconName, name: &'static str, on: bool| {
            Button::new(id).icon(icon).xsmall().ghost().selected(on).toggled(on).tooltip(name).accessibility_label(name)
        };
        let row = || div().flex().flex_row().items_center().gap(u(4.));
        let mut first = row();
        if kind == BarKind::Find && !self.locked() {
            let open = bar.with.is_some();
            let name = if open { "Hide replace" } else { "Replace (Ctrl+H)" };
            let icon = if open { IconName::ChevronDown } else { IconName::ChevronRight };
            first = first.child(
                Button::new("find-replace")
                    .icon(icon)
                    .xsmall()
                    .ghost()
                    .tooltip(name)
                    .accessibility_label(name)
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_replace(window, cx))),
            );
        }
        let mut first = first
            .child(div().flex_1().min_w_0().child(Input::new(&bar.input).small().aria_label(name)))
            .child(div().px(u(4.)).text_size(u(12.)).text_color(quiet).child(label));
        let panel = div()
            .id("richtext-bar")
            // The bar lies over the text, which would take the press and the keyboard.
            .occlude()
            .key_context(BAR_CONTEXT)
            .on_action(cx.listener(|this, _: &CloseBar, window, cx| this.close_bar(window, cx)))
            .on_action(cx.listener(|this, _: &FindNext, window, cx| this.find_step(true, window, cx)))
            .on_action(cx.listener(|this, _: &FindPrevious, window, cx| this.find_step(false, window, cx)))
            .on_action(cx.listener(|this, _: &Find, window, cx| this.open_bar(BarKind::Find, window, cx)))
            .on_action(cx.listener(|this, _: &Replace, window, cx| this.open_replace(window, cx)))
            .on_action(cx.listener(|this, _: &ReplaceAll, window, cx| this.replace_all(window, cx)))
            .w(u(420.))
            .max_w_full()
            .p(u(6.))
            .flex()
            .flex_col()
            .gap(u(6.))
            .bg(ground)
            .border_1()
            .border_color(line)
            .rounded(u(8.));
        first = match kind {
            BarKind::Find => first
                .child(option("find-case", IconName::CaseSensitive, "Match case", options.match_case).on_click(cx.listener(
                    move |this, _, window, cx| {
                        let to = FindOptions { match_case: !options.match_case, ..options };
                        this.set_find_options(to, window, cx);
                    },
                )))
                .child(option("find-words", IconName::WholeWord, "Whole words", options.whole_words).on_click(cx.listener(
                    move |this, _, window, cx| {
                        let to = FindOptions { whole_words: !options.whole_words, ..options };
                        this.set_find_options(to, window, cx);
                    },
                )))
                .child(
                    Button::new("find-prev")
                        .icon(IconName::ChevronUp)
                        .xsmall()
                        .ghost()
                        .tooltip("Previous (Shift+F3)")
                        .on_click(cx.listener(|this, _, window, cx| this.find_step(false, window, cx))),
                )
                .child(
                    Button::new("find-next")
                        .icon(IconName::ChevronDown)
                        .xsmall()
                        .ghost()
                        .tooltip("Next (F3)")
                        .on_click(cx.listener(|this, _, window, cx| this.find_step(true, window, cx))),
                ),
            BarKind::Link => first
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
        let first = first.child(
            Button::new("bar-close")
                .icon(IconName::Close)
                .xsmall()
                .ghost()
                .tooltip("Close (Esc)")
                .on_click(cx.listener(|this, _, window, cx| this.close_bar(window, cx))),
        );
        let second = bar.with.as_ref().map(|with| {
            let none = self.highlights.is_empty();
            let button = |id: &'static str, label: &'static str| Button::new(id).label(label).small().outline().disabled(none);
            row()
                // Under the box above it.
                .pl(u(28.))
                .child(div().flex_1().min_w_0().child(Input::new(with).small().aria_label("Replace with")))
                .child(
                    button("replace-one", "Replace")
                        .tooltip("Replace this one (Enter)")
                        .on_click(cx.listener(|this, _, window, cx| this.replace_current(window, cx))),
                )
                .child(
                    button("replace-all", "Replace all")
                        .tooltip("Replace all (Ctrl+Alt+Enter)")
                        .on_click(cx.listener(|this, _, window, cx| this.replace_all(window, cx))),
                )
        });
        // Beside the panel the text can be clicked.
        let place = div().absolute().top(u(8.)).left(u(16.)).right(u(16.)).flex().flex_row().justify_end();
        Some(place.child(panel.child(first).children(second)).into_any_element())
    }
}
