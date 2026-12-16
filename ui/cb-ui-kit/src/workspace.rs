//! The window's root view: sidebar, title strip with tabs, content panel, status bar and one
//! overlay layer (capture, insert picker, command palette).
//!
//! Screens are created by the `ScreenFactory` that cb-ui-screens registers at startup.
//! TODO(prototype): session persistence (tabs), closed-tab stack, focus mode, F6 regions, "All essays…" rows,
//! key-caps from bindings, workspace menu, tab context menus and overflow.

use std::rc::Rc;
use std::time::Duration;

use cb_types::{CoreEvent, DialogueEvent, DialogueId, DialogueQuery, DocId, HostState, NoticeLevel, SystemStatus};
use gpui_kit::assets::IconName;
use gpui_kit::{
    AnyView, App, AppContext as _, Context, Entity, EntityId, EventEmitter, FocusHandle, Focusable, FontWeight, Global,
    InteractiveElement as _, IntoElement, KeyBinding, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, WeakEntity, Window, WindowControlArea, actions,
    div, px,
};

use crate::palette::CommandPalette;
use crate::shell::{self, WhenExt as _};
use crate::theme::{c, colors};

pub const CONTEXT: &str = "Workspace";

actions!(
    studio,
    [NewEssay, OpenBook, OpenDialogues, OpenSettings, OpenWelcome, Capture, OpenPalette, OpenPaletteCommands,
        CloseTab, NextTab, PrevTab, ToggleSidebar, CloseOverlay]
);

pub fn keymap() -> Vec<KeyBinding> {
    let c = Some(CONTEXT);
    vec![
        KeyBinding::new("ctrl-n", NewEssay, c),
        KeyBinding::new("ctrl-j", Capture, c),
        KeyBinding::new("ctrl-p", OpenPalette, c),
        KeyBinding::new("ctrl-shift-p", OpenPaletteCommands, c),
        KeyBinding::new("ctrl-e", OpenBook, c),
        KeyBinding::new("ctrl-w", CloseTab, c),
        KeyBinding::new("ctrl-tab", NextTab, c),
        KeyBinding::new("ctrl-shift-tab", PrevTab, c),
        KeyBinding::new("ctrl-\\", ToggleSidebar, c),
        KeyBinding::new("ctrl-,", OpenSettings, c),
        KeyBinding::new("escape", CloseOverlay, c),
        // Ctrl+S is bound in the essay context by cb-ui-screens (SaveEssay).
    ]
}

/// Events the workspace emits for screens that want them.
#[derive(Clone, Debug, PartialEq)]
pub enum WorkspaceEvent {
    /// A Common Book sidebar sub-row was clicked ("All notes", "Inbox", "Quotes", "Thoughts", "Questions", "Folios").
    /// TODO(prototype): BookScreen (cb-ui-screens) should subscribe and switch its view.
    BookView(SharedString),
}

/// Common Book sub-rows (studio-ui.md §2.2).
pub const BOOK_VIEWS: [&str; 6] = ["All notes", "Inbox", "Quotes", "Thoughts", "Questions", "Folios"];

/// The window narrower than this collapses the sidebar (studio-ui.md §2.1).
const NARROW: f32 = 1024.;

/// Everything the workspace can show. Tab screens get a tab; overlay screens are shown modally.
#[derive(Clone, Debug, PartialEq)]
pub enum Screen {
    Welcome,
    Essay { doc: Option<DocId> },
    Book,
    History { doc: DocId, title: String },
    Dialogue { id: Option<DialogueId> },
    Settings,
    /// Overlay: capture a thought.
    Capture,
}

impl Screen {
    pub fn is_overlay(&self) -> bool {
        matches!(self, Screen::Capture)
    }
    /// Singletons are focused instead of opened twice.
    pub fn is_singleton(&self) -> bool {
        matches!(self, Screen::Book | Screen::Settings | Screen::Welcome)
    }
    pub fn default_title(&self) -> SharedString {
        match self {
            Screen::Welcome => "Welcome".into(),
            Screen::Essay { .. } => "Untitled".into(),
            Screen::Book => "Common Book".into(),
            Screen::History { title, .. } => format!("History: {title}").into(),
            Screen::Dialogue { .. } => "Dialogue".into(),
            Screen::Settings => "Settings".into(),
            Screen::Capture => "Capture".into(),
        }
    }
    pub fn icon(&self) -> IconName {
        match self {
            Screen::Welcome => IconName::Sparkles,
            Screen::Essay { .. } => IconName::FileText,
            Screen::Book => IconName::BookOpen,
            Screen::History { .. } => IconName::Clock,
            Screen::Dialogue { .. } => IconName::MessagesSquare,
            Screen::Settings => IconName::Settings,
            Screen::Capture => IconName::Plus,
        }
    }
    fn same_tab(&self, other: &Screen) -> bool {
        match (self, other) {
            (Screen::Essay { doc: Some(a) }, Screen::Essay { doc: Some(b) }) => a == b,
            (Screen::Dialogue { id: Some(a) }, Screen::Dialogue { id: Some(b) }) => a == b,
            (Screen::History { doc: a, .. }, Screen::History { doc: b, .. }) => a == b,
            (a, b) => a.is_singleton() && a == b,
        }
    }
}

