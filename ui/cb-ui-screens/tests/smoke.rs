//! Headless smoke tests: every screen builds, loads from FakeCore and renders; the main action of
//! each screen works end to end against FakeCore (no disk, no Ollama).

use std::time::Duration;

use cb_ui_kit::{Screen, Workspace};
use cb_ui_screens::{
    BookScreen, CaptureOverlay, DialogueScreen, EssayScreen, HistoryScreen, SettingsScreen, WelcomeScreen,
};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, AppContext as _, Entity, TestAppContext, WindowHandle, px, size};

struct H {
    cx: TestAppContext,
    win: WindowHandle<Workspace>,
    ws: Entity<Workspace>,
}

fn open(first: Screen) -> H {
    let mut cx = TestAppContext::single();
    let mut script = cb_api::fake::sample_script();
    script.latency = Duration::ZERO;
    let core = cb_api::fake::start(script);
    cx.update(|cx| {
        cb_ui_kit::init(cx, core);
        cb_ui_screens::register(cx);
    });
    let win = cx.open_window(size(px(1440.), px(900.)), |window, cx| Workspace::new(first, window, cx));
    let ws = win.update(&mut cx, |_, _, cx| cx.entity()).unwrap();
    let mut h = H { cx, win, ws };
    h.render();
    h
}

impl H {
    fn any(&self) -> AnyWindowHandle {
        self.win.into()
    }

    fn render(&mut self) {
        self.cx.run_until_parked();
        let any = self.any();
        self.cx.update_window(any, |_, window, cx| window.render_frame(cx)).unwrap();
    }

    /// FakeCore resolves on its own thread: let real time (and simulated timers) pass.
    fn settle(&mut self, what: &str, mut done: impl FnMut(&mut gpui_kit::App) -> bool) {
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
    fn active<T: 'static>(&mut self) -> Entity<T> {
        let ws = self.ws.clone();
        self.cx.update(|cx| {
            let w = ws.read(cx);
            let ix = w.active.expect("an active tab");
            w.tabs[ix].view.view.clone().downcast::<T>().ok().expect("active tab has the expected screen")
        })
    }

    fn with<T: 'static, R>(
        &mut self,
        e: &Entity<T>,
        f: impl FnOnce(&mut T, &mut gpui_kit::Window, &mut gpui_kit::Context<T>) -> R,
    ) -> R {
        let any = self.any();
        let e = e.clone();
        self.cx.update_window(any, |_, window, cx| e.update(cx, |v, cx| f(v, window, cx))).unwrap()
    }

    fn has_overlay(&mut self) -> bool {
        let ws = self.ws.clone();
        self.cx.update(|cx| ws.read(cx).has_overlay())
    }

    fn close_overlay(&mut self) {
        let ws = self.ws.clone();
        let any = self.any();
        self.cx.update_window(any, |_, window, cx| ws.update(cx, |w, cx| w.close_overlay(window, cx))).unwrap();
        self.cx.run_until_parked();
    }
}

#[test]
fn welcome_screen() {
    let mut h = open(Screen::Welcome);
    let _ = h.active::<WelcomeScreen>();
    h.render();
}

#[test]
fn essay_screen_open_edit_save_inspector_insert() {
    let mut h = open(Screen::Essay { doc: None });
    let essay = h.active::<EssayScreen>();
    h.settle("new essay created", |cx| essay.read(cx).doc.is_some());

    // Type a passage and save through CoreApi.
    let editor = h.cx.update(|cx| essay.read(cx).editor.clone());
    h.with(&editor, |v, window, cx| {
        v.load_markdown("# On boredom\n\nBoredom and attention shape the imagination of a writer.\n", window, cx)
    });
    h.with(&essay, |e, window, cx| e.save(cb_types::SaveReason::Explicit, window, cx));
    h.settle("saved", |cx| essay.read(cx).doc.as_ref().is_some_and(|d| d.word_count > 0));

    // Inspector panes render.
    for pane in [cb_ui_screens::essay::Pane::Sources, cb_ui_screens::essay::Pane::Discuss, cb_ui_screens::essay::Pane::Related] {
        h.with(&essay, |e, _, cx| e.set_pane(pane, cx));
        h.render();
    }

    // Insert picker (Ctrl+;) opens as an overlay.
    h.with(&essay, |e, window, cx| e.open_insert_picker(window, cx));
    h.settle("insert picker open", |_| true);
    assert!(h.has_overlay());
    h.render();
    h.close_overlay();

    // Inserting a note from the book lands in the essay.
    let before = h.cx.update(|cx| editor.read(cx).save_markdown());
    let core = h.cx.update(|cx| cb_ui_kit::core(cx));
    let page = futures_block(core.query_entries(cb_types::EntryQuery { limit: 1, ..Default::default() }));
    let first = page.items.into_iter().next().expect("sample notes");
    h.with(&essay, |e, window, cx| e.insert_note(first.id, first.kind, window, cx));
    h.settle("note inserted", |cx| editor.read(cx).save_markdown() != before);
}

