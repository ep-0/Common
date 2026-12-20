//! Writing down a thought from any program: a shortcut registered with Windows, and the small window it opens over
//! whatever is in front, with what is selected there (`selection`). Closing the window gives the keyboard back to the
//! program the person was in, and the main window stays where it is.

use std::rc::Rc;
use std::sync::mpsc;

use cb_types::settings::CaptureSettings;
use cb_types::{CoreEvent, Shortcut};
use cb_ui_kit::theme::px;
use cb_ui_screens::anywhere::{CaptureWindow, ShortcutState, WINDOW_SIZE, open_over_the_page, set_shortcut_state};
use futures::StreamExt as _;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Bounds, Context, DisplayId, Entity, Global, Subscription, WeakEntity, Window,
    WindowBounds, WindowKind, WindowOptions, point, size,
};
use windows_sys::Win32::Foundation::{ERROR_HOTKEY_ALREADY_REGISTERED, GetLastError, HWND};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute};
use windows_sys::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
use windows_sys::Win32::System::Threading::{GetCurrentProcessId, GetCurrentThreadId};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetActiveWindow, INPUT, INPUT_MOUSE, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey, SendInput,
    UnregisterHotKey,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DispatchMessageW, GetForegroundWindow, GetMessageW, GetWindowThreadProcessId, IsIconic, IsWindow, MSG,
    PM_NOREMOVE, PeekMessageW, PostThreadMessageW, SetForegroundWindow, WM_APP, WM_HOTKEY, WS_EX_TOOLWINDOW, WS_POPUP,
};

use crate::selection;

/// A window of any program, as a number that can go from thread to thread.
type Front = isize;

enum News {
    /// The shortcut was pressed while this window was in front, and this part of it had the keyboard.
    Pressed(Front, Front),
    State(ShortcutState),
}

/// The thread that Windows tells about the shortcut. It ends with the process.
struct Keys {
    orders: mpsc::Sender<Option<Shortcut>>,
    /// `None` if the thread could not start.
    thread: Option<u32>,
}

impl Keys {
    fn start(news: UnboundedSender<News>) -> Self {
        let (orders, todo) = mpsc::channel();
        let (ready, started) = mpsc::channel();
        let thread = std::thread::Builder::new().name("shortcut".into()).spawn(move || listen(&ready, &todo, &news));
        if let Err(e) = &thread {
            tracing::warn!(%e, "no thread for the shortcut; it will not work");
        }
        Keys { orders, thread: thread.ok().and_then(|_| started.recv().ok()) }
    }

    /// Listens for this one from now on, or for none.
    #[allow(unsafe_code)]
    fn set(&self, shortcut: Option<Shortcut>) {
        let Some(thread) = self.thread else { return };
        if self.orders.send(shortcut).is_ok() {
            // SAFETY: takes numbers only; a thread that has ended makes it fail.
            unsafe { PostThreadMessageW(thread, WM_APP, 0, 0) };
        }
    }
}

#[allow(unsafe_code)]
fn listen(ready: &mpsc::Sender<u32>, todo: &mpsc::Receiver<Option<Shortcut>>, news: &UnboundedSender<News>) {
    const ID: i32 = 1;
    // SAFETY: `MSG` is plain data, and all zeros is a valid one.
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    // SAFETY: `msg` outlives the call, which makes the queue that `set` posts to.
    let thread = unsafe {
        PeekMessageW(&mut msg, std::ptr::null_mut(), WM_APP, WM_APP, PM_NOREMOVE);
        GetCurrentThreadId()
    };
    if ready.send(thread).is_err() {
        return;
    }
    let stand_in = stand_in();
    // SAFETY: `msg` outlives the call.
    while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
        match msg.message {
            WM_HOTKEY => {
                // A game or a film fills the screen.
                if cb_core::pc_state().full_screen {
                    continue;
                }
                // SAFETY: takes nothing; null when no window is in front.
                let front = unsafe { GetForegroundWindow() } as Front;
                // Windows lets the program that got the shortcut come to the front, but only until the next key or
                // click goes to another one, and letting go of Ctrl is enough for that. So this takes the front at once
                // and keeps it for the box, which needs a moment to open.
                let mut focus = 0;
                if !is_ours(front) || is_minimized(front) {
                    // Known only as long as that window is in front.
                    focus = selection::focus_of(front);
                    take_the_front(stand_in);
                }
                if news.unbounded_send(News::Pressed(front, focus)).is_err() {
                    return;
                }
            }
            WM_APP => {
                while let Ok(shortcut) = todo.try_recv() {
                    // SAFETY: takes numbers only; fails if there is none.
                    unsafe { UnregisterHotKey(std::ptr::null_mut(), ID) };
                    let state = shortcut.map_or(ShortcutState::Quiet, |s| register(s, ID));
                    if news.unbounded_send(News::State(state)).is_err() {
                        return;
                    }
                }
            }
            // SAFETY: `msg` came from `GetMessageW`.
            _ => _ = unsafe { DispatchMessageW(&msg) },
        }
    }
}

