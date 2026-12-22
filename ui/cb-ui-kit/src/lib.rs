//! Studio UI kit: theme, fonts, shell widgets and the `Workspace` that hosts the screens.
//!
//! Screens live in cb-ui-screens and are created
//! through a `ScreenFactory` registered at startup, so this crate never depends on them.

pub mod assets;
pub mod events;
pub mod focus_mode;
pub mod fonts;
pub mod move_to;
pub mod name_box;
pub mod new_in;
pub mod palette;
pub mod scroll;
pub mod shell;
pub mod theme;
pub mod unsent;
pub mod working;
pub mod workspace;

use std::sync::Arc;

use cb_api::CoreApi;
use gpui_kit::{App, Global};

pub use assets::StudioAssets;
pub use focus_mode::{ToggleFocusMode, page_alone};
pub use fonts::Families;
pub use name_box::{NameBox, NameBoxDone};
pub use palette::{CommandPalette, PageCommand, add_command, add_page_commands};
pub use scroll::{around, scrolls};
pub use working::{AnswerNow, WorkingLine};
pub use workspace::{
    EssayRow, Place, Screen, ScreenFactory, ScreenView, VideoRemote, Workspace, set_empty_page_extra, set_place_reader,
    set_screen_factory,
};

/// The core handle every screen talks to.
#[derive(Clone)]
pub struct UiCore(pub Arc<dyn CoreApi>);
impl Global for UiCore {}

/// Font families resolved at startup (embedded fonts, else system fallbacks).
impl Global for Families {}

/// Initialises gpui-kit, fonts, the Studio theme, the core handle and the shell keymap.
/// Call once at startup instead of `gpui_kit::init`.
pub fn init(cx: &mut App, core: Arc<dyn CoreApi>) {
    gpui_kit::init(cx);
    let families = fonts::install(cx);
    if let Err(e) = theme::install(cx) {
        eprintln!("cb-ui-kit: the Studio themes failed to load, using the default theme: {e}");
    }
    cx.set_global(families);
    cx.set_global(UiCore(core));
    cx.bind_keys(workspace::keymap());
    cx.bind_keys(focus_mode::keymap());
    add_page_commands(cx, focus_mode::commands());
    add_command(cx, "New folder", |window, cx| {
        if let Some(ws) = Workspace::global(cx) {
            ws.update(cx, |ws, cx| ws.new_folder_in(None, window, cx));
        }
    });
    add_command(cx, "Open a book…", |window, cx| {
        if let Some(ws) = Workspace::global(cx) {
            ws.update(cx, |ws, cx| ws.ask_for_pdf(window, cx));
        }
    });
    add_command(cx, "Open a video…", |window, cx| {
        if let Some(ws) = Workspace::global(cx) {
            ws.update(cx, |ws, cx| ws.ask_for_video(window, cx));
        }
    });
    add_command(cx, "Open a YouTube video…", |window, cx| {
        if let Some(ws) = Workspace::global(cx) {
            ws.update(cx, |ws, cx| ws.ask_for_youtube(window, cx));
        }
    });
    cx.bind_keys(name_box::keymap());
    events::start_pump(cx);
}

/// The core handle set by `init`.
pub fn core(cx: &App) -> Arc<dyn CoreApi> {
    cx.global::<UiCore>().0.clone()
}

/// The font families set by `init` (defaults if `init` was not called, e.g. in unit tests).
pub fn families(cx: &App) -> Families {
    cx.try_global::<Families>().cloned().unwrap_or_default()
}
