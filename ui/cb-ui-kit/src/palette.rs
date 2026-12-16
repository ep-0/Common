//! Command palette (Ctrl+P, studio-ui.md §4.5): commands plus `search_everything` hits.
//!
//! gpui-kit 1.0 has no Command/cmdk component, so this is a small custom list over `Input`.
//! TODO(prototype): fuzzy ranking, sections, key-caps from bindings, recent items, scoping.

use cb_types::{SearchHit, SearchHitKind};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, FocusHandle, Focusable, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Task,
    WeakEntity, Window, div, px,
};

use crate::shell;
use crate::theme::{c, colors};
use crate::workspace::{Screen, Workspace};

#[derive(Clone)]
enum Item {
    Open(&'static str, Screen),
    Hit(SearchHit),
}

impl Item {
    fn label(&self) -> SharedString {
        match self {
            Item::Open(l, _) => (*l).into(),
            Item::Hit(h) => h.title.clone().into(),
        }
    }
    fn detail(&self) -> SharedString {
        match self {
            Item::Open(..) => "Command".into(),
            Item::Hit(h) => match h.kind {
                SearchHitKind::Entry(_) => "Note".into(),
                SearchHitKind::Doc(_) => "Essay".into(),
                SearchHitKind::Turn { .. } => "Dialogue".into(),
            },
        }
    }
    fn screen(&self) -> Screen {
        match self {
            Item::Open(_, s) => s.clone(),
            Item::Hit(h) => match h.kind {
                // TODO(prototype): select the note in the Book list.
                SearchHitKind::Entry(_) => Screen::Book,
                SearchHitKind::Doc(d) => Screen::Essay { doc: Some(d) },
                SearchHitKind::Turn { dialogue, .. } => Screen::Dialogue { id: Some(dialogue) },
            },
        }
    }
}

fn commands() -> Vec<Item> {
    vec![
        Item::Open("New essay", Screen::Essay { doc: None }),
        Item::Open("Open Common Book", Screen::Book),
        Item::Open("New dialogue", Screen::Dialogue { id: None }),
        Item::Open("Capture a thought", Screen::Capture),
        Item::Open("Open dialogues", Screen::Dialogue { id: None }),
        Item::Open("Settings", Screen::Settings),
        Item::Open("Welcome", Screen::Welcome),
    ]
}

pub struct CommandPalette {
    workspace: WeakEntity<Workspace>,
    input: Entity<InputState>,
    hits: Vec<SearchHit>,
    selected: usize,
    commands_only: bool,
    _search: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

impl CommandPalette {
    pub fn new(workspace: WeakEntity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search or run a command…"));
        let sub = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::Change => this.query_changed(cx),
            InputEvent::PressEnter { .. } => this.run(this.selected, window, cx),
            _ => {}
        });
        CommandPalette {
            workspace,
            input,
            hits: Vec::new(),
            selected: 0,
            commands_only: false,
            _search: None,
            _subs: vec![sub],
        }
    }

    /// Ctrl+Shift+P: commands only, no search hits.
    pub fn commands_only(mut self, on: bool) -> Self {
        self.commands_only = on;
        self
    }

    /// Number of rows currently listed (tests).
    pub fn item_count(&self, cx: &App) -> usize {
        self.items(cx).len()
    }

    fn move_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        let n = self.items(cx).len();
        if n == 0 {
            return;
        }
        self.selected = (self.selected.min(n - 1) as isize + delta).rem_euclid(n as isize) as usize;
        cx.notify();
    }

    fn query(&self, cx: &App) -> String {
        self.input.read(cx).value().to_string()
    }

    fn items(&self, cx: &App) -> Vec<Item> {
        let q = self.query(cx).to_lowercase();
        let mut items: Vec<Item> =
            commands().into_iter().filter(|i| q.is_empty() || i.label().to_lowercase().contains(&q)).collect();
        items.extend(self.hits.iter().cloned().map(Item::Hit));
        items
    }

    fn query_changed(&mut self, cx: &mut Context<Self>) {
        self.selected = 0;
        let q = self.query(cx);
        if self.commands_only || q.trim().len() < 2 {
            self.hits.clear();
            cx.notify();
            return;
        }
        let pending = crate::core(cx).search_everything(q, 20);
        self._search = Some(cx.spawn(async move |this, cx| {
            let hits = pending.await.unwrap_or_default();
            this.update(cx, |p, cx| {
                p.hits = hits;
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn run(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.items(cx).get(ix).cloned() else { return };
        let screen = item.screen();
        if let Some(ws) = self.workspace.upgrade() {
            ws.update(cx, |ws, cx| {
                ws.close_overlay(window, cx);
                ws.open(screen, window, cx);
            });
        }
    }
}

impl Focusable for CommandPalette {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.read(cx).focus_handle(cx)
    }
}

impl Render for CommandPalette {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let items = self.items(cx);
        let selected = self.selected.min(items.len().saturating_sub(1));
        div()
            .w(px(560.))
            .max_h(px(420.))
            .flex()
            .flex_col()
            .rounded(px(12.))
            .border_1()
            .border_color(c(colors::BORDER))
            .bg(c(colors::POPOVER))
            .p(px(8.))
            .gap(px(6.))
            .capture_key_down(cx.listener(|p, ev: &gpui_kit::KeyDownEvent, _, cx| {
                match ev.keystroke.key.as_str() {
                    "down" => p.move_selection(1, cx),
                    "up" => p.move_selection(-1, cx),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .child(Input::new(&self.input))
            .child(
                div().id("palette-list").flex().flex_col().overflow_y_scroll().children(items.into_iter().enumerate().map(
                    |(ix, item)| {
                        div()
                            .id(("palette-item", ix))
                            .h(px(32.))
                            .px(px(10.))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .rounded(px(6.))
                            .when_sel(ix == selected)
                            .hover(|s| s.bg(c(colors::HOVER)))
                            .cursor_pointer()
                            .child(div().text_color(c(colors::TEXT)).child(item.label()))
                            .child(shell::muted(item.detail()))
                            .on_click(cx.listener(move |p, _, window, cx| p.run(ix, window, cx)))
                    },
                )),
            )
    }
}

trait SelExt: Sized {
    fn when_sel(self, on: bool) -> Self;
}
impl SelExt for gpui_kit::Stateful<gpui_kit::Div> {
    fn when_sel(self, on: bool) -> Self {
        if on { self.bg(c(0x1F1F35)) } else { self }
    }
}
