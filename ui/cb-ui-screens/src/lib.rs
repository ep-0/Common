//! Studio screens (studio-ui.md §4). One view entity per screen; `register` installs the factory
//! the cb-ui-kit `Workspace` uses to create them.
//!
//! Owner: agent C (docs/design/ui-prototype.md).

pub mod book;
pub mod capture;
pub mod dialogue;
pub mod essay;
pub mod history;
pub mod insert;
pub mod settings;
pub mod welcome;

use std::borrow::Cow;

use cb_types::{EntryKind, Timestamp};
use cb_ui_kit::{Screen, ScreenView, Workspace};
use gpui_kit::assets::IconName;
use gpui_kit::{App, AppContext as _, AssetSource, Focusable as _, KeyBinding, SharedString, actions};

pub use book::BookScreen;
pub use capture::CaptureOverlay;
pub use dialogue::DialogueScreen;
pub use essay::EssayScreen;
pub use history::HistoryScreen;
pub use insert::InsertPicker;
pub use settings::SettingsScreen;
pub use welcome::WelcomeScreen;

actions!(screens, [SaveEssay, InsertFromBook, Submit]);

pub fn keymap() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("ctrl-s", SaveEssay, Some(essay::CONTEXT)),
        KeyBinding::new("ctrl-;", InsertFromBook, Some(essay::CONTEXT)),
        KeyBinding::new("ctrl-shift-i", InsertFromBook, Some(essay::CONTEXT)),
        KeyBinding::new("ctrl-enter", Submit, Some(capture::CONTEXT)),
        KeyBinding::new("ctrl-enter", Submit, Some(dialogue::CONTEXT)),
    ]
}

/// Registers the screen factory and the editor/screen keymaps. Call after `cb_ui_kit::init`.
pub fn register(cx: &mut App) {
    cx.bind_keys(cb_ui_richtext::keymap());
    cx.bind_keys(keymap());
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
            ScreenView { view: v.into(), focus: None }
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

/// Sets the left status-bar slot.
pub(crate) fn set_status(window: &mut gpui_kit::Window, cx: &mut App, text: impl Into<SharedString>) {
    let text = text.into();
    with_workspace(window, cx, move |ws, _, cx| ws.set_status(text, cx));
}

gpui_kit::assets::icon_assets!(
    pub ScreenIcons,
    [Lightbulb, CircleQuestionMark, TextQuote, Gem, BookMarked, MessageCircle, CornerDownLeft, RotateCcw, PenLine, Quote]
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

/// "2m ago", "3h ago", "Yesterday", "Sun", "Dec 10" (UTC; TODO(prototype): local time zone, G9).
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
