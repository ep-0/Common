//! Command palette (Ctrl+P, studio-ui.md §4.5): commands plus `search_everything` hits.
//!
//! gpui-kit 1.0 has no Command/cmdk component, so this is a small custom list over `Input`.

use std::rc::Rc;

use cb_types::{SearchHit, SearchHitKind};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    Action, App, AppContext as _, Context, Entity, FocusHandle, Focusable, Global, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Role, ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Task,
    WeakEntity, Window, div,
};

use crate::shell;
use crate::theme::{c, colors, px};
use crate::workspace::{Screen, Workspace};

/// Something the palette offers to do to the page in front. Screens add theirs with [`add_page_commands`].
#[derive(Clone)]
pub struct PageCommand {
    pub label: &'static str,
    /// Whether it is about the page in front, and can be done now.
    pub about: fn(&Screen, &App) -> bool,
    pub action: Rc<dyn Action>,
}

/// The commands the screens added.
#[derive(Default)]
struct PageCommands(Vec<PageCommand>);
impl Global for PageCommands {}

/// Adds commands to the palette. Each is offered while a page it is about is in front, and runs there.
pub fn add_page_commands(cx: &mut App, commands: impl IntoIterator<Item = PageCommand>) {
    cx.default_global::<PageCommands>().0.extend(commands);
}

