//! The web view of Windows (WebView2): a window of its own that lies on the stage of a page, in front of what Common
//! draws. It shows YouTube's player (`video/youtube.rs`) or something to read on the web (`web_page.rs`).
//!
//! Everything here is called from the page's own loop, and never while gpui is at work: a call to the web view may let
//! Windows deliver messages to Common's window, and gpui cannot take those while it is busy. For the same reason what the
//! web view reports is only written down, and the loop fetches it.

use std::path::PathBuf;
use std::sync::OnceLock;

use cb_ui_kit::{Screen, Workspace};
use gpui_kit::{App, Bounds, Pixels, Point, Window};

/// How far a menu may reach beside the place it was opened at, in pixels.
const MENU_REACH: f32 = 380.;

static FOLDER: OnceLock<PathBuf> = OnceLock::new();

/// Where the web view keeps what sites store: call once at the start. Without it that is thrown away with the other
/// temporary files.
pub fn keep_in(folder: PathBuf) {
    let _ = FOLDER.set(folder);
}

fn folder(what: &What) -> PathBuf {
    let all = FOLDER.get().cloned().unwrap_or_else(|| std::env::temp_dir().join("Common web view"));
    // Each has settings of its own, which the web view allows only in folders of their own.
    all.join(match what {
        What::Player => "youtube",
        What::Reading => "web",
    })
}

/// What a web view is there for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum What {
    /// Our own small page with YouTube's player in it. It can't be left.
    Player,
    /// A web page or a PDF. Its links lead on as long as they stay on the same site.
    Reading,
}

/// The page a web view is to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Page {
    pub what: What,
    /// Which page this is: another number is another page.
    pub attempt: u32,
    pub address: String,
    /// What the player's page is told, or what is to be done with a page to read.
    pub orders: Vec<String>,
}

/// Orders for a page to read.
pub(crate) const GO_BACK: &str = "back";

/// Why there is nothing in the web view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fault {
    /// The web view of Windows is not on this PC.
    NoWebView,
    /// It ended by itself, or could not be started.
    Stopped,
    /// The page did not come.
    Unreachable,
}

/// What happened in the web view.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Event {
    /// The player's page has told something.
    Message(String),
    /// Somebody clicked into it.
    Clicked,
    /// This address is to be opened in the browser: somebody clicked a link.
    Link(String),
    /// A page to read has this address now, and there is one to go back to.
    At { address: String, back: bool },
    /// The page to read is there.
    Came,
    /// Somebody pressed one of Common's shortcuts while the keyboard was in the page, or Tab at its end.
    Key(String),
    /// What the page has is a file to download, which is not done here.
    OnlyAFile,
    Failed(Fault),
}

/// Where the web view lies in the window, in the pixels of the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Stage {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// What the web view is to show.
#[derive(Clone, Debug)]
pub(crate) struct Show {
    page: Page,
    /// Common's window.
    parent: Option<isize>,
    /// Without one it is hidden, and goes on.
    stage: Option<Stage>,
    /// Where the window is on the screen.
    window_at: (i32, i32),
    /// Somebody came to the page with the keyboard, which goes into the web view then.
    by_keyboard: bool,
}

impl Show {
    /// `page` in `area` of this window, or hidden without one.
    pub fn new(page: Page, area: Option<Bounds<Pixels>>, window: &Window) -> Self {
        let scale = window.scale_factor();
        let at = on_screen(window.bounds(), scale);
        Show {
            page,
            parent: handle_of(window),
            stage: area.map(|area| on_screen(area, scale)),
            window_at: (at.left, at.top),
            by_keyboard: false,
        }
    }

    pub fn by_keyboard(self, by_keyboard: bool) -> Self {
        Show { by_keyboard, ..self }
    }
}

/// In the pixels of the screen, as Windows counts them.
fn on_screen(area: Bounds<Pixels>, scale: f32) -> Stage {
    let to = |n: Pixels| (f32::from(n) * scale).round() as i32;
    Stage { left: to(area.left()), top: to(area.top()), right: to(area.right()), bottom: to(area.bottom()) }
}

/// Whether Common shows something that belongs in front of the web view on `stage`. That is a window of its own and lies
/// over everything Common draws, so it has to go for as long. `under_menu` is what was said of a menu the last time.
pub(crate) fn is_covered(under_menu: &mut bool, stage: Bounds<Pixels>, window: &Window, cx: &App) -> bool {
    let menu = window.context_stack().iter().any(|c| c.contains("PopupMenu"));
    *under_menu = menu && (*under_menu || window.last_input_was_keyboard() || reaches(window.mouse_position(), stage));
    let Some(ws) = Workspace::global(cx) else { return *under_menu };
    let ws = ws.read(cx);
    // What is dragged is drawn at the pointer. The divider is not, and the web view follows it.
    let dragged = cx.has_active_drag() && !ws.divider_is_held();
    *under_menu || dragged || ws.has_overlay()
}

/// Whether a web view may lie in front of what Common draws now.
pub(crate) fn is_in_sight(cx: &App) -> bool {
    let Some(ws) = Workspace::global(cx) else { return false };
    let ws = ws.read(cx);
    let is_one = |screen: &Screen| matches!(screen, Screen::YouTube { .. } | Screen::Web { .. });
    ws.tabs.iter().any(|t| is_one(&t.screen) && ws.in_sight(t.id()))
}

