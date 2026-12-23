//! The window's root view: sidebar, title strip with tabs, content panel, status bar and one
//! overlay layer (capture, insert picker, command palette).
//!
//! Screens are created by the `ScreenFactory` that cb-ui-screens registers at startup.

mod dialogues;
mod dragging;
mod moving;
mod pdf;
mod trash;
mod tree;
mod replies;
mod session;
mod sides;
mod youtube;

pub use dragging::DropTarget;
pub use pdf::Dropped;
pub use session::{Place, set_place_reader};
pub use youtube::{AskForYouTube, NoVideo, YouTubeLink, youtube_link};

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use cb_types::{
    CoreEvent, DialogueEvent, DialogueId, DialogueQuery, DocId, HostState, NoticeLevel, SystemStatus,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_kit::{
    Action, AnyView, AnyWindowHandle, App, AppContext as _, Context, Entity, EntityId, EventEmitter, FocusHandle, Focusable, FontWeight, Global,
    InteractiveElement as _, IntoElement, KeyBinding, MouseButton, ParentElement as _, Render, SharedString,
    Role, StatefulInteractiveElement as _, Styled as _, Subscription, Task, WeakEntity, Window, WindowControlArea,
    actions, div,
};

use self::dialogues::{MOST_DIALOGUES, Named, Trashed};
use crate::focus_mode::{FocusMode, ToggleFocusMode};
use crate::name_box::{NameBox, NameBoxDone};
use crate::palette::CommandPalette;
use crate::shell::{self, WhenExt as _};
use crate::theme::{Token, c, colors, px, scrim};

pub const CONTEXT: &str = "Workspace";
/// Around the open dialog.
const OVERLAY_CONTEXT: &str = "Overlay";
/// An essay or a dialogue in the sidebar.
const ESSAY_ROW_CONTEXT: &str = "EssayRow";

/// How long the status bar offers to bring back what was deleted. After that the command palette still does.
const UNDO_SHOWN: Duration = Duration::from_secs(60);

actions!(
    studio,
    [NewEssay, OpenBook, OpenSettings, Capture, OpenPalette, OpenPaletteCommands,
        CloseTab, NextTab, PrevTab, ToggleSidebar, CloseOverlay, NextControl, PreviousControl, RenameRow, DeleteRow,
        OpenPdf, OpenVideo, OpenYouTube, VideoPlayPause, VideoSkipBack, VideoSkipForward, InsertVideoTimestamp]
);

pub fn keymap() -> Vec<KeyBinding> {
    let c = Some(CONTEXT);
    let mut keys = vec![
        KeyBinding::new("ctrl-n", NewEssay, c),
        KeyBinding::new("ctrl-j", Capture, c),
        KeyBinding::new("ctrl-p", OpenPalette, c),
        KeyBinding::new("ctrl-shift-p", OpenPaletteCommands, c),
        KeyBinding::new("ctrl-e", OpenBook, c),
        KeyBinding::new("ctrl-alt-o", OpenPdf, c),
        KeyBinding::new("ctrl-alt-v", OpenVideo, c),
        KeyBinding::new("ctrl-alt-y", OpenYouTube, c),
        KeyBinding::new("alt-space", VideoPlayPause, c),
        KeyBinding::new("alt-left", VideoSkipBack, c),
        KeyBinding::new("alt-right", VideoSkipForward, c),
        KeyBinding::new("ctrl-alt-t", InsertVideoTimestamp, c),
        KeyBinding::new("ctrl-w", CloseTab, c),
        KeyBinding::new("ctrl-tab", NextTab, c),
        KeyBinding::new("ctrl-shift-tab", PrevTab, c),
        KeyBinding::new("ctrl-\\", ToggleSidebar, c),
        KeyBinding::new("ctrl-,", OpenSettings, c),
        KeyBinding::new("escape", CloseOverlay, c),
        KeyBinding::new("tab", NextControl, c),
        KeyBinding::new("shift-tab", PreviousControl, c),
        // A text box would indent.
        KeyBinding::new("tab", NextControl, Some("Overlay > Input")),
        KeyBinding::new("shift-tab", PreviousControl, Some("Overlay > Input")),
        // A menu closes, and the keyboard goes back to its button. Left open it would lie over the dialog.
        KeyBinding::new("tab", gpui_kit::base::actions::Cancel, Some("PopupMenu")),
        KeyBinding::new("shift-tab", gpui_kit::base::actions::Cancel, Some("PopupMenu")),
        KeyBinding::new("f2", RenameRow, Some(ESSAY_ROW_CONTEXT)),
        KeyBinding::new("delete", DeleteRow, Some(ESSAY_ROW_CONTEXT)),
        // Ctrl+S is bound in the essay context by cb-ui-screens (SaveEssay).
    ];
    keys.extend(sides::keymap());
    keys
}

/// Global lecture-video controls that can be triggered while typing in another pane without leaving the editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoRemote {
    PlayPause,
    SkipBack,
    SkipForward,
    InsertTimestamp,
}

/// Events the workspace emits for screens that want them.
#[derive(Clone, Debug, PartialEq)]
pub enum WorkspaceEvent {
    /// The note about the local AI at the bottom of the sidebar was clicked; Settings shows that page.
    ShowLocalAi,
    /// A backup was restored; Settings shows what came of it.
    ShowBackups,
    /// Settings was opened from a video tab; Settings shows the Video page.
    ShowVideo,
    /// The user typed a character in another pane (or Quick Capture) while a video tab is visible.
    TypingActivity { in_capture: bool },
    /// The Quick Capture overlay opened while a video tab may be playing.
    CaptureOpened,
    /// A workspace-wide video control shortcut (`Alt+Space`, `Alt+Left/Right`, `Ctrl+Alt+T`) was pressed.
    VideoRemote(VideoRemote),
    /// The video on this page is to go to a place: a link named it (then it waits there), or somebody wants to watch it
    /// from there on.
    VideoAt { screen: Screen, secs: u32, play: bool },
}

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
    /// The lessons for a book, or the list of books.
    Lessons { id: Option<cb_types::CourseId> },
    /// A book, a PDF file, that is read beside an essay.
    Reading { id: cb_types::BookId },
    /// A local video file (lecture, talk, seminar) watched beside an essay or notes.
    Video { path: PathBuf },
    /// A video on YouTube watched in the same way, by its id. The title is empty until YouTube has told it.
    YouTube { video: String, title: SharedString },
    /// Something to read on the web, a page or a PDF, that a lesson goes with. Always "https://".
    Web { address: String, title: SharedString },
    /// The same essay again, to be read while it is written on the other side. Nothing can be typed in it.
    EssayBeside { doc: DocId },
    /// What was deleted and can be brought back.
    Trash,
    /// Overlay: capture a thought.
    Capture,
}

impl Screen {
    /// What a YouTube video is called before its title is known.
    pub const YOUTUBE_VIDEO: &'static str = "YouTube video";