/// A window nobody sees, for being in front until the box is there. Null if there can be none.
#[allow(unsafe_code)]
fn stand_in() -> HWND {
    let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
    let none = std::ptr::null_mut();
    // SAFETY: the class is one of Windows' own and its name outlives the call; everything else may be null.
    unsafe {
        CreateWindowExW(WS_EX_TOOLWINDOW, class.as_ptr(), std::ptr::null(), WS_POPUP, 0, 0, 0, 0, none, none, none, std::ptr::null())
    }
}

/// Brings a window of this thread to the front, so that the next key goes to it.
#[allow(unsafe_code)]
fn take_the_front(window: HWND) {
    // SAFETY: a window of this thread, or null, which makes it fail.
    if unsafe { SetForegroundWindow(window) } != 0 {
        return;
    }
    // Windows refuses when a key or a click got to the other program first. The program with the last input may always
    // come to the front, so this makes one: a mouse movement of no distance, which no program notices.
    let nothing = INPUT { r#type: INPUT_MOUSE, ..INPUT::default() };
    // SAFETY: one `INPUT` that outlives the call, with its own size.
    let sent = unsafe { SendInput(1, &nothing, size_of::<INPUT>() as i32) } == 1;
    // SAFETY: as above.
    let in_front = unsafe { SetForegroundWindow(window) } != 0;
    tracing::info!(sent, in_front, "Windows did not let the capture box to the front at first");
}

#[allow(unsafe_code)]
fn register(s: Shortcut, id: i32) -> ShortcutState {
    let held = [(s.ctrl, MOD_CONTROL), (s.alt, MOD_ALT), (s.shift, MOD_SHIFT), (s.win, MOD_WIN)];
    let held = held.into_iter().filter(|(on, _)| *on).fold(MOD_NOREPEAT, |all, (_, one)| all | one);
    // SAFETY: takes numbers only; without a window the messages go to this thread.
    let (ok, error) = unsafe { (RegisterHotKey(std::ptr::null_mut(), id, held, s.virtual_key()) != 0, GetLastError()) };
    if ok {
        return ShortcutState::Works;
    }
    tracing::warn!(shortcut = %s, error, taken = error == ERROR_HOTKEY_ALREADY_REGISTERED, "the shortcut is not available");
    ShortcutState::Taken
}

/// The shortcut and the window it opens.
pub struct Anywhere {
    keys: Keys,
    /// The main window.
    main: AnyWindowHandle,
    wanted: CaptureSettings,
    window: Option<AnyWindowHandle>,
    /// What is in that window.
    content: Option<WeakEntity<CaptureWindow>>,
    opening: bool,
    /// The window that gets the keyboard back.
    back: Front,
    closed: bool,
    _sub: Subscription,
}

struct Shared(Entity<Anywhere>);

impl Global for Shared {}

/// Registers the shortcut of the settings and follows every change of it.
pub fn start(main: AnyWindowHandle, wanted: CaptureSettings, cx: &mut App) {
    let (send, mut news) = unbounded();
    let me = cx.new(|cx: &mut Context<Anywhere>| {
        let sub = cb_ui_kit::events::subscribe(cx, |this: &mut Anywhere, ev, _| {
            if let CoreEvent::SettingsChanged(s) = ev
                && s.capture != this.wanted
                && !this.closed
            {
                let before = std::mem::replace(&mut this.wanted, s.capture.clone());
                if before.global_hotkey != this.wanted.global_hotkey {
                    this.register();
                }
            }
        });
        cx.spawn(async move |this, cx| {
            while let Some(news) = news.next().await {
                let heard = this.update(cx, |this: &mut Anywhere, cx| match news {
                    News::Pressed(front, focus) => this.pressed(front, focus, cx),
                    News::State(state) => set_shortcut_state(state, cx),
                });
                if heard.is_err() {
                    return;
                }
            }
        })
        .detach();
        let keys = Keys::start(send);
        Anywhere { keys, main, wanted, window: None, content: None, opening: false, back: 0, closed: false, _sub: sub }
    });
    me.read(cx).register();
    cx.set_global(Shared(me));
}

/// The app is closing: the shortcut does nothing any more, and the box goes away. What is typed in it stays.
pub fn stop(cx: &mut App) {
    let Some(me) = cx.try_global::<Shared>().map(|g| g.0.clone()) else { return };
    let window = me.update(cx, |this, _| {
        this.closed = true;
        this.keys.set(None);
        this.window.take()
    });
    if let Some(window) = window {
        window.update(cx, |_, window, _| window.remove_window()).ok();
    }
}

impl Anywhere {
    fn register(&self) {
        self.keys.set(self.wanted.global_hotkey.as_deref().and_then(Shortcut::parse));
    }

    /// Brings what is selected in `front` into the box, as soon as the answer is there.
    fn bring_selection(&self, front: Front, focus: Front, cx: &mut Context<Self>) {
        if !self.wanted.bring_selection || is_ours(front) {
            return;
        }
        let asked = selection::ask(front, focus);
        cx.spawn(async move |this, cx| {
            let Ok(selected) = asked.await else { return };
            // The box may still be opening.
            for _ in 0..20 {
                let Ok(waiting) = this.read_with(cx, |this, _| this.opening) else { return };
                if !waiting {
                    break;
                }
                cx.background_executor().timer(std::time::Duration::from_millis(50)).await;
            }
            this.update(cx, |this, cx| {
                // They may have gone on to another program, and pressed the shortcut there.
                let content = this.content.as_ref().and_then(WeakEntity::upgrade).filter(|_| this.back == front);
                if let (Some(window), Some(content)) = (this.window, content) {
                    window.update(cx, |_, window, cx| content.update(cx, |c, cx| c.bring_in(&selected, window, cx))).ok();
                }
            })
            .ok();
        })
        .detach();
    }

    fn pressed(&mut self, front: Front, focus: Front, cx: &mut Context<Self>) {
        if self.closed || self.opening {
            return;
        }
        if let Some(open) = self.window {
            let shown = open.update(cx, |_, window, _| {
                let in_front = window.is_window_active();
                if !in_front {
                    window.activate_window();
                }
                in_front
            });
            match shown {
                Ok(in_front) => {
                    if !in_front {
                        self.back = front;
                        self.bring_selection(front, focus, cx);
                    }
                    return;
                }
                Err(_) => self.window = None,
            }
        }
        if is_ours(front) && !is_minimized(front) {
            self.main.update(cx, |_, window, cx| open_over_the_page(window, cx)).ok();
            return;
        }
        self.back = front;
        self.opening = true;
        if !is_minimized(front) {
            self.bring_selection(front, focus, cx);
        }
        let opened = open(front, cx);
        cx.spawn(async move |this, cx| {
            let opened = opened.await;
            this.update(cx, |this, cx| {
                this.opening = false;
                match opened {
                    Ok((window, _)) if this.closed => {
                        window.update(cx, |_, window, _| window.remove_window()).ok();
                    }
                    Ok((window, content)) => {
                        this.window = Some(window);
                        this.content = Some(content.downgrade());
                        window.update(cx, |_, window, _| window.activate_window()).ok();
                    }
                    Err(e) => {
                        tracing::warn!(%e, "the capture window could not open");
                        bring_back(this.back);
                    }
                }
            })
            .ok();
        })
        .detach();
    }
}

/// Opens the capture window in the upper part of the screen that `front` is on.
fn open(front: Front, cx: &mut App) -> gpui_kit::Task<gpui_kit::Result<(AnyWindowHandle, Entity<CaptureWindow>)>> {
    let size = size(px(WINDOW_SIZE.0), px(WINDOW_SIZE.1));
    let display = DisplayId::new(monitor_of(front));
    let bounds = match cx.find_display(display).map(|d| d.visible_bounds()) {
        Some(area) => {
            let at = point(area.left() + (area.size.width - size.width) / 2., area.top() + area.size.height / 4.);
            Bounds::new(at, size)
        }
        None => Bounds::centered(None, size, cx),
    };
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        display_id: Some(display),
        titlebar: None,
        kind: WindowKind::PopUp,
        is_resizable: false,
        is_minimizable: false,
        ..WindowOptions::default()
    };
    gpui_kit::open_window(options, cx, |window, cx| {
        window.set_window_title(cb_types::APP_NAME);
        window.defer(cx, |_, _| round_corners());
        window.on_window_should_close(cx, |window, cx| {
            give_back(window, cx);
            true
        });
        let close: Rc<dyn Fn(&mut Window, &mut App)> = Rc::new(|window, cx| {
            give_back(window, cx);
            window.remove_window();
        });
        cx.new(|cx| CaptureWindow::new(close, window, cx))
    })
}

