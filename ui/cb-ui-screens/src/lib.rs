//! Studio screens (studio-ui.md §4). One view entity per screen; `register` installs the factory
//! the cb-ui-kit `Workspace` uses to create them.

pub mod anywhere;
pub mod backups;
pub mod essays_folder;
pub mod online;
mod plain;
pub mod review;
pub mod book;
pub mod capture;
pub mod citing;
pub mod dialogue;
pub mod earlier;
pub mod essay;
pub mod from_lesson;
pub mod essay_look;
mod export;
pub mod history;
pub mod insert;
pub mod lessons;
pub mod meaning;
pub mod reader;
pub mod reading;
pub mod settings;
mod source;
pub mod spelling;
pub mod toggle;
pub mod trash;
pub mod video;
pub mod web_page;
pub mod webview;
pub mod welcome;

use std::borrow::Cow;

use cb_types::{EntryKind, Timestamp};
use cb_ui_kit::{Screen, ScreenView, Workspace};
use gpui_kit::assets::IconName;
use gpui_kit::{App, AppContext as _, AssetSource, EntityId, Focusable as _, KeyBinding, SharedString, actions};

pub use book::BookScreen;
pub use capture::CaptureOverlay;
pub use dialogue::DialogueScreen;
pub use essay::EssayScreen;
pub use history::HistoryScreen;
pub use insert::InsertPicker;
pub use lessons::LessonsScreen;
pub use reader::ReaderScreen;
pub use settings::SettingsScreen;
pub use trash::TrashScreen;
pub use video::VideoScreen;
pub use web_page::WebScreen;
pub use welcome::WelcomeScreen;

actions!(
    screens,
    [SaveEssay, RenameEssay, InsertFromBook, Submit, RenameDialogue, KeepWorkedOut, ExportToWord, ExportToPdf, PrintEssay, ToggleSpelling, ToggleDimParagraphs, SetTargetLength, GoThroughNew, PairNotes, AddBibliography, PutAside, WriteRemark, WriteObjection, WrittenBefore, GoToChapter, LeaveNote, ShowEssayBeside]
);

/// Writes what the open essays, and the notes that are being changed, have not saved yet. The window closes when these are done.
pub fn save_open_essays(cx: &App) -> Vec<cb_api::Pending<()>> {
    let Some(ws) = Workspace::global(cx) else { return Vec::new() };
    let essays = ws.read(cx).tabs.iter().filter_map(|t| t.view.view.clone().downcast::<EssayScreen>().ok());
    let closed = essays.flat_map(|e| {
        let e = e.read(cx);
        // First what stands beside it: an essay with nothing at all goes as it is closed.
        let beside = e.store_beside_at_the_end(cx);
        beside.into_iter().chain(e.close(cx)).collect::<Vec<_>>()
    });
    closed.chain(book::save_open_forms(cx)).chain(reader::leave_open_books(cx)).collect()
}

/// Writes what is typed in the capture box, if it is open: the window is closing.
pub fn save_open_note(cx: &App) -> Option<cb_api::Pending<()>> {
    capture::save_open(cx)
}

/// Writes what was changed in a new note and not saved yet, for the same reason.
pub fn save_open_edit(cx: &App) -> Option<cb_api::Pending<u32>> {
    review::save_open(cx)
}

/// Opens the essay or video in this file, from the command line or from a second copy of the app.
pub fn open_file(ws: &gpui_kit::Entity<Workspace>, path: std::path::PathBuf, window: &mut gpui_kit::Window, cx: &mut App) {
    if cb_ui_kit::workspace::Dropped::of(&path) == cb_ui_kit::workspace::Dropped::Video {
        ws.update(cx, |ws, cx| ws.open_video(path, window, cx));
        return;
    }
    let opened = cb_ui_kit::core(cx).open_doc(path);
    ws.update(cx, |_, cx| {
        let opening = cx.spawn_in(window, async move |ws, cx| {
            let opened = opened.await;
            ws.update_in(cx, |ws, window, cx| match opened {
                Ok(doc) => ws.open(Screen::Essay { doc: Some(doc.meta.id) }, window, cx),
                Err(e) => ws.tell(e.to_string(), cb_types::NoticeLevel::Error, cx),
            })
        });
        opening.detach();
    });
}