    /// A video, from a file or from YouTube.
    pub fn is_video(&self) -> bool {
        matches!(self, Screen::Video { .. } | Screen::YouTube { .. })
    }
    pub fn is_overlay(&self) -> bool {
        matches!(self, Screen::Capture)
    }
    /// Singletons are focused instead of opened twice.
    pub fn is_singleton(&self) -> bool {
        matches!(self, Screen::Book | Screen::Settings | Screen::Welcome | Screen::Trash)
    }
    pub fn default_title(&self) -> SharedString {
        match self {
            Screen::Welcome => "Welcome".into(),
            Screen::Essay { .. } | Screen::EssayBeside { .. } => "Untitled".into(),
            Screen::Book => "Common Book".into(),
            Screen::History { title, .. } => format!("History: {title}").into(),
            Screen::Dialogue { .. } => "Dialogue".into(),
            Screen::Settings => "Settings".into(),
            Screen::Lessons { .. } => "Lessons".into(),
            Screen::Reading { .. } => "Book".into(),
            Screen::Video { path } => path
                .file_stem()
                .and_then(|s| s.to_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("Video")
                .to_owned()
                .into(),
            Screen::YouTube { title, .. } if title.is_empty() => Self::YOUTUBE_VIDEO.into(),
            Screen::YouTube { title, .. } => title.clone(),
            Screen::Web { title, .. } if title.is_empty() => "Web page".into(),
            Screen::Web { title, .. } => title.clone(),
            Screen::Trash => "Trash".into(),
            Screen::Capture => "Capture".into(),
        }
    }
    pub fn icon(&self) -> IconName {
        match self {
            Screen::Welcome => IconName::Feather,
            Screen::Essay { .. } => IconName::FileText,
            Screen::EssayBeside { .. } => IconName::Glasses,
            Screen::Book => IconName::BookOpen,
            Screen::History { .. } => IconName::Clock,
            Screen::Dialogue { .. } => IconName::MessagesSquare,
            Screen::Settings => IconName::Settings,
            Screen::Lessons { .. } => IconName::BookMarked,
            Screen::Reading { .. } => IconName::BookOpen,
            Screen::Video { .. } | Screen::YouTube { .. } => IconName::Film,
            Screen::Web { .. } => IconName::Globe,
            Screen::Trash => IconName::Trash,
            Screen::Capture => IconName::Plus,
        }
    }
    fn shows_essay(&self, essay: DocId) -> bool {
        match self {
            Screen::Essay { doc } => *doc == Some(essay),
            Screen::History { doc, .. } | Screen::EssayBeside { doc } => *doc == essay,
            _ => false,
        }
    }
    fn same_tab(&self, other: &Screen) -> bool {
        match (self, other) {
            (Screen::Essay { doc: Some(a) }, Screen::Essay { doc: Some(b) }) => a == b,
            (Screen::Dialogue { id: Some(a) }, Screen::Dialogue { id: Some(b) }) => a == b,
            (Screen::History { doc: a, .. }, Screen::History { doc: b, .. }) => a == b,
            (Screen::Lessons { id: a }, Screen::Lessons { id: b }) => a == b,
            (Screen::Reading { id: a }, Screen::Reading { id: b }) => a == b,
            (Screen::Video { path: a }, Screen::Video { path: b }) => a == b,
            (Screen::YouTube { video: a, .. }, Screen::YouTube { video: b, .. }) => a == b,
            // Two texts can begin on the same page of a PDF.
            (Screen::Web { address: a, title: t }, Screen::Web { address: b, title: u }) => a == b && t == u,
            (Screen::EssayBeside { doc: a }, Screen::EssayBeside { doc: b }) => a == b,
            (a, b) => a.is_singleton() && a == b,
        }
    }
}

/// A screen instance as created by the factory.
#[derive(Clone)]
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

#[derive(Clone)]
pub struct Tab {
    pub screen: Screen,
    pub title: SharedString,
    pub view: ScreenView,
    /// On the right of two sides (`workspace/sides.rs`).
    pub right: bool,
    /// What the status bar says while the page is in use and nothing happened.
    status: SharedString,
    /// Around the page: the keyboard is in it, wherever in it.
    here: FocusHandle,
}

/// An essay in the sidebar.
#[derive(Clone, Debug, PartialEq)]
pub struct EssayRow {
    pub id: DocId,
    pub title: SharedString,
    pub path: PathBuf,
    /// The file is where it was.
    pub exists: bool,
    /// Its place in `Workspace::folders`.
    pub folder: Option<u32>,
}

/// An essay moved to the trash in this session.
#[derive(Clone, Debug)]
struct Deleted {
    doc: DocId,
    title: SharedString,
    was: PathBuf,
    now: PathBuf,
    was_open: bool,
}

pub struct Workspace {
    /// Those of the left side first. Only `workspace/sides.rs` adds, moves and removes them.
    pub tabs: Vec<Tab>,
    /// The page in use.
    pub active: Option<usize>,
    /// The page in front on the other side, while there are two.
    pub beside: Option<EntityId>,
    sides: sides::Sides,
    overlay: Option<ScreenView>,
    /// What the overlay shows; `None` for the palette and dialogs of a screen.
    overlay_screen: Option<Screen>,
    overlay_body: FocusHandle,
    /// Where the keyboard was when the dialog opened, and the page that was in use.
    before_overlay: Option<(Option<EntityId>, FocusHandle)>,
    sidebar_open: bool,
    /// The sidebar was asked for in a window that is too narrow to show it by itself.
    sidebar_forced: bool,
    /// Whether the sidebar is on screen, as of the last frame.
    sidebar_shown: bool,
    /// Only the page is shown (`focus_mode.rs`).
    pub(crate) focus_mode: Option<FocusMode>,
    /// Left status slot: the line of the page in use, or what was just done there.
    pub status_left: SharedString,
    status: Option<SystemStatus>,
    /// Warning or error shown in the system slot for 8 s.
    notice: Option<(SharedString, NoticeLevel)>,
    replies: replies::Replies,
    /// Most recently focused first (tab view ids).
    mru: Vec<EntityId>,
    /// The essays, newest first. Opening one does not change the order, and no tab changes what is listed.
    pub essays: Vec<EssayRow>,
    /// The dialogues (id, title), the one spoken in last first.
    pub recent_dialogues: Vec<(DialogueId, SharedString)>,
    /// What the sidebar unfolds. Only clicks in the sidebar change it.
    pub essays_open: bool,
    pub dialogues_open: bool,
    tree: tree::Tree,
    all_dialogues: bool,
    renaming: Option<(Named, Entity<NameBox>, Subscription)>,
    deleted: Vec<Trashed>,
    /// What was moved to another folder last.
    moved: Option<moving::Moved>,
    /// The essays that are in the trash since the window opened, and where.
    in_trash: std::collections::HashMap<DocId, PathBuf>,
    /// The new places of what was renamed or moved, by the old ones.
    went: std::collections::HashMap<PathBuf, PathBuf>,
    /// What was open last time is on its way (`workspace/session.rs`).
    reopening: bool,
    /// Where the pages that were opened again were left, until their text is there.
    places: std::collections::HashMap<EntityId, (usize, f32)>,
    /// Quiet word targets set per essay.
    doc_targets: std::collections::BTreeMap<DocId, u32>,
    /// What was written last of what is open, and the wait before it is written again.
    remembered: Option<cb_types::SessionState>,
    remembering: Option<Task<()>>,
    undo_shown: bool,
    _undo_timer: Option<Task<()>>,
    focus: FocusHandle,
    window: AnyWindowHandle,
    _poll: Task<()>,
    _notice_timer: Option<Task<()>>,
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
        let mut ws = Self::with_nothing_open(window, cx);
        ws.open(first, window, cx);
        ws.refresh_lists(cx);
        ws
    }

