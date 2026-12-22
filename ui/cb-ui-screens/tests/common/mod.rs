//! A headless window on FakeCore for the screen tests, and helpers to press, click and type in it.
#![allow(dead_code)]

use std::time::Duration;

use cb_ui_kit::{Screen, Workspace};
use cb_ui_screens::{CaptureOverlay, EssayScreen};
use gpui_kit::base::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, AppContext as _, Entity, TestAppContext, px, size};

pub struct H {
    pub cx: TestAppContext,
    win: AnyWindowHandle,
    pub ws: Entity<Workspace>,
    pub core: std::sync::Arc<dyn cb_api::CoreApi>,
}

/// The workspace itself is the window here; the app's window puts the kit's root around it, which binds Tab too.
pub fn open(first: Screen) -> H {
    open_with(first, |_| {})
}

/// The same with changes to what FakeCore starts with.
pub fn open_with(first: Screen, change: impl FnOnce(&mut cb_api::fake::FakeScript)) -> H {
    let mut script = cb_api::fake::sample_script();
    script.latency = Duration::ZERO;
    // The folder for essays is empty, unless a test says otherwise.
    script.library.clear();
    change(&mut script);
    open_on(cb_api::fake::start(script), Some(first))
}

/// A window on `core`; without a first screen it opens what was open last time.
pub fn open_on(core: std::sync::Arc<dyn cb_api::CoreApi>, first: Option<Screen>) -> H {
    let mut cx = with_screens(&core);
    let win = cx.open_window(size(px(1440.), px(900.)), |window, cx| workspace(first, window, cx));
    let ws = win.update(&mut cx, |_, _, cx| cx.entity()).unwrap();
    shown(H { cx, win: win.into(), ws, core })
}

/// The same in a window like the one of the app: its outermost part is the kit's, which copies what is selected in a
/// page.
pub fn open_as_the_app(core: std::sync::Arc<dyn cb_api::CoreApi>, first: Option<Screen>) -> H {
    let mut cx = with_screens(&core);
    let mut ws = None;
    let win = cx.open_window(size(px(1440.), px(900.)), |window, cx| {
        let made = cx.new(|cx| workspace(first, window, cx));
        ws = Some(made.clone());
        Root::new(made, window, cx)
    });
    shown(H { cx, win: win.into(), ws: ws.unwrap(), core })
}

fn with_screens(core: &std::sync::Arc<dyn cb_api::CoreApi>) -> TestAppContext {
    let cx = TestAppContext::single();
    cx.update(|cx| {
        cb_ui_kit::init(cx, core.clone());
        cb_ui_screens::register(cx);
    });
    cx
}

fn workspace(
    first: Option<Screen>,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::Context<Workspace>,
) -> Workspace {
    match first {
        Some(first) => Workspace::new(first, window, cx),
        None => Workspace::reopening(window, cx),
    }
}

fn shown(mut h: H) -> H {
    // Text boxes only hear of losing the keyboard in the active window.
    h.with(&h.ws.clone(), |_, window, _| window.activate_window());
    h.render();
    h
}

impl H {
    pub fn any(&self) -> AnyWindowHandle {
        self.win
    }

    pub fn render(&mut self) {
        self.cx.run_until_parked();
        let any = self.any();
        self.cx.update_window(any, |_, window, cx| window.render_frame(cx)).unwrap();
    }

    /// FakeCore resolves on its own thread: let real time (and simulated timers) pass.
    pub fn settle(&mut self, what: &str, mut done: impl FnMut(&mut gpui_kit::App) -> bool) {
        for _ in 0..600 {
            self.cx.run_until_parked();
            if self.cx.update(|cx| done(cx)) {
                self.render();
                return;
            }
            self.cx.executor().advance_clock(Duration::from_millis(100));
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("timed out waiting for: {what}");
    }

    /// The active tab's view as `T`.
    pub fn active<T: 'static>(&mut self) -> Entity<T> {
        let ws = self.ws.clone();
        self.cx.update(|cx| {
            let w = ws.read(cx);
            let ix = w.active.expect("an active tab");
            w.tabs[ix].view.view.clone().downcast::<T>().ok().expect("active tab has the expected screen")
        })
    }