/// Gives the keyboard to this window.
#[allow(unsafe_code)]
fn bring_back(back: Front) {
    // SAFETY: takes a handle that may be stale, which makes the calls fail.
    unsafe {
        if IsWindow(back as HWND) != 0 {
            SetForegroundWindow(back as HWND);
        }
    }
}

/// The keyboard goes back to the program the person was in, unless they went to another one meanwhile. While the
/// window is still there: once it is gone, Windows brings the main window to the front.
fn give_back(window: &Window, cx: &mut App) {
    let Some(me) = cx.try_global::<Shared>().map(|g| g.0.clone()) else { return };
    let (back, wanted) = me.update(cx, |this, _| {
        this.window = None;
        (this.back, this.wanted.restore_focus)
    });
    if wanted && window.is_window_active() {
        bring_back(back);
    }
}

#[allow(unsafe_code)]
fn is_ours(front: Front) -> bool {
    let mut process = 0;
    // SAFETY: `process` outlives the call; a handle that is stale or null leaves it 0.
    unsafe { GetWindowThreadProcessId(front as HWND, &mut process) };
    // SAFETY: takes nothing and cannot fail.
    process == unsafe { GetCurrentProcessId() }
}

/// With no other window open, a window that was just minimized still counts as the one in front.
#[allow(unsafe_code)]
fn is_minimized(front: Front) -> bool {
    // SAFETY: a handle that is stale or null is not minimized.
    unsafe { IsIconic(front as HWND) != 0 }
}

#[allow(unsafe_code)]
fn monitor_of(front: Front) -> u64 {
    // SAFETY: a handle that is stale or null gives the nearest screen.
    (unsafe { MonitorFromWindow(front as HWND, MONITOR_DEFAULTTONEAREST) }) as u64
}

/// As Windows 11 does for a window with a title bar. Earlier versions refuse, and the corners stay square.
#[allow(unsafe_code)]
fn round_corners() {
    let round = DWMWCP_ROUND;
    // SAFETY: `round` outlives the call and the size is its own; the window is this thread's active one, which has
    // just opened.
    unsafe {
        let hwnd = GetActiveWindow();
        if !hwnd.is_null() {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                std::ptr::from_ref(&round).cast(),
                size_of_val(&round) as u32,
            );
        }
    }
}