    fn with_nothing_open(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let weak = cx.entity().downgrade();
        cx.set_global(ActiveWorkspace(weak));
        let sub = crate::events::subscribe(cx, |ws: &mut Workspace, ev, cx| ws.on_core_event(ev, cx));
        let appearance = cx.observe_window_appearance(window, |_, _, cx| crate::theme::system_changed(cx));
        let focus_lost = cx.on_focus_lost(window, Self::restore_focus);
        // Someone may have put essays in their folder meanwhile, or moved them.
        let woken = cx.observe_window_activation(window, |ws, window, cx| {
            if window.is_window_active() {
                ws.refresh_lists(cx);
            }
        });
        let given_up = Self::give_up_drags(cx);
        let typing = Self::observe_typing(cx);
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
        Workspace {
            tabs: Vec::new(),
            active: None,
            beside: None,
            sides: sides::Sides::default(),
            overlay: None,
            overlay_screen: None,
            overlay_body: cx.focus_handle(),
            before_overlay: None,
            sidebar_open: true,
            sidebar_forced: false,
            sidebar_shown: true,
            focus_mode: None,
            status_left: SharedString::default(),
            status: None,
            notice: None,
            replies: replies::Replies::default(),
            mru: Vec::new(),
            essays: Vec::new(),
            recent_dialogues: Vec::new(),
            essays_open: true,
            dialogues_open: false,
            tree: tree::Tree::default(),
            all_dialogues: false,
            reopening: false,
            places: std::collections::HashMap::new(),
            doc_targets: std::collections::BTreeMap::new(),
            remembered: None,
            remembering: None,
            renaming: None,
            deleted: Vec::new(),
            moved: None,
            in_trash: std::collections::HashMap::new(),
            went: std::collections::HashMap::new(),
            undo_shown: false,
            _undo_timer: None,
            focus: cx.focus_handle(),
            window: window.window_handle(),
            _poll: poll,
            _notice_timer: None,
            _subs: vec![sub, appearance, focus_lost, woken, given_up, typing],
        }
    }

    fn has_video(&self) -> bool {
        self.tabs.iter().any(|t| t.screen.is_video())
    }

    /// Whether the capture box is open over the pages.
    pub fn capture_open(&self) -> bool {
        self.overlay.is_some() && self.overlay_screen == Some(Screen::Capture)
    }

    /// Watches for typing keystrokes in another pane (e.g., an essay) or in Quick Capture while a video is open,
    /// and notifies subscribers without blocking or consuming the keystroke.
    fn observe_typing(cx: &mut Context<Self>) -> Subscription {
        let me = cx.entity().downgrade();
        cx.intercept_keystrokes(move |e, window, cx| {
            // Only in a text box or an essay. Elsewhere a letter or Space is a command: it turns a page, or keeps a note.
            if !e.context_stack.iter().any(|c| c.contains("Input") || c.contains("RichText")) {
                return;
            }
            let m = e.keystroke.modifiers;
            // A letter that is typed with AltGr comes with Ctrl and Alt.
            let typed = e.input_preference == gpui_kit::InputPreference::CharacterInput
                || is_typing_keystroke(
                    e.keystroke.key.as_str(),
                    e.keystroke.key_char.as_deref(),
                    m.control,
                    m.alt,
                    m.platform,
                );
            if !typed {
                return;
            }
            me.update(cx, |ws, cx| {
                // Hidden or not: it is heard.
                if !ws.has_video() {
                    return;
                }
                // The capture box over other programs is a window of its own.
                if window.window_handle() != ws.window {
                    cx.emit(WorkspaceEvent::TypingActivity { in_capture: true });
                    return;
                }
                if ws.overlay.is_some() {
                    if ws.capture_open() {
                        cx.emit(WorkspaceEvent::TypingActivity { in_capture: true });
                    }
                    return;
                }
                let video_in_focus = ws.tabs.iter().any(|t| {
                    t.screen.is_video()
                        && (ws.in_use(t.id()) || t.here.contains_focused(window, cx))
                });
                if !video_in_focus {
                    cx.emit(WorkspaceEvent::TypingActivity { in_capture: false });
                }
            })
            .ok();
        })
    }

    /// Routes one core event (studio-ui.md §2.4, §8.1).
    fn on_core_event(&mut self, ev: &CoreEvent, cx: &mut Context<Self>) {
        self.forget_restored(ev);
        if let CoreEvent::Dialogue(ev) = ev {
            self.follow_replies(ev, cx);
        }
        match ev {
            CoreEvent::System(s) => {
                self.status = Some(s.clone());
                cx.notify();
            }
            CoreEvent::Notice(n) => {
                if matches!(n.level, NoticeLevel::Success | NoticeLevel::Info) {
                    return; // Only what needs the user is worth interrupting for.
                }
                self.tell(n.title.clone(), n.level, cx);
            }
            CoreEvent::FolderMoved { from, to, trashed } => {
                self.folder_moved(from, to, *trashed);
                self.refresh_lists(cx);
            }
            CoreEvent::DocMoved { doc, from, to, title, trashed } => {
                self.essay_moved(*doc, from, to, title, *trashed, cx);
                for t in &mut self.tabs {
                    if let Screen::History { doc: of, title: was } = &mut t.screen
                        && of == doc
                    {
                        was.clone_from(title);
                        t.title = t.screen.default_title();
                    }
                }
                self.refresh_lists(cx);
            }
            CoreEvent::ListsChanged
            | CoreEvent::Dialogue(DialogueEvent::TurnFinished { .. } | DialogueEvent::Trashed { .. }) => self.refresh_lists(cx),
            CoreEvent::Dialogue(DialogueEvent::Renamed { dialogue, title }) => self.dialogue_renamed(*dialogue, title, cx),
            _ => {}
        }
    }