/// What was typed and could not be sent, put back in front of anything typed since.
pub(crate) fn put_back(failed: &str, since: &str, gap: &str) -> String {
    match (failed.trim().is_empty(), since.trim().is_empty()) {
        (_, true) => failed.to_string(),
        (true, false) => since.to_string(),
        (false, false) => format!("{failed}{gap}{since}"),
    }
}

pub fn keymap() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("ctrl-s", SaveEssay, Some(essay::CONTEXT)),
        KeyBinding::new("f2", RenameEssay, Some(essay::CONTEXT)),
        KeyBinding::new("ctrl-shift-e", ExportToWord, Some(essay::CONTEXT)),
        KeyBinding::new("ctrl-;", InsertFromBook, Some(essay::CONTEXT)),
        KeyBinding::new("ctrl-shift-i", InsertFromBook, Some(essay::CONTEXT)),
        KeyBinding::new("ctrl-shift-x", PutAside, Some(essay::CONTEXT)),
        KeyBinding::new("ctrl-alt-m", WriteRemark, Some(essay::CONTEXT)),
        KeyBinding::new("ctrl-alt-w", WrittenBefore, Some(essay::CONTEXT)),
        KeyBinding::new("ctrl-alt-l", LeaveNote, Some(essay::CONTEXT)),
        KeyBinding::new("ctrl-shift-d", ToggleDimParagraphs, Some(essay::CONTEXT)),
        KeyBinding::new("ctrl-enter", Submit, Some(capture::CONTEXT)),
        KeyBinding::new("ctrl-enter", Submit, Some(dialogue::CONTEXT)),
        KeyBinding::new("ctrl-enter", Submit, Some(book::FORM)),
        KeyBinding::new("ctrl-alt-r", PairNotes, Some(book::CONTEXT)),
        KeyBinding::new("tab", cb_ui_kit::workspace::NextControl, Some("NoteForm > Input")),
        KeyBinding::new("shift-tab", cb_ui_kit::workspace::PreviousControl, Some("NoteForm > Input")),
        KeyBinding::new("f2", RenameDialogue, Some(dialogue::CONTEXT)),
        // The text box would indent, and its menu and buttons could not be reached from the keyboard.
        KeyBinding::new("tab", cb_ui_kit::workspace::NextControl, Some("Dialogue > Input")),
        KeyBinding::new("shift-tab", cb_ui_kit::workspace::PreviousControl, Some("Dialogue > Input")),
        KeyBinding::new("ctrl-enter", Submit, Some(dialogue::keep::CONTEXT)),
        KeyBinding::new("tab", cb_ui_kit::workspace::NextControl, Some("KeepPoints > Input")),
        KeyBinding::new("shift-tab", cb_ui_kit::workspace::PreviousControl, Some("KeepPoints > Input")),
        KeyBinding::new("tab", cb_ui_kit::workspace::NextControl, Some("AskBox > Input")),
        KeyBinding::new("shift-tab", cb_ui_kit::workspace::PreviousControl, Some("AskBox > Input")),
        KeyBinding::new("tab", cb_ui_kit::workspace::NextControl, Some("Jot > Input")),
        KeyBinding::new("shift-tab", cb_ui_kit::workspace::PreviousControl, Some("Jot > Input")),
    ]
}