/// A screen instance as created by the factory.
pub struct ScreenView {
    pub view: AnyView,
    pub focus: Option<FocusHandle>,
}

/// Builds screen views; registered by cb-ui-screens (`cb_ui_screens::register`).
#[derive(Clone)]
pub struct ScreenFactory(pub Rc<dyn Fn(&Screen, &mut Window, &mut App) -> ScreenView>);
impl Global for ScreenFactory {}

pub fn set_screen_factory(cx: &mut App, f: impl Fn(&Screen, &mut Window, &mut App) -> ScreenView + 'static) {
    cx.set_global(ScreenFactory(Rc::new(f)));
}

/// The workspace of the (single) main window, for screens that need to talk to it.
struct ActiveWorkspace(WeakEntity<Workspace>);
impl Global for ActiveWorkspace {}

pub struct Tab {
    pub screen: Screen,
    pub title: SharedString,
    pub view: ScreenView,
}

pub struct Workspace {
    pub tabs: Vec<Tab>,
    pub active: Option<usize>,
    overlay: Option<ScreenView>,
    sidebar_open: bool,
    /// Left status slot (set by the active screen).
    pub status_left: SharedString,
    status: Option<SystemStatus>,
    /// Info/Warning/Error notice shown in the system slot for 8 s.
    notice: Option<(SharedString, NoticeLevel)>,
    /// A warning that waits for the user (footer "· needs attention"); cleared when Settings opens.
    attention: bool,
    /// Most recently focused first (tab view ids).
    mru: Vec<EntityId>,
    /// Sidebar sub-rows: recent essays (id, title, exists) and recent dialogues (id, title).
    pub recent_essays: Vec<(DocId, SharedString, bool)>,
    pub recent_dialogues: Vec<(DialogueId, SharedString)>,
    /// The Common Book sub-row last clicked.
    pub book_view: SharedString,
    focus: FocusHandle,
    _poll: Task<()>,
    _notice_timer: Option<Task<()>>,
    _lists: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<WorkspaceEvent> for Workspace {}

impl Focusable for Workspace {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Workspace {
    /// Creates the workspace and opens `first` (Welcome on first run, else an essay or the Book).
    pub fn new(first: Screen, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let weak = cx.entity().downgrade();
        cx.set_global(ActiveWorkspace(weak));
        let sub = crate::events::subscribe(cx, |ws: &mut Workspace, ev, cx| ws.on_core_event(ev, cx));
        // The event pump delivers SystemStatus changes; this slow poll is only a fallback for a core that
        // emits none (e.g. FakeCore before any change).
        let poll = cx.spawn(async move |this, cx| {
            loop {
                let core = cx.update(|cx| crate::core(cx));
                if let Ok(s) = core.system_status().await {
                    if this.update(cx, |ws, cx| {
                        ws.status = Some(s);
                        cx.notify();
                    })
                    .is_err()
                    {
                        return;
                    }
                }
                cx.background_executor().timer(Duration::from_secs(15)).await;
            }
        });
        let mut ws = Workspace {
            tabs: Vec::new(),
            active: None,
            overlay: None,
            sidebar_open: true,
            status_left: SharedString::default(),
            status: None,
            notice: None,
            attention: false,
            mru: Vec::new(),
            recent_essays: Vec::new(),
            recent_dialogues: Vec::new(),
            book_view: BOOK_VIEWS[0].into(),
            focus: cx.focus_handle(),
            _poll: poll,
            _notice_timer: None,
            _lists: None,
            _subs: vec![sub],
        };
        ws.open(first, window, cx);
        ws.refresh_lists(cx);
        ws
    }