    /// Shows a warning or an error in the status bar for a few seconds.
    pub fn tell(&mut self, text: impl Into<SharedString>, level: NoticeLevel, cx: &mut Context<Self>) {
        self.notice = Some((text.into(), level));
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

    /// The warning or error in the status bar, while it is there.
    pub fn told(&self) -> Option<&SharedString> {
        self.notice.as_ref().map(|(text, _)| text)
    }

    /// Gives the essay at `path` a new name. The file is renamed; open screens hear of it as `DocMoved`.
    pub fn rename_essay(&mut self, path: PathBuf, title: String, cx: &mut Context<Self>) {
        let pending = crate::core(cx).rename_path(path, title);
        cx.spawn(async move |this, cx| {
            if let Err(e) = pending.await {
                this.update(cx, |ws, cx| ws.tell(format!("{}: {}", e.title, e.detail), NoticeLevel::Error, cx)).ok();
            }
        })
        .detach();
    }

    /// Moves an essay to the trash and closes its tabs. `undo_delete` brings it back.
    pub fn delete_essay(
        &mut self,
        doc: DocId,
        title: SharedString,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pending = crate::core(cx).trash_path(path.clone());
        cx.spawn_in(window, async move |this, cx| {
            let moved = pending.await;
            this.update_in(cx, |ws, window, cx| match moved {
                Ok(now) => {
                    let was_open = ws.tabs.iter().any(|t| t.screen == Screen::Essay { doc: Some(doc) });
                    while let Some(ix) = ws.tabs.iter().position(|t| t.screen.shows_essay(doc)) {
                        ws.close_tab(ix, window, cx);
                    }
                    ws.offer_undo(Trashed::Essay(Deleted { doc, title, was: path, now, was_open }), cx);
                    ws.refresh_lists(cx);
                }
                Err(e) => ws.tell(format!("{}: {}", e.title, e.detail), NoticeLevel::Error, cx),
            })
            .ok();
        })
        .detach();
    }

    /// The essay, folder or dialogue `undo_delete` would bring back.
    pub fn last_deleted(&self) -> Option<SharedString> {
        self.deleted.last().map(Trashed::title)
    }

    /// Brings what was deleted last back to where it was, under its name, and opens it if it was open.
    pub fn undo_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let d = match self.deleted.pop() {
            Some(Trashed::Essay(d)) => d,
            Some(Trashed::Dialogue(d)) => return self.bring_dialogue_back(d, window, cx),
            Some(Trashed::Folder(d)) => return self.bring_folder_back(d, window, cx),
            None => return,
        };
        cx.notify();
        let core = crate::core(cx);
        cx.spawn_in(window, async move |this, cx| {
            let dir = d.was.parent().map(Path::to_path_buf).unwrap_or_default();
            let back = core.move_path(d.now.clone(), dir).await;
            // The trash numbers a name it already holds.
            if let Ok(now) = &back
                && now.file_stem() != d.was.file_stem()
            {
                core.rename_path(now.clone(), d.title.to_string()).await.ok();
            }
            this.update_in(cx, |ws, window, cx| match back {
                Ok(_) => {
                    ws.refresh_lists(cx);
                    if d.was_open {
                        ws.open(Screen::Essay { doc: Some(d.doc) }, window, cx);
                    }
                }
                Err(e) => {
                    ws.deleted.push(Trashed::Essay(d));
                    ws.tell(format!("{}: {}", e.title, e.detail), NoticeLevel::Error, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Takes an essay whose file is gone off the list.
    fn forget_essay(&mut self, doc: DocId, cx: &mut Context<Self>) {
        let pending = crate::core(cx).forget_recent(doc);
        cx.spawn(async move |this, cx| {
            pending.await.ok();
            this.update(cx, |ws, cx| ws.refresh_lists(cx)).ok();
        })
        .detach();
    }

    /// Turns the essay's row in the sidebar into a text box.
    pub fn rename_in_sidebar(&mut self, doc: DocId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.essays.iter().find(|e| e.id == doc && e.exists) else { return };
        let title = row.title.clone();
        let keep = move |ws: &mut Self, name: String, cx: &mut Context<Self>| {
            if let Some(path) = ws.essays.iter().find(|e| e.id == doc).map(|e| e.path.clone()) {
                ws.rename_essay(path, name, cx);
            }
        };
        self.name_row(Named::Essay(doc), &title, "Name of the essay", keep, window, cx);
    }

    /// The text box a name in the sidebar is being changed in.
    pub fn name_box(&self) -> Option<&Entity<NameBox>> {
        self.renaming.as_ref().map(|r| &r.1)
    }

    /// The main window's workspace, if one exists.
    pub fn global(cx: &App) -> Option<Entity<Workspace>> {
        cx.try_global::<ActiveWorkspace>().and_then(|w| w.0.upgrade())
    }

    /// Opens (or focuses) a screen.
    pub fn open(&mut self, screen: Screen, window: &mut Window, cx: &mut Context<Self>) {
        if screen.is_overlay() {
            if self.overlay_screen.as_ref() == Some(&screen) {
                // Ctrl+J with the capture box open: a new one would start empty.
                if let Some(f) = self.overlay.as_ref().and_then(|o| o.focus.clone()) {
                    window.focus(&f, cx);
                }
                if screen == Screen::Capture {
                    cx.emit(WorkspaceEvent::CaptureOpened);
                }
                return;
            }
            let is_capture = screen == Screen::Capture;
            let view = build(&screen, window, cx);
            self.show_overlay(view, window, cx);
            self.overlay_screen = Some(screen);
            if is_capture {
                cx.emit(WorkspaceEvent::CaptureOpened);
            }
            return;
        }
        if let Some(ix) = self.tabs.iter().position(|t| t.screen.same_tab(&screen)) {
            self.activate(ix, window, cx);
            return;
        }
        if screen == (Screen::Essay { doc: None }) {
            return self.begin_essay(self.folder_in_front(), window, cx);
        }
        let view = build(&screen, window, cx);
        let ix = self.add_tab(Tab::new(screen, view, cx), window, cx);
        self.activate(ix, window, cx);
    }

    /// Shows the page `ix`, on the side its tab is on, and puts the keyboard there.
    pub fn activate(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if ix >= self.tabs.len() {
            return;
        }
        self.use_tab(ix, window, cx);
        self.focus_page(window, cx);
    }

    pub fn close_tab(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if ix >= self.tabs.len() {
            return;
        }
        let was_in_use = self.active == Some(ix);
        // An essay writes what is not saved yet as it goes.
        let gone = self.take_tab(ix);
        self.tree.begun_in.remove(&gone.id());
        match self.active {
            _ if !was_in_use => {}
            Some(next) => self.activate(next, window, cx),
            None => {
                self.status_left = SharedString::default();
                self.keep_focus_mode_for_writing(window, cx);
                self.focus_page(window, cx);
            }
        }
        cx.notify();
    }

    /// The keyboard goes to the page in front, or to the workspace when there is none, so the shortcuts still work. It
    /// stays in a dialog that is open (a dialogue may open behind it): closing it brings it here.
    pub(crate) fn focus_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.overlay.is_some() {
            return;
        }
        self.tree.wanted = None;
        window.focus(&self.place_for_keyboard(), cx);
    }

    /// Where the keyboard is in the page in front if nothing in it was chosen. A page without such a place has it
    /// nowhere in particular, and Tab goes to its first control.
    fn place_for_keyboard(&self) -> FocusHandle {
        match self.active.and_then(|a| self.tabs.get(a)) {
            Some(tab) => tab.view.focus.clone().unwrap_or_else(|| tab.here.clone()),
            None => self.focus.clone(),
        }
    }

    /// Does `action` on the page in front, wherever the keyboard is.
    pub(crate) fn on_page(&mut self, action: Box<dyn Action>, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_page(window, cx);
        window.dispatch_action(action, cx);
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
        self.essays_open = true;
        if self.focus_recent_tab(|s| matches!(s, Screen::Essay { .. }), window, cx) {
            return;
        }
        let doc = self.last_opened();
        self.open(Screen::Essay { doc }, window, cx);
    }

    /// Sidebar "Dialogues": the most recently focused dialogue tab, else the most recent dialogue, else a new one.
    pub fn go_dialogues(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dialogues_open = true;
        if self.focus_recent_tab(|s| matches!(s, Screen::Dialogue { .. }), window, cx) {
            return;
        }
        let id = self.recent_dialogues.first().map(|d| d.0);
        self.open(Screen::Dialogue { id }, window, cx);
    }

    /// Sidebar "Lessons": the book that is being read, if one is open. From there, and without one, the list of books.
    pub fn go_lessons(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let in_a_book = matches!(self.active_screen(), Some(Screen::Lessons { id: Some(_) }));
        if in_a_book || !self.focus_recent_tab(|s| matches!(s, Screen::Lessons { .. }), window, cx) {
            self.open(Screen::Lessons { id: None }, window, cx);
        }
    }

    /// Opens Settings on the page about the local AI.
    pub fn show_local_ai(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open(Screen::Settings, window, cx);
        cx.emit(WorkspaceEvent::ShowLocalAi);
    }

    /// Opens Settings on the page about backups.
    pub fn show_backups(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open(Screen::Settings, window, cx);
        cx.emit(WorkspaceEvent::ShowBackups);
    }

    /// Opens Settings on the page about lecture videos and typing auto-pause.
    pub fn show_video_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open(Screen::Settings, window, cx);
        cx.emit(WorkspaceEvent::ShowVideo);
    }

    pub fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        if self.in_focus_mode() {
            return;
        }
        self.sidebar_open = !self.sidebar_shown;
        self.sidebar_forced = self.sidebar_open;
        self.sidebar_shown = self.sidebar_open;
        cx.notify();
    }

    pub fn sidebar_open(&self) -> bool {
        self.sidebar_open
    }

    /// Whether the sidebar was on screen in the last frame: a narrow window hides an open one.
    pub fn sidebar_shown(&self) -> bool {
        self.sidebar_shown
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

    /// Replaces the screen key of the tab showing `view` (an essay that got its DocId). What it shows is new then, so
    /// the lists are read again.
    pub fn set_screen_for(&mut self, view: &AnyView, screen: Screen, cx: &mut Context<Self>) {
        let mut is_new = false;
        for t in &mut self.tabs {
            if t.view.view.entity_id() == view.entity_id() && t.screen != screen {
                t.screen = screen.clone();
                is_new = true;
            }
        }
        if is_new {
            self.refresh_lists(cx);
            // Its folder was deleted while it got its file.
            if let Screen::Essay { doc: Some(doc) } = screen
                && let Some(at) = self.in_trash.get(&doc).cloned()
            {
                self.close_what_went_later(doc, &at, cx);
            }
        }
        cx.notify();
    }

    /// Says in the status bar what was just done. It is gone when another page is used; an empty text brings back the
    /// line of the page.
    pub fn set_status(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.status_left = text.into();
        if self.status_left.is_empty()
            && let Some(tab) = self.active.and_then(|a| self.tabs.get(a))
        {
            self.status_left = tab.status.clone();
        }
        cx.notify();
    }

    pub fn show_overlay(&mut self, view: ScreenView, window: &mut Window, cx: &mut Context<Self>) {
        if self.overlay.is_none() {
            // After a click the keyboard is on the button that was clicked, which is no place to go back to.
            self.before_overlay =
                window.last_input_was_keyboard().then(|| window.focused(cx)).flatten().map(|f| (self.page_in_use(), f));
        }
        match &view.focus {
            Some(f) => window.focus(f, cx),
            None => window.focus(&self.focus, cx),
        }
        self.overlay = Some(view);
        self.overlay_screen = None;
        cx.notify();
    }

    pub fn close_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.overlay_screen = None;
        if self.overlay.take().is_some() {
            let in_use = self.page_in_use();
            let back = self.before_overlay.take().filter(|(page, f)| *page == in_use && f.is_rendered(window));
            if let Some((_, f)) = back {
                window.focus(&f, cx);
                cx.notify();
                return;
            }
            self.focus_page(window, cx);
            cx.notify();
        }
    }

    /// Tab and Shift+Tab where a text box would indent. In a dialog they go round its own controls.
    fn step_focus(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        // Far more than there are controls on a page.
        const MOST: usize = 500;
        for _ in 0..MOST {
            if forward {
                window.focus_next(cx);
            } else {
                window.focus_prev(cx);
            }
            if self.overlay.is_none() || self.overlay_body.contains_focused(window, cx) {
                return self.stepped(window, cx);
            }
        }
    }

    /// The control that had the keyboard is gone (a menu item that closed its menu, a tab of a panel that was
    /// closed). Without this no shortcut works until the next click.
    fn restore_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let target = match &self.overlay {
            Some(o) => o.focus.clone(),
            None => window
                .focus_lost_restore_target(cx)
                .filter(|near| *near != self.focus && !self.tabs.iter().any(|t| t.here == *near))
                .or_else(|| Some(self.place_for_keyboard())),
        };
        window.focus(target.as_ref().unwrap_or(&self.focus), cx);
        window.defer(cx, |window, _| window.refresh());
    }

    /// What lies over the page.
    pub fn overlay_view(&self) -> Option<&AnyView> {
        self.overlay.as_ref().map(|o| &o.view)
    }

    pub fn has_overlay(&self) -> bool {
        self.overlay.is_some()
    }

    pub fn open_palette(&mut self, commands_only: bool, window: &mut Window, cx: &mut Context<Self>) {
        let ws = cx.entity().downgrade();
        let deleted = self.last_deleted();
        let mut page = crate::palette::page_commands(self.active_screen(), cx);
        page.extend(self.side_commands());
        let palette = cx.new(|cx| {
            CommandPalette::new(ws, window, cx).commands_only(commands_only).deleted(deleted).page_commands(page)
        });
        let focus = palette.read(cx).focus_handle(cx);
        self.show_overlay(ScreenView { view: palette.into(), focus: Some(focus) }, window, cx);
    }

    pub fn active_screen(&self) -> Option<&Screen> {
        self.active.and_then(|a| self.tabs.get(a)).map(|t| &t.screen)
    }

    /// What the bottom of the sidebar says about the local AI: nothing, unless it needs the user.
    pub fn ai_note(&self) -> Option<&'static str> {
        match self.status.as_ref().map(|s| &s.host) {
            Some(HostState::NotInstalled) => Some("Local AI isn't installed"),
            Some(HostState::Unreachable { .. }) => Some("Local AI isn't running"),
            _ if self.status.as_ref().is_some_and(|s| s.missing_model.is_some()) => Some("Local AI needs a model"),
            _ => None,
        }
    }

    fn render_sidebar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let active = self.active_screen().cloned();
        let is = |f: fn(&Screen) -> bool| active.as_ref().is_some_and(f);
        let in_essays = is(|s| matches!(s, Screen::Essay { .. } | Screen::History { .. }));
        let in_book = is(|s| matches!(s, Screen::Book));
        let in_lessons = is(|s| matches!(s, Screen::Lessons { .. }));
        let in_dialogues = is(|s| matches!(s, Screen::Dialogue { .. }));
        let in_settings = is(|s| matches!(s, Screen::Settings));
        let in_trash = is(|s| matches!(s, Screen::Trash));
        let me = cx.entity().downgrade();
        let go = move |screen: Screen| {
            let me = me.clone();
            move |_: &gpui_kit::ClickEvent, window: &mut Window, cx: &mut App| {
                let screen = screen.clone();
                me.update(cx, |ws, cx| ws.open(screen, window, cx)).ok();
            }
        };

        // The lists show the same whatever is open; only the mark on the current row follows the page.
        let on_essay = match &active {
            Some(Screen::Essay { doc }) => *doc,
            _ => None,
        };
        let essay_rows = self.render_essay_rows(on_essay, cx);
        let essays_end = self.render_essays_end(window, cx);
        let dialogue_rows = self.render_dialogue_rows(active.as_ref(), cx);

        div()
            .id("sidebar")
            .role(Role::Navigation)
            .aria_label("Sidebar")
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
                            .child(shell::icon(IconName::BookOpen, 12., colors::ON_BRAND)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(c(colors::TEXT_STRONG))
                            .child(cb_types::APP_NAME),
                    )
                    .child(
                        shell::icon_button("collapse-sidebar", IconName::PanelLeft, 28., colors::TEXT_MUTED, "Hide the sidebar (Ctrl+\\)")
                            .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(|ws, _, _, cx| ws.toggle_sidebar(cx))),
                    ),
            )
            // Search trigger (opens the palette).
            .child(
                div().px(px(8.)).pt(px(6.)).child(
                    shell::pressable(div().id("sidebar-search"), Role::Button, "Search")
                        .aria_keyshortcuts("Ctrl+P")
                        .h(px(32.))
                        .px(px(10.))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.))
                        .rounded(px(6.))
                        .bg(c(colors::HOVER))
                        .child(shell::icon(IconName::Search, 14., colors::TEXT_MUTED))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(13.))
                                .text_color(c(colors::TEXT_MUTED))
                                .child("Search"),
                        )
                        .child(shell::kbd("Ctrl P"))
                        .on_click(cx.listener(|ws, _, window, cx| ws.open_palette(false, window, cx))),
                ),
            )
            .child(
                div().px(px(8.)).pt(px(8.)).child(
                    shell::pressable(div().id("nav-capture"), Role::Button, "Capture a thought")
                        .aria_keyshortcuts("Ctrl+J")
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
                        .child(shell::icon(IconName::Plus, 16., colors::ACCENT))
                        .child(div().flex_1().min_w_0().truncate().child("Capture a thought"))
                        .child(shell::kbd("Ctrl J"))
                        .on_click(go(Screen::Capture)),
                ),
            )
            .child(
                crate::scrolls(
                    div()
                        .id("sidebar-body")
                        .flex_1()
                        .px(px(8.))
                        .pt(px(18.))
                        .pb(px(12.))
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(self.takes_essays(shell::nav_row(
                            "nav-essays",
                            Some(IconName::FileText),
                            "Essays",
                            in_essays,
                            false,
                            cx.listener(|ws, _, window, cx| ws.go_essays(window, cx)),
                        ).group("essays-row").child(essays_end), None, cx).context_menu({
                            let me = cx.entity().downgrade();
                            move |menu, _, _| tree::new_items(menu, &me, None)
                        }))
                        .children(essay_rows)
                        .child(shell::nav_row(
                            "nav-book",
                            Some(IconName::BookOpen),
                            "Common Book",
                            in_book,
                            false,
                            go(Screen::Book),
                        ))
                        .child(shell::nav_row(
                            "nav-lessons",
                            Some(IconName::BookMarked),
                            "Lessons",
                            in_lessons,
                            false,
                            cx.listener(|ws, _, window, cx| ws.go_lessons(window, cx)),
                        ))
                        .child(shell::nav_row(
                            "nav-dialogues",
                            Some(IconName::MessagesSquare),
                            "Dialogues",
                            in_dialogues,
                            false,
                            cx.listener(|ws, _, window, cx| ws.go_dialogues(window, cx)),
                        ).child(fold_button("fold-dialogues", "dialogues", self.dialogues_open, cx.listener(|ws, _, _, cx| {
                            ws.dialogues_open = !ws.dialogues_open;
                            cx.notify();
                        }))))
                        .children(dialogue_rows),
                ).tracked(&self.tree.scroll),
            )
            // Footer: the settings gear, the trash, and a note about the local AI only when it needs the user.
            .child(
                div()
                    .h(px(28.))
                    .flex_none()
                    .px(px(8.))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        shell::icon_button(
                            "settings-gear",
                            IconName::Settings,
                            26.,
                            if in_settings { colors::TEXT_STRONG } else { colors::TEXT_NAV },
                            "Settings (Ctrl+,)",
                        )
                        .when_some_else(in_settings, |d| d.bg(c(colors::HOVER)))
                        .on_click(go(Screen::Settings)),
                    )
                    .child(
                        shell::icon_button(
                            "open-trash",
                            IconName::Trash,
                            26.,
                            if in_trash { colors::TEXT_STRONG } else { colors::TEXT_NAV },
                            "Trash",
                        )
                        .when_some_else(in_trash, |d| d.bg(c(colors::HOVER)))
                        .on_click(go(Screen::Trash)),
                    )
                    .children(self.ai_note().map(|note| {
                        shell::pressable(div().id("ai-note"), Role::Button, note)
                            .h(px(24.))
                            .min_w_0()
                            .px(px(6.))
                            .rounded(px(6.))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.))
                            .text_size(px(12.))
                            .text_color(c(colors::TEXT_NAV))
                            .hover(|s| s.bg(c(colors::HOVER)))
                            .child(div().size(px(6.)).flex_none().rounded_full().bg(c(colors::WARN)))
                            .child(div().min_w_0().truncate().child(note))
                            .on_click(cx.listener(|ws, _, window, cx| ws.show_local_ai(window, cx)))
                    })),
            )
    }

    /// One essay in the sidebar, or the text box its name is changed in. Right-click (or Shift+F10), F2 and Delete
    /// act on it without opening it.
    fn render_essay_row(&self, ix: usize, e: &EssayRow, indent: f32, on: bool, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        if let Some(name) = self.render_name_row_at(Named::Essay(e.id), indent) {
            return name;
        }
        let (id, title, path, exists) = (e.id, e.title.clone(), e.path.clone(), e.exists);
        let me = cx.entity().downgrade();
        let row = shell::nav_row(("nav-essay", ix), None, title.clone(), on, true, cx.listener(move |ws, _, window, cx| {
            ws.open(Screen::Essay { doc: Some(id) }, window, cx)
        }))
        .debug_selector(|| format!("essay-{ix}"))
        .key_context(ESSAY_ROW_CONTEXT)
        .on_action(cx.listener(move |ws, _: &RenameRow, window, cx| ws.rename_in_sidebar(id, window, cx)))
        .on_action({
            let (title, path) = (title.clone(), path.clone());
            cx.listener(move |ws, _: &DeleteRow, window, cx| {
                if exists {
                    ws.delete_essay(id, title.clone(), path.clone(), window, cx)
                } else {
                    ws.forget_essay(id, cx)
                }
            })
        });
        let row = if exists { row } else { row.text_color(c(colors::TEXT_MUTED)) }.pl(px(36. + indent));
        let row = self.can_be_dragged(self.on_list(row, tree::RowId::Essay(id), cx), e, cx);
        row.context_menu(move |menu, _, cx| {
            let on_ws = |f: Rc<dyn Fn(&mut Workspace, &mut Window, &mut Context<Workspace>)>| {
                let me = me.clone();
                move |_: &gpui_kit::ClickEvent, window: &mut Window, cx: &mut App| {
                    me.update(cx, |ws, cx| f(ws, window, cx)).ok();
                }
            };
            if !exists {
                return menu.item(
                    PopupMenuItem::new("Remove from list")
                        .on_click(on_ws(Rc::new(move |ws, _, cx| ws.forget_essay(id, cx)))),
                );
            }
            let (title, path) = (title.clone(), path.clone());
            let (moved, was) = (me.clone(), path.clone());
            let menu = if me.upgrade().is_some_and(|ws| ws.read(cx).can_open_beside(id)) {
                menu.item(PopupMenuItem::new("Open beside").on_click(on_ws(Rc::new(move |ws, window, cx| {
                    ws.open_beside(Screen::Essay { doc: Some(id) }, window, cx)
                }))))
            } else {
                menu
            };
            menu.item(
                PopupMenuItem::new("Rename")
                    .on_click(on_ws(Rc::new(move |ws, window, cx| ws.rename_in_sidebar(id, window, cx)))),
            )
            .item(PopupMenuItem::new("Move to…").on_click(move |_, window, cx| {
                let now = moved.read_with(cx, |ws, _| ws.essays.iter().find(|e| e.id == id).map(|e| e.path.clone()));
                tree::ask_where(now.ok().flatten().unwrap_or_else(|| was.clone()), window, cx);
            }))
            .item(PopupMenuItem::new("Delete").on_click(on_ws(Rc::new(move |ws, window, cx| {
                ws.delete_essay(id, title.clone(), path.clone(), window, cx)
            }))))
        })
        .into_any_element()
    }

    /// The warning or error to show now, and its colour.
    pub(crate) fn notice(&self) -> Option<(SharedString, Token)> {
        let (text, level) = self.notice.as_ref()?;
        let color = match level {
            NoticeLevel::Error => colors::ERROR,
            NoticeLevel::Warning => colors::WARN,
            NoticeLevel::Info | NoticeLevel::Success => colors::TEXT_STATUS,
        };
        Some((text.clone(), color))
    }

    /// What was just done to `title`, and the way back.
    fn render_undo(
        &self,
        id: &'static str,
        title: SharedString,
        says: SharedString,
        moved: bool,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let back = if moved { format!("Undo: move {title} back") } else { format!("Undo: bring {title} back") };
        // A folder's name is in quotation marks already.
        let shown = if title.starts_with('“') { title.clone() } else { format!("“{title}”").into() };
        div()
            .id(id)
            .role(Role::Status)
            .aria_label(format!("{title} {says}"))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.))
            .child(div().max_w(px(260.)).truncate().child(shown))
            .child(div().max_w(px(320.)).truncate().child(says))
            .child("·")
            .child(
                shell::pressable(div().id(if moved { "undo-move" } else { "undo-delete-essay" }), Role::Button, back)
                    .text_color(c(colors::ACCENT))
                    .child("Undo")
                    .on_click(cx.listener(move |ws, _, window, cx| {
                        if moved { ws.undo_move(cx) } else { ws.undo_delete(window, cx) }
                    })),
            )
            .into_any_element()
    }

    /// The right of the status bar: a warning or an error for a few seconds, the way back for what was just deleted or
    /// moved, else nothing.
    fn render_status_right(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        match self.notice() {
            Some((t, color)) => div()
                .id("status-notice")
                .role(Role::Alert)
                .aria_label(t.clone())
                .text_color(c(color))
                .child(t)
                .into_any_element(),
            None if !self.undo_shown => div().into_any_element(),
            None => match (&self.moved, self.deleted.last()) {
                (Some(m), _) => self.render_undo("essay-moved", m.title.clone(), m.says.clone(), true, cx),
                (None, Some(Trashed::Folder(f))) if !f.empty => {
                    let what = format!("“{}” and what is in it", f.name);
                    self.render_undo("essay-deleted", what.into(), "moved to trash".into(), false, cx)
                }
                (None, Some(d)) => self.render_undo("essay-deleted", d.title(), "moved to trash".into(), false, cx),
                (None, None) => div().into_any_element(),
            },
        }
    }
}