/// Registers the screen factory and the editor/screen keymaps. Call after `cb_ui_kit::init`.
pub fn register(cx: &mut App) {
    cx.bind_keys(cb_ui_richtext::keymap());
    cx.bind_keys(keymap());
    cx.bind_keys(anywhere::keymap());
    cx.bind_keys(reader::keymap());
    cx.bind_keys(video::keymap());
    capture::load_unkept(cx);
    spelling::init(cx);
    essay_look::init(cx);
    online::init(cx);
    lessons::init(cx);
    video::init(cx);
    cb_ui_kit::add_page_commands(cx, essay::palette_commands());
    cb_ui_kit::add_page_commands(cx, book::palette_commands());
    cb_ui_kit::add_page_commands(cx, dialogue::keep::palette_commands());
    cb_ui_kit::add_page_commands(cx, from_lesson::palette_commands());
    cb_ui_kit::add_page_commands(cx, reader::palette_commands());
    cb_ui_kit::add_page_commands(cx, video::palette_commands());
    cb_ui_kit::add_command(cx, "An earlier note", earlier::open_another);
    cb_ui_kit::set_empty_page_extra(cx, |cx| earlier::Earlier::shared(cx).into());
    cb_ui_kit::set_place_reader(cx, |view, cx| {
        if let Ok(lessons) = view.clone().downcast::<LessonsScreen>() {
            return lessons.read(cx).place(cx);
        }
        if let Ok(video) = view.clone().downcast::<VideoScreen>() {
            return video.read(cx).place();
        }
        view.clone().downcast::<EssayScreen>().map(|e| e.read(cx).place(cx)).unwrap_or_default()
    });
    cb_ui_kit::unsent::set_reader(cx, |view, cx| {
        view.clone().downcast::<DialogueScreen>().ok().map(|d| d.read(cx).unsent(cx))
    });
    cb_ui_kit::set_screen_factory(cx, |screen, window, cx| match screen.clone() {
        Screen::Welcome => {
            let v = cx.new(|cx| WelcomeScreen::new(window, cx));
            ScreenView { view: v.into(), focus: None }
        }
        Screen::Essay { doc } => {
            let v = cx.new(|cx| EssayScreen::new(doc, window, cx));
            let focus = v.read(cx).editor.focus_handle(cx);
            ScreenView { view: v.into(), focus: Some(focus) }
        }
        Screen::Book => {
            let v = cx.new(|cx| BookScreen::new(window, cx));
            let focus = v.read(cx).focus.clone();
            ScreenView { view: v.into(), focus: Some(focus) }
        }
        Screen::History { doc, title } => {
            let v = cx.new(|cx| HistoryScreen::new(doc, title, window, cx));
            ScreenView { view: v.into(), focus: None }
        }
        Screen::Dialogue { id } => {
            let v = cx.new(|cx| DialogueScreen::new(id, window, cx));
            let focus = v.read(cx).composer_focus(cx);
            ScreenView { view: v.into(), focus: Some(focus) }
        }
        Screen::Settings => {
            let v = cx.new(|cx| SettingsScreen::new(window, cx));
            ScreenView { view: v.into(), focus: None }
        }
        Screen::Lessons { id } => {
            let v = cx.new(|cx| LessonsScreen::new(id, window, cx));
            let focus = v.read(cx).focus.clone();
            ScreenView { view: v.into(), focus: Some(focus) }
        }
        Screen::Reading { id } => {
            let v = cx.new(|cx| ReaderScreen::new(id, window, cx));
            let focus = v.read(cx).focus.clone();
            ScreenView { view: v.into(), focus: Some(focus) }
        }
        Screen::Video { path } => {
            let v = cx.new(|cx| VideoScreen::new(path, window, cx));
            let focus = v.read(cx).focus.clone();
            ScreenView { view: v.into(), focus: Some(focus) }
        }
        Screen::YouTube { video, .. } => {
            let title = screen.default_title();
            let v = cx.new(|cx| VideoScreen::youtube(&video, title, window, cx));
            let focus = v.read(cx).focus.clone();
            ScreenView { view: v.into(), focus: Some(focus) }
        }
        Screen::Web { address, .. } => {
            let title = screen.default_title();
            let v = cx.new(|cx| WebScreen::new(address, title, window, cx));
            let focus = v.read(cx).focus.clone();
            ScreenView { view: v.into(), focus: Some(focus) }
        }
        Screen::EssayBeside { doc } => essay::second::build(doc, window, cx),
        Screen::Trash => {
            let v = cx.new(|cx| TrashScreen::new(window, cx));
            ScreenView { view: v.into(), focus: None }
        }
        Screen::Capture => {
            let v = cx.new(|cx| CaptureOverlay::new(window, cx));
            let focus = v.read(cx).focus(cx);
            ScreenView { view: v.into(), focus: Some(focus) }
        }
    });
}

