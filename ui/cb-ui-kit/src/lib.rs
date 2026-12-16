//! Studio UI kit: theme, fonts, shell widgets and the `Workspace` that hosts the screens.
//!
//! Owner: agent A (docs/design/ui-prototype.md). Screens live in cb-ui-screens and are created
//! through a `ScreenFactory` registered at startup, so this crate never depends on them.

pub mod assets;
pub mod events;
pub mod fonts;
pub mod palette;
pub mod shell;
pub mod theme;
pub mod workspace;

use std::sync::Arc;

use cb_api::CoreApi;
use gpui_kit::{App, Global};

pub use assets::StudioAssets;
pub use fonts::Families;
pub use palette::CommandPalette;
pub use workspace::{Screen, ScreenFactory, ScreenView, Workspace, set_screen_factory};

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
        eprintln!("cb-ui-kit: Studio theme failed to load, using the default theme: {e}");
    }
    cx.set_global(families);
    cx.set_global(UiCore(core));
    cx.bind_keys(workspace::keymap());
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