/// The arrow that folds a list of the sidebar.
fn fold_button(
    id: &'static str,
    what: &'static str,
    open: bool,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let (glyph, name) = if open {
        (IconName::ChevronDown, format!("Hide the {what}"))
    } else {
        (IconName::ChevronRight, format!("Show the {what}"))
    };
    shell::icon_button(id, glyph, 20., colors::TEXT_MUTED, name)
        .aria_expanded(open)
        // The row it sits on has a click of its own.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |e, window, cx| {
            cx.stop_propagation();
            on_click(e, window, cx)
        })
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
    shell::pressable(div().id(id), Role::Button, label)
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
        .child(label)
        .child(shell::kbd(keys))
        .on_click(on_click)
}

/// What the page shown when no tab is open has under its buttons.
#[derive(Clone, Copy)]
struct EmptyPageExtra(fn(&mut App) -> AnyView);
impl Global for EmptyPageExtra {}

/// Puts a view under the buttons of the page that is shown when no tab is open.
pub fn set_empty_page_extra(cx: &mut App, view: fn(&mut App) -> AnyView) {
    cx.set_global(EmptyPageExtra(view));
}

/// Shown when no factory is registered (kit-only tests).
struct Placeholder(SharedString);
impl Render for Placeholder {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().flex().items_center().justify_center().child(self.0.clone())
    }
}