/// Runs `f` on the main window's workspace (later, so it is safe inside a workspace update).
pub(crate) fn with_workspace(
    window: &mut gpui_kit::Window,
    cx: &mut App,
    f: impl FnOnce(&mut Workspace, &mut gpui_kit::Window, &mut gpui_kit::Context<Workspace>) + 'static,
) {
    window.defer(cx, move |window, cx| {
        if let Some(ws) = Workspace::global(cx) {
            ws.update(cx, |ws, cx| f(ws, window, cx));
        }
    });
}

/// How wide the page `id` is, at text size 1: there may be another one beside it.
pub(crate) fn page_width(id: EntityId, window: &gpui_kit::Window, cx: &App) -> f32 {
    match Workspace::global(cx) {
        Some(ws) => ws.read(cx).page_width(id, window),
        None => f32::from(window.viewport_size().width) / cb_ui_kit::theme::scale(),
    }
}

/// Whether the page `id` is in use. Only then does it take the keyboard when something has arrived: somebody may have
/// gone on elsewhere.
pub(crate) fn in_use(id: EntityId, cx: &App) -> bool {
    Workspace::global(cx).is_none_or(|ws| ws.read(cx).in_use(id))
}

/// A page that is less wide than this, such as one of two on a small screen, leaves out what its header can spare.
pub(crate) const NARROW: f32 = 480.;

/// The room at both sides of a page of this width.
pub(crate) fn margin(width: f32) -> f32 {
    ((width - 260.) * 0.16).clamp(20., 48.)
}

/// The room around an essay, which has margins of its own, where `width` is there for both.
pub(crate) fn around_text(width: f32) -> f32 {
    ((width - 500.) * 0.2).clamp(0., 48.)
}

/// Sets the standing line of the page `id`, which shows while that is the page in use.
pub(crate) fn set_page_status(
    window: &mut gpui_kit::Window,
    cx: &mut App,
    id: EntityId,
    text: impl Into<SharedString>,
) {
    let text = text.into();
    with_workspace(window, cx, move |ws, _, cx| ws.set_page_status(id, text, cx));
}

/// Shows everything around the page again, when something was asked for that stands there.
pub(crate) fn leave_focus_mode(window: &mut gpui_kit::Window, cx: &mut App) {
    if cb_ui_kit::page_alone(cx) {
        with_workspace(window, cx, |ws, window, cx| ws.leave_focus_mode(window, cx));
    }
}

/// Sets the left status-bar slot: something that was done, or could not be.
pub(crate) fn set_status(window: &mut gpui_kit::Window, cx: &mut App, text: impl Into<SharedString>) {
    let text = text.into();
    with_workspace(window, cx, move |ws, _, cx| ws.set_status(text, cx));
}

/// Says for some seconds what was done, also while an essay is saved and its words are counted.
pub(crate) fn say(window: &mut gpui_kit::Window, cx: &mut App, text: impl Into<SharedString>) {
    let text = text.into();
    with_workspace(window, cx, move |ws, _, cx| ws.tell(text, cb_types::NoticeLevel::Info, cx));
}

