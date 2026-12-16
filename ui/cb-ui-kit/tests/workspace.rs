//! Headless: the Studio Workspace builds on FakeCore, shows the shell, and the shell keymap works.
//! No screen factory is registered here, so screens are the kit's placeholders.

use std::time::Duration;

use cb_ui_kit::{Screen, Workspace};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, TestAppContext, px, size};

fn settle(cx: &mut TestAppContext, mut done: impl FnMut(&mut TestAppContext) -> bool) {
    // FakeCore resolves on its own thread: let real time pass between executor drains.
    for _ in 0..400 {
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("condition not reached");
}

#[test]
fn workspace_shell_on_fake_core() {
    let mut cx = TestAppContext::single();
    let mut script = cb_api::fake::sample_script();
    script.latency = Duration::ZERO;
    let core = cb_api::fake::start(script);
    cx.update(|cx| cb_ui_kit::init(cx, core.clone()));
    let win = cx.open_window(size(px(1440.), px(900.)), |window, cx| Workspace::new(Screen::Book, window, cx));
    let ws = win.update(&mut cx, |_, _, cx| cx.entity()).unwrap();
    let any = win.into();

    // The shell renders (sidebar, title strip, content, status bar) without panicking.
    // (Element lookup needs `.test_support()` observation, which the shell does not add.)
    cx.update_window(any, |_, window, cx| window.render_frame(cx)).unwrap();
    cx.update(|cx| assert!(ws.read(cx).sidebar_open()));
    cx.update(|cx| assert_eq!(ws.read(cx).tabs.len(), 1));

    // The sidebar lists load from core (recent dialogues from the sample script).
    settle(&mut cx, |cx| cx.update(|cx| !ws.read(cx).recent_dialogues.is_empty()));

    // Keymap: Ctrl+N opens an essay tab, Ctrl+Tab cycles, Ctrl+W closes.
    let press = |cx: &mut TestAppContext, k: &str| {
        cx.update_window(any, |_, window, cx| window.press(k, cx)).unwrap();
        cx.run_until_parked();
    };
    press(&mut cx, "ctrl-n");
    cx.update(|cx| {
        let w = ws.read(cx);
        assert_eq!(w.tabs.len(), 2);
        assert_eq!(w.active, Some(1));
        assert_eq!(w.tabs[1].screen, Screen::Essay { doc: None });
    });
    press(&mut cx, "ctrl-tab");
    cx.update(|cx| assert_eq!(ws.read(cx).active, Some(0)));
    press(&mut cx, "ctrl-shift-tab");
    cx.update(|cx| assert_eq!(ws.read(cx).active, Some(1)));
    press(&mut cx, "ctrl-w");
    cx.update(|cx| assert_eq!(ws.read(cx).tabs.len(), 1));

    // Ctrl+E focuses the Common Book singleton instead of opening a second one.
    press(&mut cx, "ctrl-e");
    cx.update(|cx| assert_eq!(ws.read(cx).tabs.len(), 1));

    // Ctrl+P opens the palette overlay, Escape closes it; Ctrl+J opens the capture overlay.
    press(&mut cx, "ctrl-p");
    cx.update(|cx| assert!(ws.read(cx).has_overlay()));
    press(&mut cx, "escape");
    cx.update(|cx| assert!(!ws.read(cx).has_overlay()));
    press(&mut cx, "ctrl-j");
    cx.update(|cx| assert!(ws.read(cx).has_overlay()));
    cx.update_window(any, |_, window, cx| ws.update(cx, |w, cx| w.close_overlay(window, cx))).unwrap();

    // Ctrl+\ hides the sidebar; the expand button appears in the title strip.
    press(&mut cx, "ctrl-\\");
    cx.update(|cx| assert!(!ws.read(cx).sidebar_open()));
    cx.update_window(any, |_, window, cx| window.render_frame(cx)).unwrap();

    // The event pump delivers core events into gpui (capture -> EntryCreated).
    let before = cx.update(|cx| cb_ui_kit::events::hub(cx).read(cx).pumped);
    let _pending = core.capture(cb_types::Capture {
        id: cb_types::EntryId::new(),
        text: "A thought for the pump test.".into(),
        origin: cb_types::EntryOrigin::QuickCapture,
        kind_hint: None,
        author: None,
        work: None,
        locator: None,
        user_source: None,
        tags: Vec::new(),
        private: false,
        enrich: false,
        context: None,
    });
    settle(&mut cx, |cx| cx.update(|cx| cb_ui_kit::events::hub(cx).read(cx).pumped > before));
}