/// Whether a menu that was opened at `pointer` may lie over the stage.
fn reaches(pointer: Point<Pixels>, stage: Bounds<Pixels>) -> bool {
    let reach = gpui_kit::px(MENU_REACH);
    (stage.left() - reach..stage.right() + reach).contains(&pointer.x)
}

/// An address that may be opened in the browser when a page asks for it.
fn is_web_address(address: &str) -> bool {
    let address = address.trim_start().to_ascii_lowercase();
    address.starts_with("https://") || address.starts_with("http://")
}

/// The site of an address that is safe on its way here: "ocw.mit.edu".
fn site(address: &str) -> Option<String> {
    let rest = address.get(..8).filter(|s| s.eq_ignore_ascii_case("https://")).map(|_| &address[8..])?;
    let host = rest.split(['/', '?', '#']).next()?.rsplit('@').next()?.split(':').next()?.to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    (!host.is_empty()).then(|| host.to_owned())
}

/// Whether a page to read that began at `home` may go on to `address`.
fn stays(home: &str, address: &str) -> bool {
    site(home).is_some_and(|home| site(address) == Some(home))
}

/// What gpui calls the key that was pressed with Ctrl or Alt, or an F key, if it is for Common: what is for the text of
/// a page, such as copying, stays with the page.
fn shortcut(key: u32, ctrl: bool, alt: bool, shift: bool) -> Option<String> {
    let name = match key {
        0x09 => "tab".to_owned(),
        0x20 => "space".to_owned(),
        0x25 if alt => "left".to_owned(),
        0x26 if alt => "up".to_owned(),
        0x27 if alt => "right".to_owned(),
        0x28 if alt => "down".to_owned(),
        0x30..=0x39 | 0x41..=0x5A => char::from_u32(key)?.to_ascii_lowercase().to_string(),
        // Windows closes the window then.
        0x73 if alt && !ctrl => return None,
        // F3 finds the next one in the page.
        0x70 | 0x71 | 0x73..=0x7B => format!("f{}", key - 0x6F),
        0xBC => ",".to_owned(),
        0xDC => "\\".to_owned(),
        _ => return None,
    };
    let of_the_page = ctrl && !alt && !shift && matches!(name.as_str(), "a" | "c" | "f" | "v" | "x" | "y" | "z" | "0");
    if of_the_page || !(ctrl || alt || key >= 0x70 && key <= 0x7B) {
        return None;
    }
    let held = [(ctrl, "ctrl-"), (alt, "alt-"), (shift, "shift-")];
    Some(held.into_iter().filter(|(is, _)| *is).map(|(_, name)| name).chain([name.as_str()]).collect())
}

/// The window's handle. The windows of the tests have none.
fn handle_of(window: &Window) -> Option<isize> {
    #[cfg(windows)]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        // gpui's own `window_handle` is another thing.
        match HasWindowHandle::window_handle(window).ok()?.as_raw() {
            RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
            _ => None,
        }
    }
    #[cfg(not(windows))]
    {
        let _ = window;
        None
    }
}

/// The web view, once there is something to show.
#[derive(Default)]
pub(crate) struct Web {
    #[cfg(windows)]
    host: Option<host::Host>,
}

#[cfg(windows)]
impl Web {
    /// What happened since the last time, and in which page: it may be the one before that which is wanted now.
    pub fn events(&mut self) -> (u32, Vec<Event>) {
        self.host.as_ref().map(host::Host::events).unwrap_or_default()
    }

    /// Makes it so, and without anything to show closes the web view.
    pub fn show(&mut self, show: Option<Show>) {
        let Some((show, parent)) = show.and_then(|show| show.parent.map(|parent| (show, parent))) else {
            self.host = None;
            return;
        };
        let host = match self.host.take_if(|h| h.shows(&show.page)) {
            Some(host) => host,
            None => {
                self.host = None;
                host::Host::open(parent, &show.page)
            }
        };
        self.host.insert(host).update(&show);
    }
}

#[cfg(not(windows))]
impl Web {
    pub fn events(&mut self) -> (u32, Vec<Event>) {
        (0, Vec::new())
    }