gpui_kit::assets::icon_assets!(
    pub ScreenIcons,
    [Check, ArrowLeft, Lightbulb, CircleQuestionMark, TextQuote, Gem, BookMarked, MessageCircle, CornerDownLeft, RotateCcw, RotateCw, Play, Pause, Volume2, VolumeX, PenLine, Quote, FolderOpen, Lock, LockOpen, Glasses, Bookmark, MessageSquareText, MoveHorizontal]
);

/// `cb_ui_kit::StudioAssets` plus the icons the screens use (pass to `application().with_assets`).
pub struct ScreenAssets;

impl AssetSource for ScreenAssets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
        if let Some(bytes) = ScreenIcons.load(path)? {
            return Ok(Some(bytes));
        }
        cb_ui_kit::StudioAssets.load(path)
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
        let mut paths = cb_ui_kit::StudioAssets.list(path)?;
        paths.extend(ScreenIcons.list(path)?);
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

/// The kind icon used in lists and the detail panel (studio-ui.md §4.2).
pub(crate) fn kind_icon(kind: EntryKind) -> IconName {
    match kind {
        EntryKind::Thought => IconName::Lightbulb,
        EntryKind::Quote => IconName::Quote,
        EntryKind::Excerpt => IconName::TextQuote,
        EntryKind::Question => IconName::CircleQuestionMark,
        EntryKind::Observation => IconName::Eye,
        EntryKind::Insight => IconName::Gem,
        EntryKind::Reference => IconName::BookMarked,
    }
}

pub(crate) fn kind_name(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::Thought => "Thought",
        EntryKind::Quote => "Quote",
        EntryKind::Excerpt => "Excerpt",
        EntryKind::Question => "Question",
        EntryKind::Observation => "Observation",
        EntryKind::Insight => "Insight",
        EntryKind::Reference => "Reference",
    }
}

/// "2m ago", "3h ago", "Yesterday" (24 to 48 hours ago), "Sun", "Dec 10". The weekday and the date are those of UTC.
pub fn relative_date(ts: Timestamp, now: Timestamp) -> String {
    let secs = (now.as_second() - ts.as_second()).max(0);
    match secs {
        0..60 => "Just now".into(),
        60..3600 => format!("{}m ago", secs / 60),
        3600..86_400 => format!("{}h ago", secs / 3600),
        86_400..172_800 => "Yesterday".into(),
        172_800..604_800 => ts.strftime("%a").to_string(),
        _ => {
            let day = ts.strftime("%d").to_string();
            format!("{} {}", ts.strftime("%b"), day.trim_start_matches('0'))
        }
    }
}

/// Date group of a list row: Today, This week, Earlier.
pub(crate) fn date_group(ts: Timestamp, now: Timestamp) -> &'static str {
    match (now.as_second() - ts.as_second()).max(0) {
        0..86_400 => "Today",
        86_400..604_800 => "This week",
        _ => "Earlier",
    }
}

/// The beginning of `text`, on one line.
pub(crate) fn cut(text: &str, chars: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(chars) {
        Some((at, _)) => format!("{}…", line[..at].trim_end()),
        None => line,
    }
}

/// "1,284".
pub(crate) fn thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn relative_dates() {
        let now: cb_types::Timestamp = "2026-12-16T12:00:00Z".parse().unwrap();
        let ago = |s: i64| cb_types::Timestamp::from_second(now.as_second() - s).unwrap();
        assert_eq!(super::relative_date(ago(5), now), "Just now");
        assert_eq!(super::relative_date(ago(120), now), "2m ago");
        assert_eq!(super::relative_date(ago(3 * 3600), now), "3h ago");
        assert_eq!(super::relative_date(ago(30 * 3600), now), "Yesterday");
        assert_eq!(super::relative_date(ago(20 * 86_400), now), "Nov 26");
        assert_eq!(super::date_group(ago(3 * 86_400), now), "This week");
    }

    #[test]
    fn thousands_groups_digits() {
        assert_eq!(super::thousands(7), "7");
        assert_eq!(super::thousands(1284), "1,284");
        assert_eq!(super::thousands(1234567), "1,234,567");
    }
}