    pub fn with<T: 'static, R>(
        &mut self,
        e: &Entity<T>,
        f: impl FnOnce(&mut T, &mut gpui_kit::Window, &mut gpui_kit::Context<T>) -> R,
    ) -> R {
        let any = self.any();
        let e = e.clone();
        self.cx.update_window(any, |_, window, cx| e.update(cx, |v, cx| f(v, window, cx))).unwrap()
    }

    pub fn press(&mut self, key: &str) {
        let any = self.any();
        self.cx.update_window(any, |_, window, cx| window.press(key, cx)).unwrap();
        self.render();
    }

    /// What Windows sends again and again while a key is held down.
    pub fn repeat(&mut self, key: &'static str) {
        let any = self.any();
        let keystroke = gpui_kit::Keystroke::parse(key).unwrap();
        let held = gpui_kit::KeyDownEvent { keystroke, is_held: true, prefer_character_input: false };
        self.cx
            .update_window(any, |_, window, cx| window.dispatch_event(gpui_kit::PlatformInput::KeyDown(held), cx))
            .unwrap();
        self.render();
    }

    pub fn has_overlay(&mut self) -> bool {
        let ws = self.ws.clone();
        self.cx.update(|cx| ws.read(cx).has_overlay())
    }

    pub fn close_overlay(&mut self) {
        let ws = self.ws.clone();
        let any = self.any();
        self.cx.update_window(any, |_, window, cx| ws.update(cx, |w, cx| w.close_overlay(window, cx))).unwrap();
        self.cx.run_until_parked();
    }
}

/// Waits for a FakeCore `Pending` on this thread (FakeCore resolves on its own thread).
pub fn futures_block<T>(p: impl std::future::Future<Output = Result<T, cb_api::CoreError>>) -> T {
    use std::sync::Arc;
    use std::task::{Context, Poll, Wake, Waker};
    struct W(std::thread::Thread);
    impl Wake for W {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Waker::from(Arc::new(W(std::thread::current())));
    let mut cx = Context::from_waker(&waker);
    let mut p = std::pin::pin!(p);
    loop {
        if let Poll::Ready(r) = p.as_mut().poll(&mut cx) {
            return r.expect("core call");
        }
        std::thread::park_timeout(Duration::from_millis(20));
    }
}

/// An essay with text, and the keyboard in it.
pub fn essay_with_text(h: &mut H) -> (Entity<EssayScreen>, Entity<cb_ui_richtext::RichTextView>) {
    let essay = h.active::<EssayScreen>();
    let editor = h.cx.update(|cx| essay.read(cx).editor.clone());
    // It gets its file with the first word.
    h.with(&editor, |v, window, cx| v.insert_at_caret("x", window, cx));
    h.settle("the file", |cx| essay.read(cx).doc.is_some());
    let text = "Boredom and attention shape the imagination of a writer. ".repeat(60);
    h.with(&editor, |v, window, cx| v.load_markdown(&text, window, cx));
    h.render();
    (essay, editor)
}

pub fn click(h: &mut H, x: f32, y: f32) {
    let any = h.any();
    let mut vcx = gpui_kit::VisualTestContext::from_window(any, &h.cx);
    vcx.simulate_click(gpui_kit::point(px(x), px(y)), gpui_kit::Modifiers::default());
    h.render();
}

/// Opens the menu of the button `button` and clicks the item called `item` in it, as with the mouse.
pub fn choose_in_menu(h: &mut H, button: &'static str, item: &str) {
    use gpui_kit::test::TestQueryExt as _;
    let any = h.any();
    h.cx.update_window(any, |_, window, cx| window.click(button, cx)).unwrap();
    h.render();
    let at = h.cx.update_window(any, |_, window, _| window.find_by_label(item).bounds().center()).unwrap();
    click(h, at.x.into(), at.y.into());
}

pub fn type_text(h: &mut H, text: &str) {
    let any = h.any();
    h.cx.update_window(any, |_, window, cx| window.input(text, cx)).unwrap();
    h.render();
}

/// Where the file of an essay is now: its name follows its title.
pub fn path_of(h: &mut H, doc: cb_types::DocId) -> std::path::PathBuf {
    let all = futures_block(h.core.recent_docs(0));
    all.into_iter().find(|d| d.meta.id == doc).expect("the essay is listed").meta.path
}

/// The text of an essay as the core has it.
pub fn on_disk(h: &mut H, path: &std::path::Path) -> String {
    let mut opened = std::pin::pin!(h.core.open_doc(path.to_path_buf()));
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        match opened.as_mut().poll(&mut cx) {
            std::task::Poll::Ready(doc) => return doc.expect("the essay opens").text,
            std::task::Poll::Pending => std::thread::sleep(Duration::from_millis(1)),
        }
    }
}