    /// Routes one core event (studio-ui.md §2.4, §8.1).
    fn on_core_event(&mut self, ev: &CoreEvent, cx: &mut Context<Self>) {
        match ev {
            CoreEvent::System(s) => {
                self.status = Some(s.clone());
                cx.notify();
            }
            CoreEvent::Notice(n) => {
                if n.level == NoticeLevel::Success {
                    return; // R5: dropped.
                }
                if n.level == NoticeLevel::Warning {
                    self.attention = true;
                }
                // TODO(prototype): Notification for errors that need a decision; Recent messages list.
                self.notice = Some((n.title.clone().into(), n.level));
                self._notice_timer = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(Duration::from_secs(8)).await;
                    this.update(cx, |ws, cx| {
                        ws.notice = None;
                        cx.notify();
                    })
                    .ok();
                }));
                cx.notify();
            }
            CoreEvent::DocMoved { .. } | CoreEvent::Dialogue(DialogueEvent::TurnFinished { .. }) => {
                // TODO(prototype): close the tab of a trashed essay, "Moved to trash · Undo".
                self.refresh_lists(cx);
            }
            _ => {}
        }
    }

    /// Reloads the sidebar's recent essays (3) and recent dialogues (4).
    pub fn refresh_lists(&mut self, cx: &mut Context<Self>) {
        let core = crate::core(cx);
        let docs = core.recent_docs(3);
        let dialogues =
            core.list_dialogues(DialogueQuery { text: None, include_archived: false, offset: 0, limit: 4 });
        self._lists = Some(cx.spawn(async move |this, cx| {
            let docs = docs.await.unwrap_or_default();
            let dialogues = dialogues.await.map(|p| p.items).unwrap_or_default();
            this.update(cx, |ws, cx| {
                ws.recent_essays =
                    docs.into_iter().map(|d| (d.meta.id, title_or_untitled(&d.meta.title), d.exists)).collect();
                ws.recent_dialogues = dialogues.into_iter().map(|d| (d.id, title_or_untitled(&d.title))).collect();
                cx.notify();
            })
            .ok();
        }));
    }

    /// The main window's workspace, if one exists.
    pub fn global(cx: &App) -> Option<Entity<Workspace>> {
        cx.try_global::<ActiveWorkspace>().and_then(|w| w.0.upgrade())
    }

    /// Opens (or focuses) a screen.
    pub fn open(&mut self, screen: Screen, window: &mut Window, cx: &mut Context<Self>) {
        if screen.is_overlay() {
            let view = build(&screen, window, cx);
            self.show_overlay(view, window, cx);
            return;
        }
        if let Some(ix) = self.tabs.iter().position(|t| t.screen.same_tab(&screen)) {
            self.activate(ix, window, cx);
            return;
        }
        let view = build(&screen, window, cx);
        self.tabs.push(Tab { title: screen.default_title(), screen, view });
        self.activate(self.tabs.len() - 1, window, cx);
    }

    pub fn activate(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if ix >= self.tabs.len() {
            return;
        }
        self.active = Some(ix);
        self.status_left = SharedString::default();
        let id = self.tabs[ix].view.view.entity_id();
        self.mru.retain(|e| *e != id);
        self.mru.insert(0, id);
        if self.tabs[ix].screen == Screen::Settings {
            self.attention = false;
        }
        // Screens without a focus handle leave focus on the workspace so the shell keymap still works.
        match &self.tabs[ix].view.focus {
            Some(f) => window.focus(f, cx),
            None => window.focus(&self.focus, cx),
        }
        cx.notify();
    }

    pub fn close_tab(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if ix >= self.tabs.len() {
            return;
        }
        // TODO(prototype): ask to save unsaved essays (autosave covers the prototype).
        let gone = self.tabs.remove(ix);
        let gone_id = gone.view.view.entity_id();
        self.mru.retain(|e| *e != gone_id);
        self.active = if self.tabs.is_empty() { None } else { Some(ix.min(self.tabs.len() - 1)) };
        if let Some(a) = self.active {
            self.activate(a, window, cx);
        } else {
            window.focus(&self.focus, cx);
        }
        self.refresh_lists(cx);
        cx.notify();
    }

    /// Focuses the most recently focused tab matching `pred`.
    fn focus_recent_tab(&mut self, pred: fn(&Screen) -> bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let found = self.mru.iter().find_map(|id| {
            self.tabs.iter().position(|t| t.view.view.entity_id() == *id && pred(&t.screen))
        });
        match found.or_else(|| self.tabs.iter().position(|t| pred(&t.screen))) {
            Some(ix) => {
                self.activate(ix, window, cx);
                true
            }
            None => false,
        }
    }

    /// Sidebar "Essays": the most recently focused essay tab, else the most recent essay, else a new one.
    pub fn go_essays(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.focus_recent_tab(|s| matches!(s, Screen::Essay { .. }), window, cx) {
            return;
        }
        let doc = self.recent_essays.iter().find(|e| e.2).map(|e| e.0);
        self.open(Screen::Essay { doc }, window, cx);
    }

    /// Sidebar "Dialogues": the most recently focused dialogue tab, else the most recent dialogue, else a new one.
    pub fn go_dialogues(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.focus_recent_tab(|s| matches!(s, Screen::Dialogue { .. }), window, cx) {
            return;
        }
        let id = self.recent_dialogues.first().map(|d| d.0);
        self.open(Screen::Dialogue { id }, window, cx);
    }

    /// Opens the Common Book on one of its sub-views.
    pub fn go_book_view(&mut self, view: SharedString, window: &mut Window, cx: &mut Context<Self>) {
        self.book_view = view.clone();
        self.open(Screen::Book, window, cx);
        cx.emit(WorkspaceEvent::BookView(view));
    }

    pub fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar_open = !self.sidebar_open;
        cx.notify();
    }

    pub fn sidebar_open(&self) -> bool {
        self.sidebar_open
    }

    /// Renames the tab whose view is `view` (screens call this when their title changes).
    pub fn set_title_for(&mut self, view: &AnyView, title: impl Into<SharedString>, cx: &mut Context<Self>) {
        let title = title.into();
        for t in &mut self.tabs {
            if t.view.view.entity_id() == view.entity_id() {
                t.title = title.clone();
            }
        }
        cx.notify();
    }

    /// Replaces the screen key of the tab showing `view` (an essay that got its DocId).
    pub fn set_screen_for(&mut self, view: &AnyView, screen: Screen, cx: &mut Context<Self>) {
        for t in &mut self.tabs {
            if t.view.view.entity_id() == view.entity_id() {
                t.screen = screen.clone();
            }
        }
        cx.notify();
    }

    pub fn set_status(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.status_left = text.into();
        cx.notify();
    }

    pub fn show_overlay(&mut self, view: ScreenView, window: &mut Window, cx: &mut Context<Self>) {
        match &view.focus {
            Some(f) => window.focus(f, cx),
            None => window.focus(&self.focus, cx),
        }
        self.overlay = Some(view);
        cx.notify();
    }

    pub fn close_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.overlay.take().is_some() {
            match self.active.and_then(|a| self.tabs.get(a)).and_then(|t| t.view.focus.clone()) {
                Some(f) => window.focus(&f, cx),
                None => window.focus(&self.focus, cx),
            }
            cx.notify();
        }
    }

    pub fn has_overlay(&self) -> bool {
        self.overlay.is_some()
    }

    pub fn open_palette(&mut self, commands_only: bool, window: &mut Window, cx: &mut Context<Self>) {
        let ws = cx.entity().downgrade();
        let palette = cx.new(|cx| CommandPalette::new(ws, window, cx).commands_only(commands_only));
        let focus = palette.read(cx).focus_handle(cx);
        self.show_overlay(ScreenView { view: palette.into(), focus: Some(focus) }, window, cx);
    }

    pub fn active_screen(&self) -> Option<&Screen> {
        self.active.and_then(|a| self.tabs.get(a)).map(|t| &t.screen)
    }

    /// Footer model button: (dot colour, hollow, text).
    fn model_line(&self) -> (u32, bool, String) {
        let Some(s) = &self.status else { return (colors::TEXT_MUTED, true, "Local AI · checking".into()) };
        let model = s.lanes.iter().find_map(|l| l.model.clone()).unwrap_or_else(|| "qwen3.5:9b".into());
        if self.attention {
            return (colors::WARN, false, format!("{model} · needs attention"));
        }
        match &s.host {
            HostState::External { .. } | HostState::Owned { .. } => (colors::OK, false, format!("{model} · ready")),
            HostState::Probing | HostState::Starting { .. } => (colors::ACCENT, false, format!("{model} · loading")),
            _ => (colors::TEXT_MUTED, true, format!("{model} · not running")),
        }
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let active = self.active_screen().cloned();
        let is = |f: fn(&Screen) -> bool| active.as_ref().is_some_and(f);
        let in_essays = is(|s| matches!(s, Screen::Essay { .. }));
        let in_book = is(|s| matches!(s, Screen::Book | Screen::History { .. }));
        let in_dialogues = is(|s| matches!(s, Screen::Dialogue { .. }));
        let in_settings = is(|s| matches!(s, Screen::Settings));
        let (dot, hollow, model) = self.model_line();
        let me = cx.entity().downgrade();
        let go = move |screen: Screen| {
            let me = me.clone();
            move |_: &gpui_kit::ClickEvent, window: &mut Window, cx: &mut App| {
                let screen = screen.clone();
                me.update(cx, |ws, cx| ws.open(screen, window, cx)).ok();
            }
        };

        // Essays sub-rows: unsaved open essays, then the 3 most recent essays.
        let mut essay_rows: Vec<(SharedString, Screen, bool, bool)> = Vec::new();
        if in_essays {
            for t in &self.tabs {
                if t.screen == (Screen::Essay { doc: None }) {
                    essay_rows.push((t.title.clone(), t.screen.clone(), active.as_ref() == Some(&t.screen), true));
                }
            }
            for (id, title, exists) in &self.recent_essays {
                let screen = Screen::Essay { doc: Some(*id) };
                // An open tab's title is fresher than the recent list's.
                let title = self.tabs.iter().find(|t| t.screen == screen).map_or(title.clone(), |t| t.title.clone());
                essay_rows.push((title, screen.clone(), active.as_ref() == Some(&screen), *exists));
            }
            // An open essay that is not among the recent ones still shows (it is the current one).
            if let Some(a @ Screen::Essay { doc: Some(_) }) = &active
                && !essay_rows.iter().any(|r| &r.1 == a)
                && let Some(t) = self.tabs.iter().find(|t| &t.screen == a)
            {
                essay_rows.insert(0, (t.title.clone(), a.clone(), true, true));
            }
        }
        // Dialogue sub-rows: new (unsaved) dialogue tabs, then the 4 most recent dialogues.
        let mut dialogue_rows: Vec<(SharedString, Screen, bool)> = Vec::new();
        if in_dialogues {
            for t in &self.tabs {
                if t.screen == (Screen::Dialogue { id: None }) {
                    dialogue_rows.push((t.title.clone(), t.screen.clone(), active.as_ref() == Some(&t.screen)));
                }
            }
            for (id, title) in &self.recent_dialogues {
                let screen = Screen::Dialogue { id: Some(*id) };
                dialogue_rows.push((title.clone(), screen.clone(), active.as_ref() == Some(&screen)));
            }
            if let Some(a @ Screen::Dialogue { id: Some(_) }) = &active
                && !dialogue_rows.iter().any(|r| &r.1 == a)
                && let Some(t) = self.tabs.iter().find(|t| &t.screen == a)
            {
                dialogue_rows.insert(0, (t.title.clone(), a.clone(), true));
            }
        }
        let book_view = self.book_view.clone();

        div()
            .id("sidebar")
            .w(px(240.))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .bg(c(colors::APP_BG))
            // Header 40: brand tile, name, collapse button; the rest drags the window.
            .child(
                div()
                    .h(px(40.))
                    .pl(px(16.))
                    .pr(px(8.))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .window_control_area(WindowControlArea::Drag)
                    .child(
                        div()
                            .size(px(20.))
                            .rounded(px(5.))
                            .bg(c(colors::BRAND))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(shell::icon(IconName::BookOpen, 12., 0xFFFFFF)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(c(colors::TEXT_STRONG))
                            // TODO(prototype): workspace menu (Open essays folder, Reveal data folder, Settings, Quit).
                            .child("Common Book"),
                    )
                    .child(
                        div()
                            .id("collapse-sidebar")
                            .size(px(28.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(6.))
                            .hover(|s| s.bg(c(colors::HOVER)))
                            .cursor_pointer()
                            .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(shell::icon(IconName::PanelLeft, 14., colors::TEXT_MUTED))
                            .on_click(cx.listener(|ws, _, _, cx| ws.toggle_sidebar(cx))),
                    ),
            )
            // Search trigger (opens the palette).
            .child(
                div().px(px(8.)).pt(px(6.)).child(
                    div()
                        .id("sidebar-search")
                        .h(px(32.))
                        .px(px(10.))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.))
                        .rounded(px(6.))
                        .bg(c(colors::HOVER))
                        .cursor_pointer()
                        .child(shell::icon(IconName::Search, 14., colors::TEXT_MUTED))
                        .child(
                            div()
                                .flex_1()
                                .text_size(px(11.5))
                                .text_color(c(colors::TEXT_MUTED))
                                .child("Search or run a command…"),
                        )
                        .child(shell::kbd("Ctrl P"))
                        .on_click(cx.listener(|ws, _, window, cx| ws.open_palette(false, window, cx))),
                ),
            )
            .child(
                div().px(px(8.)).pt(px(8.)).child(
                    div()
                        .id("nav-capture")
                        .h(px(30.))
                        .pl(px(10.))
                        .pr(px(8.))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(10.))
                        .rounded(px(6.))
                        .text_size(px(13.))
                        .text_color(c(colors::TEXT_NAV))
                        .hover(|s| s.bg(c(colors::HOVER)))
                        .cursor_pointer()
                        .child(shell::icon(IconName::Plus, 16., colors::ACCENT))
                        .child(div().flex_1().child("Capture a thought"))
                        .child(shell::kbd("Ctrl J"))
                        // TODO(prototype): prewarm(Primary) on open (§4.7).
                        .on_click(go(Screen::Capture)),
                ),
            )
            .child(
                div()
                    .id("sidebar-body")
                    .flex_1()
                    .overflow_y_scroll()
                    .px(px(8.))
                    .pt(px(18.))
                    .pb(px(12.))
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(shell::nav_row(
                        "nav-essays",
                        Some(IconName::FileText),
                        "Essays",
                        in_essays,
                        false,
                        cx.listener(|ws, _, window, cx| ws.go_essays(window, cx)),
                    ))
                    .children(essay_rows.into_iter().enumerate().map(|(ix, (title, screen, on, exists))| {
                        let row = shell::nav_row(("nav-essay", ix), None, title, on, true, go(screen));
                        // TODO(prototype): popover "Can't find this file…" + Remove from list (forget_recent).
                        if exists { row } else { row.text_color(c(colors::TEXT_MUTED)) }
                    }))
                    .child(shell::nav_row(
                        "nav-book",
                        Some(IconName::BookOpen),
                        "Common Book",
                        in_book,
                        false,
                        go(Screen::Book),
                    ))
                    .when_some_else(in_book, |d| {
                        d.children(BOOK_VIEWS.iter().enumerate().map(|(ix, name)| {
                            let view: SharedString = (*name).into();
                            let on = view == book_view;
                            let v = view.clone();
                            // TODO(prototype): Inbox new-items dot, folio list, context menus.
                            shell::nav_row(
                                ("nav-book-view", ix),
                                None,
                                view,
                                on,
                                true,
                                cx.listener(move |ws, _, window, cx| ws.go_book_view(v.clone(), window, cx)),
                            )
                        }))
                    })
                    .child(shell::nav_row(
                        "nav-dialogues",
                        Some(IconName::MessagesSquare),
                        "Dialogues",
                        in_dialogues,
                        false,
                        cx.listener(|ws, _, window, cx| ws.go_dialogues(window, cx)),
                    ))
                    .children(dialogue_rows.into_iter().enumerate().map(|(ix, (title, screen, on))| {
                        shell::nav_row(("nav-dialogue", ix), None, title, on, true, go(screen))
                    })),
            )
            // Footer 28: model status + settings gear.
            .child(
                div()
                    .h(px(28.))
                    .flex_none()
                    .px(px(8.))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .id("model-button")
                            .h(px(24.))
                            .px(px(4.))
                            .rounded(px(6.))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.))
                            .text_size(px(12.))
                            .text_color(c(colors::TEXT_MUTED))
                            .hover(|s| s.bg(c(colors::HOVER)))
                            .cursor_pointer()
                            .child(if hollow {
                                div().size(px(6.)).rounded_full().border_1().border_color(c(dot))
                            } else {
                                div().size(px(6.)).rounded_full().bg(c(dot))
                            })
                            .child(model)
                            .on_click(go(Screen::Settings)),
                    )
                    .child(
                        div()
                            .id("settings-gear")
                            .size(px(26.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(6.))
                            .when_some_else(in_settings, |d| d.bg(c(colors::HOVER)))
                            .hover(|s| s.bg(c(colors::HOVER)))
                            .cursor_pointer()
                            .child(shell::icon(
                                IconName::Settings,
                                14.,
                                if in_settings { colors::TEXT_STRONG } else { colors::TEXT_NAV },
                            ))
                            .on_click(go(Screen::Settings)),
                    ),
            )
    }

    fn render_title_strip(&self, sidebar_shown: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs = self.tabs.iter().enumerate().map(|(ix, t)| {
            let on = Some(ix) == self.active;
            shell::tab(
                ("tab", ix),
                t.screen.icon(),
                t.title.clone(),
                on,
                cx.listener(move |ws, _, window, cx| ws.activate(ix, window, cx)),
                cx.listener(move |ws, _, window, cx| ws.close_tab(ix, window, cx)),
            )
        });
        div()
            .id("title-strip")
            .h(px(40.))
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(2.))
            .bg(c(colors::APP_BG))
            .when_some_else(!sidebar_shown, |d| {
                d.child(
                    div()
                        .id("expand-sidebar")
                        .size(px(28.))
                        .ml(px(6.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.))
                        .hover(|s| s.bg(c(colors::HOVER)))
                        .cursor_pointer()
                        .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(shell::icon(IconName::PanelLeft, 14., colors::TEXT_NAV))
                        .on_click(cx.listener(|ws, _, _, cx| {
                            ws.sidebar_open = true;
                            cx.notify();
                        })),
                )
            })
            // TODO(prototype): horizontal scrolling + overflow menu when tabs would eat the 48 px drag area.
            .child(div().flex().flex_row().items_center().gap(px(2.)).min_w_0().overflow_hidden().children(tabs))
            .child(
                div()
                    .id("new-tab")
                    .size(px(26.))
                    .flex_none()
                    .ml(px(2.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.))
                    .hover(|s| s.bg(c(colors::HOVER)))
                    .cursor_pointer()
                    .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(shell::icon(IconName::Plus, 14., colors::TEXT_NAV))
                    // TODO(prototype): menu (New essay / New dialogue / Open essay).
                    .on_click(cx.listener(|ws, _, window, cx| ws.open(Screen::Essay { doc: None }, window, cx))),
            )
            .child(div().flex_1().min_w(px(48.)).h_full().window_control_area(WindowControlArea::Drag))
            .child(div().flex_none().h_full().child(shell::caption_buttons()))
    }

    /// The system slot (studio-ui.md §2.4 right), highest priority first.
    fn render_status_right(&self) -> gpui_kit::Div {
        let text = |t: SharedString, color: u32| div().text_color(c(color)).child(t);
        let host_line = self.status.as_ref().and_then(|s| match &s.host {
            HostState::NotInstalled | HostState::Unreachable { .. } => Some("Local AI isn't running"),
            HostState::Probing | HostState::Starting { .. } => Some("Starting local AI…"),
            _ if !s.network_enabled => Some("Offline"),
            _ if s.dialogue_active && s.lanes.len() < 2 => Some("Background work waits while you talk"),
            _ => None,
        });
        let row = div().flex().flex_row().items_center().gap(px(6.));
        match (host_line, &self.notice) {
            // TODO(prototype): "Start" link (retry_ollama), spinner, CloudOff icon.
            (Some(l), _) => row.child(text(l.into(), colors::TEXT_STATUS)),
            (None, Some((t, level))) => {
                let color = match level {
                    NoticeLevel::Error => colors::ERROR,
                    NoticeLevel::Warning => colors::WARN,
                    _ => colors::TEXT_STATUS,
                };
                row.child(text(t.clone(), color))
            }
            (None, None) => row,
        }
    }
}