#[test]
fn book_screen_views_detail_history() {
    let mut h = open(Screen::Book);
    let book = h.active::<BookScreen>();
    h.settle("notes listed and detail loaded", |cx| {
        let b = book.read(cx);
        !b.entries.is_empty() && b.detail.is_some()
    });

    h.with(&book, |b, _, cx| b.set_view(cb_ui_screens::book::BookView::Quotes, cx));
    h.settle("quotes view", |cx| {
        let b = book.read(cx);
        b.detail.is_some()
            && b.entries.iter().all(|e| matches!(e.kind, cb_types::EntryKind::Quote | cb_types::EntryKind::Excerpt))
    });

    // ⋯ → Version history opens the dialog over the workspace.
    h.with(&book, |b, _, cx| b.set_view(cb_ui_screens::book::BookView::Thoughts, cx));
    h.settle("thoughts view", |cx| book.read(cx).detail.is_some());
    h.with(&book, |b, window, cx| b.open_history(window, cx));
    h.settle("history dialog", |_| true);
    assert!(h.has_overlay());
    h.render();
    h.close_overlay();
}

#[test]
fn capture_overlay_keeps_a_note() {
    let mut h = open(Screen::Capture);
    assert!(h.has_overlay(), "Capture opens as an overlay");
    h.render();
    h.close_overlay();

    // Ctrl+J opens it again.
    let any = h.any();
    h.cx.update_window(any, |_, window, cx| window.press("ctrl-j", cx)).unwrap();
    h.cx.run_until_parked();
    assert!(h.has_overlay());
    h.close_overlay();

    // Keeping (Ctrl+Enter's handler) stores the note through CoreApi.
    let cap = h.cx.update_window(any, |_, window, cx| cx.new(|cx| CaptureOverlay::new(window, cx))).unwrap();
    h.with(&cap, |c, window, cx| {
        c.set_text("Attention is the rarest form of generosity.", window, cx);
        c.submit(window, cx);
    });
    h.settle("kept", |cx| cap.read(cx).kept);
}

#[test]
fn dialogue_screen_start_and_stream() {
    let mut h = open(Screen::Dialogue { id: None });
    let dlg = h.active::<DialogueScreen>();
    h.render();
    h.with(&dlg, |d, window, cx| {
        d.set_draft("Is boredom a precondition for original thought?", window, cx);
        d.send(None, window, cx);
    });
    h.settle("dialogue started with a reply", |cx| {
        let d = dlg.read(cx);
        d.view.as_ref().is_some_and(|v| v.turns.len() >= 2) && !d.is_busy()
    });
}

#[test]
fn settings_models_recalibrate() {
    let mut h = open(Screen::Settings);
    let st = h.active::<SettingsScreen>();
    h.settle("models listed", |cx| !st.read(cx).models.is_empty() && st.read(cx).status.is_some());
    h.with(&st, |s, window, cx| s.recalibrate(window, cx));
    h.settle("calibrated", |cx| st.read(cx).calibration.is_some());
}

#[test]
fn essay_version_history_screen() {
    let mut h = open(Screen::Essay { doc: None });
    let essay = h.active::<EssayScreen>();
    h.settle("new essay created", |cx| essay.read(cx).doc.is_some());
    let doc = h.cx.update(|cx| essay.read(cx).doc.clone().unwrap());
    let ws = h.ws.clone();
    let any = h.any();
    h.cx.update_window(any, |_, window, cx| {
        ws.update(cx, |w, cx| w.open(Screen::History { doc: doc.id, title: doc.title.clone() }, window, cx))
    })
    .unwrap();
    let _ = h.active::<HistoryScreen>();
    h.render();
}

/// Waits for a FakeCore `Pending` on this thread (FakeCore resolves on its own thread).
fn futures_block<T>(p: impl std::future::Future<Output = Result<T, cb_api::CoreError>>) -> T {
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