pub fn wait_on_disk(h: &mut H, path: &std::path::Path, text: &str) {
    for _ in 0..200 {
        if on_disk(h, path).contains(text) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("not saved: {text}");
}

/// The open capture box.
pub fn capture_box(h: &mut H) -> Entity<CaptureOverlay> {
    let ws = h.ws.clone();
    h.cx.update(|cx| {
        let view = ws.read(cx).overlay_view().expect("a dialog").clone();
        view.downcast::<CaptureOverlay>().ok().expect("the capture box")
    })
}

pub fn captured(h: &mut H) -> String {
    let cap = capture_box(h);
    h.cx.update(|cx| cap.read(cx).text(cx))
}

pub fn tab_count(h: &mut H) -> usize {
    let ws = h.ws.clone();
    h.cx.update(|cx| ws.read(cx).tabs.len())
}

/// Names of the controls a screen reader sees on the window.
pub fn control_names(h: &mut H) -> Vec<String> {
    let any = h.any();
    gpui_kit::VisualTestContext::from_window(any, &h.cx).simulate_accessibility_activation();
    h.render();
    h.render();
    let tree = h.cx.update_window(any, |_, window, _| window.debug_a11y_tree_json()).unwrap().expect("a tree");
    let tree: serde_json::Value = serde_json::from_str(&tree).unwrap();
    let nodes = tree["nodes"].as_object().expect("nodes");
    nodes.values().filter_map(|n| n["aria"]["label"].as_str().map(str::to_owned)).collect()
}

/// Whether the keyboard is in the text of the essay in front, where Tab indents a line.
fn is_in_essay(h: &mut H) -> bool {
    let ws = h.ws.clone();
    let text = h.cx.update(|cx| {
        let w = ws.read(cx);
        let essay = w.active.and_then(|ix| w.tabs[ix].view.view.clone().downcast::<EssayScreen>().ok())?;
        Some(gpui_kit::Focusable::focus_handle(essay.read(cx).editor.read(cx), cx))
    });
    let any = h.any();
    text.is_some_and(|text| h.cx.update_window(any, |_, window, _| text.is_focused(window)).unwrap())
}

/// Goes to the control of that name with Tab (from the text of an essay with F6), and presses it.
pub fn press_named(h: &mut H, name: &str) {
    control_names(h);
    let any = h.any();
    for _ in 0..300 {
        let tree = h.cx.update_window(any, |_, window, _| window.debug_a11y_tree_json()).unwrap().expect("a tree");
        let tree: serde_json::Value = serde_json::from_str(&tree).unwrap();
        if tree["gpui_focus"].as_str().is_some_and(|f| tree["nodes"][f]["aria"]["label"] == name) {
            return h.press("enter");
        }
        let on = if is_in_essay(h) { "f6" } else { "tab" };
        h.press(on);
    }
    panic!("no control called {name:?} can be reached with Tab");
}

/// The essays the sidebar lists, top to bottom.
pub fn listed(h: &mut H) -> Vec<String> {
    let ws = h.ws.clone();
    h.cx.update(|cx| ws.read(cx).essays.iter().map(|e| e.title.to_string()).collect())
}