/// A shortcut that changes the page in front. It does nothing while a dialog is open: nobody sees what happens there.
fn page<A: 'static>(
    cx: &mut Context<Workspace>,
    act: impl Fn(&mut Workspace, &A, &mut Window, &mut Context<Workspace>) + 'static,
) -> impl Fn(&A, &mut Window, &mut App) + 'static {
    cx.listener(move |ws, action: &A, window, cx| {
        if !ws.has_overlay() {
            act(ws, action, window, cx);
        }
    })
}

/// A key for the video, from any page. Without a video it does what it always did: Alt+Space opens the window's menu.
fn video_key<A: 'static>(
    cx: &mut Context<Workspace>,
    what: VideoRemote,
) -> impl Fn(&A, &mut Window, &mut App) + 'static {
    cx.listener(move |ws, _: &A, _, cx| {
        if !ws.has_video() {
            cx.propagate();
        } else if what != VideoRemote::InsertTimestamp || !ws.has_overlay() {
            // Behind a dialog nobody sees what is written in the essay. To play and to skip change no text.
            cx.emit(WorkspaceEvent::VideoRemote(what));
        }
    })
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Below 1024 px (of the window, whatever the text size) the sidebar collapses by itself (studio-ui.md §2.1)
        // until it is asked for. Two pages need more.
        let narrow = window.viewport_size().width < gpui_kit::px(self.narrow());
        self.sidebar_forced &= narrow;
        let alone = self.in_focus_mode();
        let sidebar_shown = self.sidebar_open && (!narrow || self.sidebar_forced) && !alone;
        self.sidebar_shown = sidebar_shown;
        self.follow_rows(sidebar_shown, window, cx);
        self.before_sides(window, cx);
        self.remember(cx);
        let nothing = (self.tabs.is_empty() && !self.reopening).then(|| {
            div()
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
                        .child(empty_button("empty-new", "New essay", "Ctrl N", cx.listener(|ws, _, window, cx| {
                            ws.open(Screen::Essay { doc: None }, window, cx)
                        })))
                        .child(empty_button("empty-book", "Common Book", "Ctrl E", cx.listener(|ws, _, window, cx| {
                            ws.open(Screen::Book, window, cx)
                        })))
                        .child(empty_button("empty-capture", "Capture a thought", "Ctrl J", cx.listener(
                            |ws, _, window, cx| ws.open(Screen::Capture, window, cx),
                        ))),
                )
                .children(cx.try_global::<EmptyPageExtra>().copied().map(|extra| {
                    div().w_full().max_w(px(480.)).px(px(16.)).pt(px(12.)).child((extra.0)(cx))
                }))
                .into_any_element()
        });
        let families = crate::families(cx);
        Self::hears_of_sides(div().id("workspace"), cx)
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
            .on_action(page(cx, |ws, _: &NewEssay, window, cx| ws.open(Screen::Essay { doc: None }, window, cx)))
            .on_action(page(cx, |ws, _: &OpenBook, window, cx| ws.open(Screen::Book, window, cx)))
            .on_action(page(cx, |ws, _: &OpenPdf, window, cx| ws.ask_for_pdf(window, cx)))
            .on_action(page(cx, |ws, _: &OpenVideo, window, cx| ws.ask_for_video(window, cx)))
            .on_action(page(cx, |ws, _: &OpenYouTube, window, cx| ws.ask_for_youtube(window, cx)))
            .on_action(video_key::<VideoPlayPause>(cx, VideoRemote::PlayPause))
            .on_action(video_key::<VideoSkipBack>(cx, VideoRemote::SkipBack))
            .on_action(video_key::<VideoSkipForward>(cx, VideoRemote::SkipForward))
            .on_action(video_key::<InsertVideoTimestamp>(cx, VideoRemote::InsertTimestamp))
            .on_drop(cx.listener(|ws, files: &gpui_kit::ExternalPaths, window, cx| ws.dropped(files.paths(), window, cx)))
            .on_action(page(cx, |ws, _: &OpenSettings, window, cx| ws.open(Screen::Settings, window, cx)))
            .on_action(cx.listener(|ws, _: &Capture, window, cx| ws.open(Screen::Capture, window, cx)))
            .on_action(cx.listener(|ws, _: &OpenPalette, window, cx| ws.open_palette(false, window, cx)))
            .on_action(cx.listener(|ws, _: &OpenPaletteCommands, window, cx| ws.open_palette(true, window, cx)))
            .on_action(page(cx, |ws, _: &CloseTab, window, cx| {
                if let Some(a) = ws.active {
                    ws.close_tab(a, window, cx)
                }
            }))
            .on_action(page(cx, |ws, _: &NextTab, window, cx| ws.step_tab(true, window, cx)))
            .on_action(page(cx, |ws, _: &PrevTab, window, cx| ws.step_tab(false, window, cx)))
            .on_action(cx.listener(|ws, _: &ToggleSidebar, _, cx| ws.toggle_sidebar(cx)))
            .on_action(page(cx, |ws, _: &ToggleFocusMode, window, cx| ws.toggle_focus_mode(window, cx)))
            .on_action(cx.listener(|ws, _: &NextControl, window, cx| ws.step_focus(true, window, cx)))
            .on_action(cx.listener(|ws, _: &PreviousControl, window, cx| ws.step_focus(false, window, cx)))
            .on_action(cx.listener(|ws, _: &CloseOverlay, window, cx| {
                if ws.has_overlay() {
                    ws.close_overlay(window, cx)
                } else if ws.in_focus_mode() {
                    ws.leave_focus_mode(window, cx)
                } else {
                    cx.propagate()
                }
            }))
            .when_some_else(sidebar_shown, |d| d.child(self.render_sidebar(window, cx)))
            .child(if alone { self.render_page_alone(self.render_page_in_use(cx)) } else {
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(self.render_title_strip(sidebar_shown, cx))
                    .child(self.render_pages(nothing, cx))
                    .child(shell::status_bar(self.status_left.clone(), self.render_status_right(cx)))
                    .into_any_element()
            })
            .children(self.overlay.as_ref().map(|o| {
                div()
                    .id("overlay-scrim")
                    // Without this a press in the dialog also reaches the page behind it, and typing goes there.
                    .occlude()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .bg(scrim())
                    .flex()
                    .flex_col()
                    .items_center()
                    .pt(px(96.))
                    .on_click(cx.listener(|ws, _, window, cx| ws.close_overlay(window, cx)))
                    .child(
                        div()
                            .id("overlay-body")
                            .key_context(OVERLAY_CONTEXT)
                            .track_focus(&self.overlay_body)
                            .role(Role::Dialog)
                            .aria_label("Dialog")
                            // A click on an empty part of the dialog leaves the keyboard where it is. The dialog's own
                            // margin is outside of this: it looks like the background, and a click there closes.
                            .child(
                                div()
                                    .id("overlay-view")
                                    .on_click(|_, _, cx| cx.stop_propagation())
                                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                                    .child(o.view.clone()),
                            ),
                    )
            }))
    }
}