    pub fn show(&mut self, _: Option<Show>) {}
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod host {
    use std::cell::{Cell, RefCell};
    use std::rc::{Rc, Weak};

    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_COLOR, COREWEBVIEW2_KEY_EVENT_KIND, COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN,
        COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN, COREWEBVIEW2_MOVE_FOCUS_REASON,
        COREWEBVIEW2_MOVE_FOCUS_REASON_PREVIOUS, COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC,
        COREWEBVIEW2_PDF_TOOLBAR_ITEMS_FULL_SCREEN,
        COREWEBVIEW2_PDF_TOOLBAR_ITEMS_MORE_SETTINGS, COREWEBVIEW2_PDF_TOOLBAR_ITEMS_SAVE,
        COREWEBVIEW2_PDF_TOOLBAR_ITEMS_SAVE_AS, COREWEBVIEW2_PERMISSION_KIND, COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY,
        COREWEBVIEW2_PERMISSION_STATE_ALLOW, COREWEBVIEW2_PERMISSION_STATE_DENY, COREWEBVIEW2_PROCESS_FAILED_KIND,
        COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
        COREWEBVIEW2_PROCESS_FAILED_KIND_FRAME_RENDER_PROCESS_EXITED,
        COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED, COREWEBVIEW2_WEB_ERROR_STATUS,
        COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_ABORTED, COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED,
        COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
        CreateCoreWebView2EnvironmentWithOptions, ICoreWebView2, ICoreWebView2_4, ICoreWebView2Controller,
        ICoreWebView2Controller2, ICoreWebView2Controller4, ICoreWebView2Environment,
        ICoreWebView2EnvironmentOptions, ICoreWebView2Settings3, ICoreWebView2Settings4, ICoreWebView2Settings5,
        ICoreWebView2Settings6, ICoreWebView2Settings7, ICoreWebView2Settings8,
    };
    use webview2_com::{
        AcceleratorKeyPressedEventHandler, CoreWebView2EnvironmentOptions, CreateCoreWebView2ControllerCompletedHandler,
        CreateCoreWebView2EnvironmentCompletedHandler, DownloadStartingEventHandler, FocusChangedEventHandler,
        HistoryChangedEventHandler, MoveFocusRequestedEventHandler, NavigationCompletedEventHandler, NavigationStartingEventHandler,
        NewWindowRequestedEventHandler, PermissionRequestedEventHandler, ProcessFailedEventHandler,
        SourceChangedEventHandler, WebMessageReceivedEventHandler, WebResourceRequestedEventHandler, take_pwstr,
    };
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, HWND, LPARAM, POINT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::ScreenToClient;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, GetKeyState, SetFocus, VIRTUAL_KEY, VK_CONTROL, VK_F4, VK_LBUTTON, VK_MBUTTON, VK_MENU,
        VK_RBUTTON, VK_RMENU, VK_SHIFT,
    };
    use windows::Win32::UI::Shell::SHCreateMemStream;
    use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetForegroundWindow, PostMessageW, WM_CLOSE};
    use windows::core::{BOOL, HSTRING, Interface as _, PCWSTR, PWSTR, Result, w};

    use super::{Event, Fault, GO_BACK, Page, Show, Stage, What, folder, is_web_address, shortcut, stays};
    use crate::video::youtube::PAGE;

    const PLAYER: &[u8] = include_bytes!("video/youtube/player.html");

    /// The largest file to read that is kept for the next time, in bytes. MIT's book on mechanics has 80 MB.
    const LARGEST_KEPT: u64 = 100 * 1024 * 1024;

    /// What the web view reports to. It may still be on its way when nobody wants it any more.
    #[derive(Default)]
    struct Shared {
        events: RefCell<Vec<Event>>,
        controller: RefCell<Option<ICoreWebView2Controller>>,
        /// The keyboard went into the web view.
        has_keyboard: Cell<bool>,
        /// That was told as a click.
        told: Cell<bool>,
        /// Common is to have it back, wherever the pointer is.
        done_with_it: Cell<bool>,
    }

    impl Shared {
        fn tell(&self, event: Event) {
            self.events.borrow_mut().push(event);
        }

        fn controller(&self) -> Option<ICoreWebView2Controller> {
            self.controller.borrow().clone()
        }
    }

    pub(super) struct Host {
        shared: Rc<Shared>,
        parent: HWND,
        what: What,
        attempt: u32,
        stage: Cell<Option<Stage>>,
        window_at: Cell<(i32, i32)>,
        /// The keyboard was put into it, and stays until somebody leaves, wherever the pointer is.
        by_keyboard: Cell<bool>,
    }

    impl Drop for Host {
        fn drop(&mut self) {
            let controller = self.shared.controller.borrow_mut().take();
            // SAFETY: As in `give_back_the_keyboard`.
            if self.shared.has_keyboard.get() && unsafe { GetForegroundWindow() } == self.parent {
                unsafe { SetFocus(Some(self.parent)) }.ok();
            }
            if let Some(controller) = controller {
                // SAFETY: On the thread that made it. It is not used after this.
                unsafe { controller.Close() }.ok();
            }
        }
    }

    impl Host {
        pub(super) fn open(parent: isize, page: &Page) -> Host {
            let parent = HWND(parent as *mut _);
            let shared = Rc::new(Shared::default());
            if let Err(e) = begin(&shared, parent, page.what, page.address.clone()) {
                shared.tell(Event::Failed(fault(&e)));
            }
            let (what, attempt) = (page.what, page.attempt);
            let (stage, window_at, by_keyboard) = (Cell::new(None), Cell::default(), Cell::default());
            Host { shared, parent, what, attempt, stage, window_at, by_keyboard }
        }

        pub(super) fn shows(&self, page: &Page) -> bool {
            (self.what, self.attempt) == (page.what, page.attempt)
        }

        pub(super) fn events(&self) -> (u32, Vec<Event>) {
            self.give_back_the_keyboard();
            (self.attempt, self.shared.events.take())
        }

        /// A click takes the keyboard into the web view. Common's shortcuts and the essay need it, and the player's own
        /// menus stay open without it. Not before the button is let go, or a drag in the player would end. A page to read
        /// keeps it, to scroll and to look for a word, as long as the pointer is over it, or for good if somebody came with
        /// the keyboard.
        fn give_back_the_keyboard(&self) {
            // SAFETY: Both only ask.
            let held = |key: VIRTUAL_KEY| unsafe { GetAsyncKeyState(i32::from(key.0)) } < 0;
            let in_front = unsafe { GetForegroundWindow() } == self.parent;
            if !self.shared.has_keyboard.get() || !in_front || [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON].into_iter().any(held) {
                return;
            }
            let stays = self.by_keyboard.get() || self.pointer_is_over_it();
            if self.what == What::Reading && !self.shared.done_with_it.get() && stays {
                if !self.shared.told.replace(true) {
                    self.shared.tell(Event::Clicked);
                }
                return;
            }
            let told = self.shared.told.replace(false);
            self.shared.done_with_it.set(false);
            self.shared.has_keyboard.set(false);
            self.by_keyboard.set(false);
            // SAFETY: The parent is a window of this thread; one that is gone gives an error.
            unsafe { SetFocus(Some(self.parent)) }.ok();
            if !told && self.pointer_is_over_it() {
                self.shared.tell(Event::Clicked);
            }
        }

        fn pointer_is_over_it(&self) -> bool {
            let Some(stage) = self.stage.get() else { return false };
            let mut at = POINT::default();
            // SAFETY: Both write to `at` alone.
            let known = unsafe { GetCursorPos(&mut at).is_ok() && ScreenToClient(self.parent, &mut at).as_bool() };
            known && (stage.left..stage.right).contains(&at.x) && (stage.top..stage.bottom).contains(&at.y)
        }

        pub(super) fn update(&self, show: &Show) {
            let Some(controller) = self.shared.controller() else { return };
            // SAFETY: Calls on the thread that made the web view. If it has ended they fail, and `ProcessFailed` says so.
            unsafe {
                if show.stage != self.stage.get() {
                    if let Some(s) = show.stage {
                        controller.SetBounds(RECT { left: s.left, top: s.top, right: s.right, bottom: s.bottom }).ok();
                    }
                    if show.stage.is_some() != self.stage.get().is_some() {
                        controller.SetIsVisible(show.stage.is_some()).ok();
                    }
                    self.stage.set(show.stage);
                }
                if show.window_at != self.window_at.replace(show.window_at) {
                    controller.NotifyParentWindowPositionChanged().ok();
                }
                if show.by_keyboard && show.stage.is_some() && !self.by_keyboard.replace(true) {
                    self.shared.told.set(true);
                    self.shared.done_with_it.set(false);
                    if !self.shared.has_keyboard.get() {
                        controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC).ok();
                    }
                } else if !show.by_keyboard && self.by_keyboard.replace(false) {
                    self.shared.done_with_it.set(self.shared.has_keyboard.get());
                }
                if !show.page.orders.is_empty()
                    && let Ok(web) = controller.CoreWebView2()
                {
                    for order in &show.page.orders {
                        match self.what {
                            What::Player => web.PostWebMessageAsJson(&HSTRING::from(order)).ok(),
                            What::Reading if order == GO_BACK => web.GoBack().ok(),
                            What::Reading => None,
                        };
                    }
                }
            }
        }
    }

    fn fault(e: &windows::core::Error) -> Fault {
        if e.code() == ERROR_FILE_NOT_FOUND.to_hresult() { Fault::NoWebView } else { Fault::Stopped }
    }

    /// Asks Windows for a web view. It comes later; `Shared` has it then, or hears why not.
    fn begin(shared: &Rc<Shared>, parent: HWND, what: What, address: String) -> Result<()> {
        let folder = folder(&what);
        std::fs::create_dir_all(&folder).ok();
        let options = CoreWebView2EnvironmentOptions::default();
        let more = match what {
            // Playing begins with a click or a key in Common, which the web view does not see.
            What::Player => "--autoplay-policy=no-user-gesture-required".to_owned(),
            // It keeps no file that is larger than an eighth of this. The book of a course is one PDF for all its lessons,
            // and would be fetched whole for each of them.
            What::Reading => format!("--disk-cache-size={}", 8 * LARGEST_KEPT),
        };
        // SAFETY: Written before anybody else has the options.
        unsafe { options.set_additional_browser_arguments(more) };
        let options: ICoreWebView2EnvironmentOptions = options.into();
        let wanted = Rc::downgrade(shared);
        let made = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |result, environment| {
            let Some(shared) = wanted.upgrade() else { return Ok(()) };
            let asked = result.and_then(|()| {
                let environment = environment.ok_or_else(windows::core::Error::empty)?;
                ask_for_controller(&shared, &environment, parent, what, address)
            });
            if let Err(e) = asked {
                shared.tell(Event::Failed(fault(&e)));
            }
            Ok(())
        }));
        // SAFETY: The strings live until the call returns, which is as long as they are needed.
        unsafe {
            CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &HSTRING::from(folder.as_path()), &options, &made)
        }
    }

    fn ask_for_controller(
        shared: &Rc<Shared>,
        environment: &ICoreWebView2Environment,
        parent: HWND,
        what: What,
        address: String,
    ) -> Result<()> {
        let (wanted, env) = (Rc::downgrade(shared), environment.clone());
        let made = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |result, controller| {
            let Some(shared) = wanted.upgrade() else {
                // The tab was closed meanwhile.
                if let Some(controller) = controller {
                    // SAFETY: Nobody else has it.
                    unsafe { controller.Close() }.ok();
                }
                return Ok(());
            };
            let set_up = result.and_then(|()| {
                let controller = controller.ok_or_else(windows::core::Error::empty)?;
                // Before anything can fail, so that it is closed with the page.
                shared.controller.replace(Some(controller.clone()));
                // SAFETY: On the thread that made both.
                unsafe { set_up(&wanted, &env, &controller, what, &address) }
            });
            if let Err(e) = set_up {
                shared.tell(Event::Failed(fault(&e)));
            }
            Ok(())
        }));
        // SAFETY: On the thread of the window `parent`; one that is gone gives an error.
        unsafe { environment.CreateCoreWebView2Controller(parent, &made) }
    }

    /// # Safety
    /// On the thread that made the web view.
    unsafe fn set_up(
        shared: &Weak<Shared>,
        environment: &ICoreWebView2Environment,
        controller: &ICoreWebView2Controller,
        what: What,
        address: &str,
    ) -> Result<()> {
        // SAFETY: As for the caller.
        unsafe {
            controller.SetIsVisible(false)?;
            let web = controller.CoreWebView2()?;
            what_it_can(&web, controller, what)?;
            match what {
                What::Player => only_our_page(shared, environment, &web)?,
                What::Reading => pages_of_its_site(shared, controller, &web, address)?,
            }
            for_both(shared, controller, &web)?;
            web.Navigate(&HSTRING::from(address))
        }
    }

    /// The player's page comes from here and tells what it does.
    ///
    /// # Safety
    /// On the thread that made the web view.
    unsafe fn only_our_page(
        shared: &Weak<Shared>,
        environment: &ICoreWebView2Environment,
        web: &ICoreWebView2,
    ) -> Result<()> {
        // SAFETY: Calls on the web view's own thread, with strings that outlive them. The handlers come back on it too,
        // and keep only a weak hold of `Shared`, so nothing keeps itself alive.
        unsafe {
            let mut token = 0;

            // The page comes from here, not from the internet.
            let env = environment.clone();
            web.AddWebResourceRequestedFilter(&HSTRING::from(format!("{PAGE}*")), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?;
            web.add_WebResourceRequested(
                &WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else { return Ok(()) };
                    let page = SHCreateMemStream(Some(PLAYER));
                    let kind = w!("Content-Type: text/html; charset=utf-8");
                    args.SetResponse(&env.CreateWebResourceResponse(page.as_ref(), 200, w!("OK"), kind)?)
                })),
                &mut token,
            )?;
            let to = shared.clone();
            web.add_WebMessageReceived(
                &WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
                    let (Some(args), Some(shared)) = (args, to.upgrade()) else { return Ok(()) };
                    let (mut from, mut message) = (PWSTR::null(), PWSTR::null());
                    args.Source(&mut from)?;
                    if take_pwstr(from).starts_with(PAGE) {
                        args.WebMessageAsJson(&mut message)?;
                        shared.tell(Event::Message(take_pwstr(message)));
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            // Its links open in the browser. A page of its own accord gets nothing.
            let to = shared.clone();
            web.add_NewWindowRequested(
                &NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
                    let (Some(args), Some(shared)) = (args, to.upgrade()) else { return Ok(()) };
                    args.SetHandled(true)?;
                    let (mut address, mut by_person) = (PWSTR::null(), BOOL::default());
                    args.Uri(&mut address)?;
                    let address = take_pwstr(address);
                    args.IsUserInitiated(&mut by_person)?;
                    if by_person.as_bool() && is_web_address(&address) {
                        shared.tell(Event::Link(address));
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            web.add_NavigationStarting(
                &NavigationStartingEventHandler::create(Box::new(|_, args| {
                    let Some(args) = args else { return Ok(()) };
                    let mut address = PWSTR::null();
                    args.Uri(&mut address)?;
                    args.SetCancel(!take_pwstr(address).starts_with(PAGE))
                })),
                &mut token,
            )
        }
    }

    /// A page to read goes on to others of its own site. What leads elsewhere, somebody else's page or a window of its
    /// own, opens in the browser.
    ///
    /// # Safety
    /// On the thread that made the web view.
    unsafe fn pages_of_its_site(
        shared: &Weak<Shared>,
        controller: &ICoreWebView2Controller,
        web: &ICoreWebView2,
        address: &str,
    ) -> Result<()> {
        // SAFETY: As in `only_our_page`.
        unsafe {
            let mut token = 0;
            // The site it is on, and whether we go on to the next page ourselves because somebody clicked.
            let home = Rc::new(RefCell::new(address.to_owned()));
            let asked = Rc::new(Cell::new(false));
            let (to, site_of, by_us) = (shared.clone(), home.clone(), asked.clone());
            web.add_NewWindowRequested(
                &NewWindowRequestedEventHandler::create(Box::new(move |web, args| {
                    let (Some(web), Some(args), Some(shared)) = (web, args, to.upgrade()) else { return Ok(()) };
                    args.SetHandled(true)?;
                    let (mut address, mut by_person) = (PWSTR::null(), BOOL::default());
                    args.Uri(&mut address)?;
                    let address = take_pwstr(address);
                    args.IsUserInitiated(&mut by_person)?;
                    if !by_person.as_bool() {
                        return Ok(());
                    }
                    if stays(&site_of.borrow(), &address) {
                        by_us.set(true);
                        web.Navigate(&HSTRING::from(address))?;
                    } else if is_web_address(&address) {
                        shared.tell(Event::Link(address));
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            let to = shared.clone();
            let (first, by_person) = (Cell::new(None), Cell::new(false));
            web.add_NavigationStarting(
                &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                    let (Some(args), Some(shared)) = (args, to.upgrade()) else { return Ok(()) };
                    let (mut address, mut clicked, mut led) = (PWSTR::null(), BOOL::default(), BOOL::default());
                    args.Uri(&mut address)?;
                    let address = take_pwstr(address);
                    args.IsRedirected(&mut led)?;
                    // Where it is led on it is still the same one.
                    let mut id = 0;
                    args.NavigationId(&mut id)?;
                    let is_first = first.get().is_none_or(|first| first == id);
                    first.set(first.get().or(Some(id)));
                    if !led.as_bool() {
                        args.IsUserInitiated(&mut clicked)?;
                        // Taken in any case, or it would count for a later one that nobody asked for.
                        by_person.set(asked.take() || clicked.as_bool());
                    }
                    // The site itself may have moved. Never to a page that others could change on its way.
                    if is_first && led.as_bool() && super::site(&address).is_some() {
                        home.replace(address);
                        return Ok(());
                    }
                    if stays(&home.borrow(), &address) {
                        return Ok(());
                    }
                    args.SetCancel(true)?;
                    if is_first {
                        shared.tell(Event::Failed(Fault::Unreachable));
                    } else if by_person.get() && is_web_address(&address) {
                        shared.tell(Event::Link(address));
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            let to = shared.clone();
            web.add_NavigationCompleted(
                &NavigationCompletedEventHandler::create(Box::new(move |_, args| {
                    let (Some(args), Some(shared)) = (args, to.upgrade()) else { return Ok(()) };
                    let (mut came, mut why) = (BOOL::default(), COREWEBVIEW2_WEB_ERROR_STATUS::default());
                    args.IsSuccess(&mut came)?;
                    args.WebErrorStatus(&mut why)?;
                    // Not one we stopped ourselves, nor a page of the site that says what is wrong.
                    let ours = [
                        COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED,
                        COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_ABORTED,
                        COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN,
                    ];
                    if came.as_bool() {
                        shared.tell(Event::Came);
                    } else if !ours.contains(&why) {
                        shared.tell(Event::Failed(Fault::Unreachable));
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            let to = shared.clone();
            web.add_SourceChanged(
                &SourceChangedEventHandler::create(Box::new(move |web, args| {
                    tell_where(&to, web.as_ref())?;
                    let (Some(args), Some(shared)) = (args, to.upgrade()) else { return Ok(()) };
                    // Another place in the page that is there already: nothing more is said of its coming.
                    let mut is_new = BOOL::default();
                    args.IsNewDocument(&mut is_new)?;
                    if !is_new.as_bool() {
                        shared.tell(Event::Came);
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            let to = shared.clone();
            web.add_HistoryChanged(
                &HistoryChangedEventHandler::create(Box::new(move |web, _| tell_where(&to, web.as_ref()))),
                &mut token,
            )?;
            // Tab leads out of the page at its end.
            let to = shared.clone();
            controller.add_MoveFocusRequested(
                &MoveFocusRequestedEventHandler::create(Box::new(move |_, args| {
                    let (Some(args), Some(shared)) = (args, to.upgrade()) else { return Ok(()) };
                    let mut why = COREWEBVIEW2_MOVE_FOCUS_REASON::default();
                    args.Reason(&mut why)?;
                    args.SetHandled(true)?;
                    shared.done_with_it.set(true);
                    let back = why == COREWEBVIEW2_MOVE_FOCUS_REASON_PREVIOUS;
                    shared.tell(Event::Key(if back { "shift-tab" } else { "tab" }.to_owned()));
                    Ok(())
                })),
                &mut token,
            )?;
            // While the keyboard is in the page Common would not hear of its own shortcuts.
            let to = shared.clone();
            let mut parent = HWND::default();
            controller.ParentWindow(&mut parent)?;
            controller.add_AcceleratorKeyPressed(
                &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
                    let (Some(args), Some(shared)) = (args, to.upgrade()) else { return Ok(()) };
                    let (mut kind, mut key) = (COREWEBVIEW2_KEY_EVENT_KIND::default(), 0);
                    args.KeyEventKind(&mut kind)?;
                    args.VirtualKey(&mut key)?;
                    let down = [COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN, COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN];
                    let held = |key: VIRTUAL_KEY| GetKeyState(i32::from(key.0)) < 0;
                    let (ctrl, alt) = (held(VK_CONTROL), held(VK_MENU));
                    // The right Alt of many keyboards writes characters, and Windows calls it Ctrl and Alt.
                    if !down.contains(&kind) || ctrl && held(VK_RMENU) {
                        return Ok(());
                    }
                    if key == u32::from(VK_F4.0) && alt && !ctrl {
                        args.SetHandled(true)?;
                        return PostMessageW(Some(parent), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                    if let Some(key) = shortcut(key, ctrl, alt, held(VK_SHIFT)) {
                        args.SetHandled(true)?;
                        shared.done_with_it.set(true);
                        shared.tell(Event::Key(key));
                    }
                    Ok(())
                })),
                &mut token,
            )
        }
    }

    fn tell_where(to: &Weak<Shared>, web: Option<&ICoreWebView2>) -> Result<()> {
        let (Some(web), Some(shared)) = (web, to.upgrade()) else { return Ok(()) };
        let (mut address, mut back) = (PWSTR::null(), BOOL::default());
        // SAFETY: On the web view's own thread, from its own event.
        unsafe {
            web.Source(&mut address)?;
            web.CanGoBack(&mut back)?;
        }
        shared.tell(Event::At { address: take_pwstr(address), back: back.as_bool() });
        Ok(())
    }

    /// What no page may do, whatever it is for, and when the web view ends or takes the keyboard.
    ///
    /// # Safety
    /// On the thread that made the web view.
    unsafe fn for_both(shared: &Weak<Shared>, controller: &ICoreWebView2Controller, web: &ICoreWebView2) -> Result<()> {
        // SAFETY: As in `only_our_page`.
        unsafe {
            let mut token = 0;
            web.add_PermissionRequested(
                &PermissionRequestedEventHandler::create(Box::new(|_, args| {
                    let Some(args) = args else { return Ok(()) };
                    let mut kind = COREWEBVIEW2_PERMISSION_KIND::default();
                    args.PermissionKind(&mut kind)?;
                    args.SetState(match kind {
                        COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY => COREWEBVIEW2_PERMISSION_STATE_ALLOW,
                        _ => COREWEBVIEW2_PERMISSION_STATE_DENY,
                    })
                })),
                &mut token,
            )?;
            if let Ok(web) = web.cast::<ICoreWebView2_4>() {
                let to = shared.clone();
                let refuse = DownloadStartingEventHandler::create(Box::new(move |_, args| {
                    if let Some(shared) = to.upgrade() {
                        shared.tell(Event::OnlyAFile);
                    }
                    args.map_or(Ok(()), |args| args.SetCancel(true))
                }));
                web.add_DownloadStarting(&refuse, &mut token)?;
            }
            let to = shared.clone();
            web.add_ProcessFailed(
                &ProcessFailedEventHandler::create(Box::new(move |_, args| {
                    let (Some(args), Some(shared)) = (args, to.upgrade()) else { return Ok(()) };
                    let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                    args.ProcessFailedKind(&mut kind)?;
                    // The others start again by themselves.
                    if matches!(
                        kind,
                        COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED
                            | COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED
                            | COREWEBVIEW2_PROCESS_FAILED_KIND_FRAME_RENDER_PROCESS_EXITED
                    ) {
                        shared.tell(Event::Failed(Fault::Stopped));
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            let to = shared.clone();
            controller.add_GotFocus(
                &FocusChangedEventHandler::create(Box::new(move |_, _| {
                    if let Some(shared) = to.upgrade() {
                        shared.has_keyboard.set(true);
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            // Taken by another page or another program: there is nothing to give back.
            let to = shared.clone();
            controller.add_LostFocus(
                &FocusChangedEventHandler::create(Box::new(move |_, _| {
                    if let Some(shared) = to.upgrade() {
                        shared.has_keyboard.set(false);
                        shared.told.set(false);
                        shared.done_with_it.set(false);
                    }
                    Ok(())
                })),
                &mut token,
            )
        }
    }

    /// Turns off what a browser has and is not needed here. An older web view does not know all of it.
    ///
    /// # Safety
    /// On the thread that made the web view.
    unsafe fn what_it_can(web: &ICoreWebView2, controller: &ICoreWebView2Controller, what: What) -> Result<()> {
        let reading = what == What::Reading;
        // SAFETY: As for the caller; they take plain values.
        unsafe {
            let settings = web.Settings()?;
            // Its menu copies, and its small line says where a link leads.
            settings.SetAreDefaultContextMenusEnabled(reading)?;
            settings.SetIsStatusBarEnabled(reading)?;
            settings.SetIsZoomControlEnabled(reading)?;
            settings.SetIsWebMessageEnabled(!reading)?;
            settings.SetIsBuiltInErrorPageEnabled(!reading)?;
            settings.SetAreDevToolsEnabled(false)?;
            settings.SetAreDefaultScriptDialogsEnabled(false)?;
            settings.SetAreHostObjectsAllowed(false)?;
            if let Ok(settings) = settings.cast::<ICoreWebView2Settings3>() {
                // To look for a word, and to make the page larger.
                settings.SetAreBrowserAcceleratorKeysEnabled(reading).ok();
            }
            if let Ok(settings) = settings.cast::<ICoreWebView2Settings4>() {
                settings.SetIsGeneralAutofillEnabled(false).ok();
                settings.SetIsPasswordAutosaveEnabled(false).ok();
            }
            if let Ok(settings) = settings.cast::<ICoreWebView2Settings5>() {
                settings.SetIsPinchZoomEnabled(reading).ok();
            }
            if let Ok(settings) = settings.cast::<ICoreWebView2Settings6>() {
                settings.SetIsSwipeNavigationEnabled(false).ok();
            }
            if let Ok(settings) = settings.cast::<ICoreWebView2Settings7>() {
                let not_here = COREWEBVIEW2_PDF_TOOLBAR_ITEMS_SAVE
                    | COREWEBVIEW2_PDF_TOOLBAR_ITEMS_SAVE_AS
                    | COREWEBVIEW2_PDF_TOOLBAR_ITEMS_FULL_SCREEN
                    | COREWEBVIEW2_PDF_TOOLBAR_ITEMS_MORE_SETTINGS;
                settings.SetHiddenPdfToolbarItems(not_here).ok();
            }
            // It would tell Microsoft which addresses are opened. For the player there is only our page, which cannot be
            // left, and nothing can be downloaded.
            if let Ok(settings) = settings.cast::<ICoreWebView2Settings8>() {
                settings.SetIsReputationCheckingRequired(reading).ok();
            }
            if let Ok(controller) = controller.cast::<ICoreWebView2Controller2>() {
                let ground = if reading { 255 } else { 0 };
                controller.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR { A: 255, R: ground, G: ground, B: ground }).ok();
            }
            // Files that are dropped on it are for Common.
            if let Ok(controller) = controller.cast::<ICoreWebView2Controller4>() {
                controller.SetAllowExternalDrop(false).ok();
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_addresses_are_opened_in_the_browser() {
        assert!(is_web_address("https://www.youtube.com/watch?v=aqz-KE-bpKQ"));
        assert!(is_web_address("HTTP://example.org"));
        for no in ["", "file:///C:/Windows/System32/calc.exe", "javascript:alert(1)", "ms-settings:", "C:\\a.exe", "about:blank"] {
            assert!(!is_web_address(no), "{no}");
        }
    }

    #[test]
    fn a_page_goes_on_only_within_its_site() {
        let home = "https://openstax.org/books/precalculus-2e/pages/1-introduction";
        for address in ["https://openstax.org/", "https://www.openstax.org/a?b=c", "HTTPS://OpenStax.org:443/x#y"] {
            assert!(stays(home, address), "{address}");
        }
        for address in [
            "http://openstax.org/",
            "https://openstax.org.example.com/",
            "https://openstax.org@example.com/",
            "https://example.com/?u=https://openstax.org/",
            "https://notopenstax.org/",
            "file:///c:/openstax.org",
            "javascript:alert(1)",
            "https://",
            "",
        ] {
            assert!(!stays(home, address), "{address}");
        }
        assert!(!stays("", "") && !stays("https://", "https://"));
    }

    #[test]
    fn only_the_shortcuts_of_common_leave_the_page() {
        let (ctrl, alt, shift) = (true, true, true);
        assert_eq!(shortcut(0x57, ctrl, false, false).as_deref(), Some("ctrl-w"));
        assert_eq!(shortcut(0x09, ctrl, false, shift).as_deref(), Some("ctrl-shift-tab"));
        assert_eq!(shortcut(0x27, ctrl, alt, false).as_deref(), Some("ctrl-alt-right"));
        assert_eq!(shortcut(0x75, false, false, false).as_deref(), Some("f6"));
        // To copy, to mark everything, to scroll, to write in a field of the page.
        for (key, held) in [(0x43, ctrl), (0x46, ctrl), (0x72, false), (0x41, ctrl), (0x28, false), (0x28, ctrl), (0x41, false), (0x09, false)] {
            assert_eq!(shortcut(key, held, false, false), None, "{key:x}");
        }
        assert_eq!(shortcut(0x73, false, alt, false), None, "Alt+F4 closes the window");
    }

    #[test]
    fn every_shortcut_of_the_window_leaves_the_page() {
        use gpui_kit::OperatingSystem::Windows;
        let is = [false, true];
        let all: Vec<String> = (0..=0xFF)
            .flat_map(|key| is.map(|ctrl| is.map(|alt| is.map(|shift| shortcut(key, ctrl, alt, shift)))))
            .flatten()
            .flatten()
            .flatten()
            .collect();
        let mut seen = 0;
        for binding in cb_ui_kit::workspace::keymap() {
            let [key] = binding.keystrokes() else { continue };
            let held = key.modifiers();
            if held.control || held.alt {
                seen += 1;
                let key = key.unparse(Windows);
                assert!(all.contains(&key), "{key}");
            }
        }
        assert!(seen > 10, "{seen}");
    }
}
