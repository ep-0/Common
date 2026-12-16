//! Runnable Studio prototype on the in-memory FakeCore (no disk, no Ollama):
//!   cargo run -p cb-ui-screens --example prototype
//! TODO(prototype): the real app binary (cb-core, single instance, session restore) lands at merge.

use cb_ui_kit::{Screen, Workspace};
use gpui_kit::{AppContext as _, Bounds, WindowBounds, WindowOptions, px, size};

fn main() {
    let core = cb_api::fake::start(cb_api::fake::sample_script());
    // CB_SCREEN=essay|book|dialogue|settings|capture picks the first screen (dev convenience).
    let first = match std::env::var("CB_SCREEN").as_deref() {
        Ok("essay") => Screen::Essay { doc: None },
        Ok("book") => Screen::Book,
        Ok("dialogue") => Screen::Dialogue { id: None },
        Ok("settings") => Screen::Settings,
        Ok("capture") => Screen::Capture,
        _ => Screen::Welcome,
    };
    gpui_kit::application().with_assets(cb_ui_screens::ScreenAssets).run(move |cx| {
        cb_ui_kit::init(cx, core);
        cb_ui_screens::register(cx);
        let bounds = Bounds::centered(None, size(px(1440.), px(900.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(960.), px(600.))),
            ..gpui_kit::component::TitleBar::window_options()
        };
        gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| Workspace::new(first, window, cx)))
            .detach();
        cx.activate(true);
    });
}