/// Whether a keystroke counts as typing text (for auto-pausing a lecture video while taking notes).
/// Navigation keys, function keys, modifier shortcuts, and Escape are ignored so scrolling or
/// switching panes never interrupts playback.
pub fn is_typing_keystroke(
    key: &str,
    key_char: Option<&str>,
    ctrl: bool,
    alt: bool,
    platform: bool,
) -> bool {
    if ctrl || alt || platform {
        return false;
    }
    if matches!(key, "backspace" | "delete" | "enter" | "space") {
        return true;
    }
    if let Some(ch) = key_char
        && !ch.is_empty()
        && !ch.chars().all(char::is_control)
    {
        return true;
    }
    key.chars().count() == 1 && !key.chars().all(char::is_control)
}

#[cfg(test)]
mod video_tests {
    use std::path::PathBuf;

    use gpui_kit::assets::IconName;

    use super::{Screen, is_typing_keystroke};

    #[test]
    fn typing_keystroke_classifier_ignores_shortcuts_and_navigation() {
        assert!(is_typing_keystroke("a", Some("a"), false, false, false));
        assert!(is_typing_keystroke("A", Some("A"), false, false, false));
        assert!(is_typing_keystroke("space", Some(" "), false, false, false));
        assert!(is_typing_keystroke("backspace", None, false, false, false));
        assert!(is_typing_keystroke("enter", None, false, false, false));
        assert!(is_typing_keystroke("x", None, false, false, false));

        // Shortcuts and navigation keys must not pause the video.
        assert!(!is_typing_keystroke("s", Some("s"), true, false, false));
        assert!(!is_typing_keystroke("space", Some(" "), false, true, false));
        assert!(!is_typing_keystroke("t", Some("t"), true, true, false));
        assert!(!is_typing_keystroke("left", None, false, false, false));
        assert!(!is_typing_keystroke("up", None, false, false, false));
        assert!(!is_typing_keystroke("escape", None, false, false, false));
        assert!(!is_typing_keystroke("tab", None, false, false, false));
        assert!(!is_typing_keystroke("f2", None, false, false, false));
    }

    #[test]
    fn video_screen_title_icon_and_identity() {
        let a = Screen::Video { path: PathBuf::from("C:\\Lectures\\Hegel Lecture 01.mp4") };
        let b = Screen::Video { path: PathBuf::from("C:\\Lectures\\Hegel Lecture 01.mp4") };
        let c = Screen::Video { path: PathBuf::from("C:\\Lectures\\Hegel Lecture 02.mp4") };
        assert_eq!(a.default_title(), "Hegel Lecture 01");
        assert_eq!(a.icon(), IconName::Film);
        assert!(a.same_tab(&b));
        assert!(!a.same_tab(&c));
    }
}