/// Commands that need no page.
#[derive(Default)]
struct Commands(Vec<(&'static str, Run)>);
impl Global for Commands {}

type Run = fn(&mut Window, &mut App);

/// So many of the books that were read are offered.
const READ_LAST: usize = 5;

/// Adds a command that the palette offers whatever is open.
pub fn add_command(cx: &mut App, label: &'static str, run: Run) {
    cx.default_global::<Commands>().0.push((label, run));
}

/// The commands about `page`.
pub(crate) fn page_commands(page: Option<&Screen>, cx: &App) -> Vec<PageCommand> {
    let all = cx.try_global::<PageCommands>().map(|c| c.0.as_slice()).unwrap_or_default();
    all.iter().filter(|c| page.is_some_and(|p| (c.about)(p, cx))).cloned().collect()
}

#[derive(Clone)]
enum Item {
    Open(&'static str, Screen),
    /// A command of the page in front.
    Page(PageCommand),
    Do(&'static str, Run),
    /// Bring back the essay deleted last (its title).
    Undelete(SharedString),
    Hit(SearchHit),
    /// The lessons for a book.
    Lessons(cb_types::CourseId, SharedString),
    /// A book that was read lately.
    Book(cb_types::BookId, SharedString),
}

impl Item {
    fn label(&self) -> SharedString {
        match self {
            Item::Open(l, _) => (*l).into(),
            Item::Page(c) => c.label.into(),
            Item::Do(l, _) => (*l).into(),
            Item::Undelete(title) => format!("Bring back “{title}”").into(),
            Item::Hit(h) => h.title.clone().into(),
            Item::Lessons(_, title) | Item::Book(_, title) => title.clone(),
        }
    }
    fn detail(&self) -> SharedString {
        match self {
            Item::Open(..) | Item::Page(_) | Item::Do(..) | Item::Undelete(_) => "Command".into(),
            Item::Lessons(..) => "Lessons".into(),
            Item::Book(..) => "Book".into(),
            Item::Hit(h) => match h.kind {
                SearchHitKind::Entry(_) => "Note".into(),
                SearchHitKind::Doc(_) => "Essay".into(),
                SearchHitKind::Turn { .. } => "Dialogue".into(),
            },
        }
    }
    fn screen(&self) -> Option<Screen> {
        Some(match self {
            Item::Open(_, s) => s.clone(),
            Item::Undelete(_) | Item::Page(_) | Item::Do(..) => return None,
            Item::Lessons(id, _) => Screen::Lessons { id: Some(*id) },
            Item::Book(id, _) => Screen::Reading { id: *id },
            Item::Hit(h) => match h.kind {
                // Opens the page; the note itself is not picked in its list.
                SearchHitKind::Entry(_) => Screen::Book,
                SearchHitKind::Doc(d) => Screen::Essay { doc: Some(d) },
                SearchHitKind::Turn { dialogue, .. } => Screen::Dialogue { id: Some(dialogue) },
            },
        })
    }
}

fn commands() -> Vec<Item> {
    vec![
        Item::Open("New essay", Screen::Essay { doc: None }),
        Item::Open("Open Common Book", Screen::Book),
        Item::Open("Lessons", Screen::Lessons { id: None }),
        Item::Open("New dialogue", Screen::Dialogue { id: None }),
        Item::Open("Capture a thought", Screen::Capture),
        Item::Open("Settings", Screen::Settings),
        Item::Open("Trash", Screen::Trash),
        Item::Open("Welcome", Screen::Welcome),
    ]
}

pub struct CommandPalette {
    workspace: WeakEntity<Workspace>,
    input: Entity<InputState>,
    hits: Vec<SearchHit>,
    selected: usize,
    commands_only: bool,
    deleted: Option<SharedString>,
    page: Vec<PageCommand>,
    /// The books there are lessons for. They are offered once something is typed.
    books: Vec<(cb_types::CourseId, SharedString)>,
    /// The books read last, for the same.
    read: Vec<(cb_types::BookId, SharedString)>,
    list: ScrollHandle,
    _search: Option<Task<()>>,
    _books: Task<()>,
    _subs: Vec<Subscription>,
}

impl CommandPalette {
    pub fn new(workspace: WeakEntity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search your writing, or type a command"));
        let sub = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::Change => this.query_changed(cx),
            InputEvent::PressEnter { .. } => this.run(this.selected, window, cx),
            _ => {}
        });
        let courses = crate::core(cx).courses();
        let read = crate::core(cx).books();
        let books = cx.spawn(async move |this, cx| {
            let books = courses.await.unwrap_or_default();
            let read = read.await.unwrap_or_default();
            this.update(cx, |p: &mut Self, cx| {
                p.books = books.into_iter().map(|b| (b.id, b.title.into())).collect();
                p.read = read.into_iter().take(READ_LAST).map(|b| (b.id, b.name().into())).collect();
                cx.notify();
            })
            .ok();
        });
        CommandPalette {
            workspace,
            input,
            hits: Vec::new(),
            selected: 0,
            commands_only: false,
            deleted: None,
            page: Vec::new(),
            books: Vec::new(),
            read: Vec::new(),
            list: ScrollHandle::new(),
            _search: None,
            _books: books,
            _subs: vec![sub],
        }
    }

    /// Ctrl+Shift+P: commands only, no search hits.
    pub fn commands_only(mut self, on: bool) -> Self {
        self.commands_only = on;
        self
    }

    /// The essay or dialogue deleted last, which can be brought back.
    pub fn deleted(mut self, title: Option<SharedString>) -> Self {
        self.deleted = title;
        self
    }

    /// What can be done to the page in front.
    pub fn page_commands(mut self, commands: Vec<PageCommand>) -> Self {
        self.page = commands;
        self
    }

    /// The rows listed, top to bottom (tests).
    pub fn labels(&self, cx: &App) -> Vec<SharedString> {
        self.items(cx).iter().map(Item::label).collect()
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
        self.list.scroll_to_item(self.selected);
        cx.notify();
    }

    fn query(&self, cx: &App) -> String {
        self.input.read(cx).value().to_string()
    }

    fn items(&self, cx: &App) -> Vec<Item> {
        let q = self.query(cx).to_lowercase();
        let added = cx.try_global::<Commands>().map(|c| c.0.as_slice()).unwrap_or_default();
        let mut items: Vec<Item> =
            commands().into_iter().chain(added.iter().map(|(label, run)| Item::Do(label, *run))).chain(self.page.iter().cloned().map(Item::Page)).chain(self.deleted.clone().map(Item::Undelete)).filter(|i| q.is_empty() || i.label().to_lowercase().contains(&q)).collect();
        if !q.is_empty() && !self.commands_only {
            let books = self.books.iter().filter(|(_, title)| title.to_lowercase().contains(&q));
            items.extend(books.map(|(id, title)| Item::Lessons(*id, title.clone())));
            let read = self.read.iter().filter(|(_, title)| title.to_lowercase().contains(&q) || "open a pdf".contains(&q));
            items.extend(read.map(|(id, title)| Item::Book(*id, title.clone())));
        }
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
                if let Item::Page(command) = item {
                    return ws.on_page(command.action.boxed_clone(), window, cx);
                }
                if let Item::Do(_, run) = item {
                    return window.defer(cx, run);
                }
                match screen {
                    Some(screen @ (Screen::Reading { .. } | Screen::Video { .. } | Screen::YouTube { .. } | Screen::Web { .. })) => {
                        ws.open_to_read(screen, window, cx)
                    }
                    Some(screen) => ws.open(screen, window, cx),
                    None => ws.undo_delete(window, cx),
                }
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
            .child(Input::new(&self.input).aria_label("Search your writing, or type a command"))
            .child(
                crate::scrolls(div().id("palette-list").flex().flex_col().children(items.into_iter().enumerate().map(
                    |(ix, item)| {
                        let name = format!("{}, {}", item.label(), item.detail());
                        div()
                            .id(("palette-item", ix))
                            .role(Role::ListBoxOption)
                            .aria_label(name)
                            .aria_selected(ix == selected)
                            .cursor_pointer()
                            .h(px(32.))
                            .px(px(10.))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .rounded(px(6.))
                            .when_sel(ix == selected)
                            .hover(|s| s.bg(c(colors::HOVER)))
                            .child(div().text_color(c(colors::TEXT)).child(item.label()))
                            .child(shell::muted(item.detail()))
                            .on_click(cx.listener(move |p, _, window, cx| p.run(ix, window, cx)))
                    },
                ))).tracked(&self.list),
            )
    }
}

trait SelExt: Sized {
    fn when_sel(self, on: bool) -> Self;
}
impl SelExt for gpui_kit::Stateful<gpui_kit::Div> {
    fn when_sel(self, on: bool) -> Self {
        if on { self.bg(c(colors::SELECTED)) } else { self }
    }
}