fn title_or_untitled(t: &str) -> SharedString {
    if t.trim().is_empty() { "Untitled".into() } else { t.to_string().into() }
}

fn build(screen: &Screen, window: &mut Window, cx: &mut App) -> ScreenView {
    match cx.try_global::<ScreenFactory>().cloned() {
        Some(f) => (f.0)(screen, window, cx),
        None => {
            let title = screen.default_title();
            ScreenView { view: cx.new(|_| Placeholder(title)).into(), focus: None }
        }
    }
}

fn empty_button(
    id: &'static str,
    label: &'static str,
    keys: &'static str,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .h(px(30.))
        .px(px(12.))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.))
        .rounded(px(6.))
        .border_1()
        .border_color(c(colors::BORDER))
        .text_color(c(colors::TEXT))
        .hover(|s| s.bg(c(colors::HOVER)))
        .cursor_pointer()
        .child(label)
        .child(shell::kbd(keys))
        .on_click(on_click)
}

/// Shown when no factory is registered (kit-only tests).
struct Placeholder(SharedString);
impl Render for Placeholder {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().flex().items_center().justify_center().child(self.0.clone())
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Below 1024 px the sidebar collapses automatically (studio-ui.md §2.1).
        let sidebar_shown = self.sidebar_open && window.viewport_size().width >= px(NARROW);
        let content = match self.active.and_then(|a| self.tabs.get(a)) {
            Some(t) => div().size_full().child(t.view.view.clone()),
            None => div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(12.))
                .child(div().text_size(px(15.)).text_color(c(colors::TEXT)).child("Nothing open"))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(8.))
                        // TODO(prototype): "Open… Ctrl O" (file dialog) instead of Common Book.
                        .child(empty_button("empty-new", "New essay", "Ctrl N", cx.listener(|ws, _, window, cx| {
                            ws.open(Screen::Essay { doc: None }, window, cx)
                        })))
                        .child(empty_button("empty-book", "Common Book", "Ctrl E", cx.listener(|ws, _, window, cx| {
                            ws.open(Screen::Book, window, cx)
                        })))
                        .child(empty_button("empty-capture", "Capture a thought", "Ctrl J", cx.listener(
                            |ws, _, window, cx| ws.open(Screen::Capture, window, cx),
                        ))),
                ),
        };
        let families = crate::families(cx);
        div()
            .id("workspace")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .flex()
            .flex_row()
            .bg(c(colors::APP_BG))
            .font_family(families.ui.clone())
            .text_size(px(13.))
            .text_color(c(colors::TEXT))
            .on_action(cx.listener(|ws, _: &NewEssay, window, cx| ws.open(Screen::Essay { doc: None }, window, cx)))
            .on_action(cx.listener(|ws, _: &OpenBook, window, cx| ws.open(Screen::Book, window, cx)))
            .on_action(cx.listener(|ws, _: &OpenDialogues, window, cx| ws.go_dialogues(window, cx)))
            .on_action(cx.listener(|ws, _: &OpenSettings, window, cx| ws.open(Screen::Settings, window, cx)))
            .on_action(cx.listener(|ws, _: &OpenWelcome, window, cx| ws.open(Screen::Welcome, window, cx)))
            .on_action(cx.listener(|ws, _: &Capture, window, cx| ws.open(Screen::Capture, window, cx)))
            .on_action(cx.listener(|ws, _: &OpenPalette, window, cx| ws.open_palette(false, window, cx)))
            .on_action(cx.listener(|ws, _: &OpenPaletteCommands, window, cx| ws.open_palette(true, window, cx)))
            .on_action(cx.listener(|ws, _: &CloseTab, window, cx| {
                if let Some(a) = ws.active {
                    ws.close_tab(a, window, cx)
                }
            }))
            .on_action(cx.listener(|ws, _: &NextTab, window, cx| {
                if !ws.tabs.is_empty() {
                    let n = ws.active.map_or(0, |a| (a + 1) % ws.tabs.len());
                    ws.activate(n, window, cx)
                }
            }))
            .on_action(cx.listener(|ws, _: &PrevTab, window, cx| {
                if !ws.tabs.is_empty() {
                    let n = ws.tabs.len();
                    let p = ws.active.map_or(0, |a| (a + n - 1) % n);
                    ws.activate(p, window, cx)
                }
            }))
            .on_action(cx.listener(|ws, _: &ToggleSidebar, _, cx| ws.toggle_sidebar(cx)))
            .on_action(cx.listener(|ws, _: &CloseOverlay, window, cx| {
                if ws.has_overlay() {
                    ws.close_overlay(window, cx)
                } else {
                    cx.propagate()
                }
            }))
            .when_some_else(sidebar_shown, |d| d.child(self.render_sidebar(cx)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(self.render_title_strip(sidebar_shown, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .mr(px(8.))
                            .overflow_hidden()
                            .rounded(px(10.))
                            .border_1()
                            .border_color(c(colors::BORDER))
                            .bg(c(colors::PANEL))
                            .child(content),
                    )
                    .child(shell::status_bar(self.status_left.clone(), self.render_status_right())),
            )
            .children(self.overlay.as_ref().map(|o| {
                div()
                    .id("overlay-scrim")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .bg(gpui_kit::rgba(0x040407B8))
                    .flex()
                    .flex_col()
                    .items_center()
                    .pt(px(96.))
                    .on_click(cx.listener(|ws, _, window, cx| ws.close_overlay(window, cx)))
                    .child(
                        div()
                            .id("overlay-body")
                            .on_click(|_, _, cx| cx.stop_propagation())
                            .child(o.view.clone()),
                    )
            }))
    }
}
