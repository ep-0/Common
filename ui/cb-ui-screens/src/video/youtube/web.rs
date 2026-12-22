//! The web view of Windows (WebView2) with YouTube's player in it: a window of its own that lies on the stage of the
//! video page, in front of what Common draws.
//!
//! Everything here is called from the page's own loop, and never while gpui is at work: a call to the web view may let
//! Windows deliver messages to Common's window, and gpui cannot take those while it is busy. For the same reason what the
//! web view reports is only written down, and the loop fetches it.

use super::{Page, Trouble};

/// What happened in the web view.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::video) enum Event {
    /// The page has told something.
    Message(String),
    /// Somebody clicked into the player. The keyboard is Common's again.
    Clicked,
    /// The player wants this address opened: somebody clicked a link in it.
    Link(String),
    Failed(Trouble),
}

/// Where the player lies in the window, in the pixels of the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::video) struct Stage {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Stage {
    pub fn corner(self) -> (i32, i32) {
        (self.left, self.top)
    }
}

/// What the web view is to show.
#[derive(Clone, Debug)]
pub(in crate::video) struct Show {
    pub page: Page,
    /// Common's window.
    pub parent: Option<isize>,
    /// Without one the player is hidden, and goes on.
    pub stage: Option<Stage>,
    /// Where the window is on the screen.
    pub window_at: (i32, i32),
}

/// The window's handle, for `Show::parent`. The windows of the tests have none.
pub(in crate::video) fn handle_of(window: &gpui_kit::Window) -> Option<isize> {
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
pub(in crate::video) struct Web {
    #[cfg(windows)]
    host: Option<host::Host>,
}

#[cfg(windows)]
impl Web {
    /// What happened since the last time.
    pub fn events(&mut self) -> Vec<Event> {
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
    pub fn events(&mut self) -> Vec<Event> {
        Vec::new()
    }

    pub fn show(&mut self, _: Option<Show>) {}
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod host {
    use std::cell::{Cell, RefCell};
    use std::rc::{Rc, Weak};

    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_COLOR, COREWEBVIEW2_PERMISSION_KIND, COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY,
        COREWEBVIEW2_PERMISSION_STATE_ALLOW, COREWEBVIEW2_PERMISSION_STATE_DENY, COREWEBVIEW2_PROCESS_FAILED_KIND,
        COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
        COREWEBVIEW2_PROCESS_FAILED_KIND_FRAME_RENDER_PROCESS_EXITED,
        COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
        CreateCoreWebView2EnvironmentWithOptions, ICoreWebView2, ICoreWebView2_4, ICoreWebView2Controller,
        ICoreWebView2Controller2, ICoreWebView2Controller4, ICoreWebView2Environment,
        ICoreWebView2EnvironmentOptions, ICoreWebView2Settings3, ICoreWebView2Settings4, ICoreWebView2Settings5,
        ICoreWebView2Settings6, ICoreWebView2Settings8,
    };
    use webview2_com::{
        CoreWebView2EnvironmentOptions, CreateCoreWebView2ControllerCompletedHandler,
        CreateCoreWebView2EnvironmentCompletedHandler, DownloadStartingEventHandler, FocusChangedEventHandler,
        NavigationStartingEventHandler, NewWindowRequestedEventHandler, PermissionRequestedEventHandler,
        ProcessFailedEventHandler, WebMessageReceivedEventHandler, WebResourceRequestedEventHandler, take_pwstr,
    };
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, HWND, POINT, RECT};
    use windows::Win32::Graphics::Gdi::ScreenToClient;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, SetFocus, VIRTUAL_KEY, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON,
    };
    use windows::Win32::UI::Shell::SHCreateMemStream;
    use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetForegroundWindow};
    use windows::core::{BOOL, HSTRING, Interface as _, PCWSTR, PWSTR, Result, w};

    use super::super::{PAGE, Page, Trouble, folder, is_web_address};
    use super::{Event, Show, Stage};

    const PLAYER: &[u8] = include_bytes!("player.html");

    /// What the web view reports to. It may still be on its way when nobody wants it any more.
    #[derive(Default)]
    struct Shared {
        events: RefCell<Vec<Event>>,
        controller: RefCell<Option<ICoreWebView2Controller>>,
        /// The keyboard went into the web view.
        has_keyboard: Cell<bool>,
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
        attempt: u32,
        stage: Cell<Option<Stage>>,
        window_at: Cell<(i32, i32)>,
    }

    impl Drop for Host {
        fn drop(&mut self) {
            let controller = self.shared.controller.borrow_mut().take();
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
            if let Err(e) = begin(&shared, parent, page.address.clone()) {
                shared.tell(Event::Failed(trouble(&e)));
            }
            Host { shared, parent, attempt: page.attempt, stage: Cell::new(None), window_at: Cell::default() }
        }

        pub(super) fn shows(&self, page: &Page) -> bool {
            self.attempt == page.attempt
        }

        pub(super) fn events(&self) -> Vec<Event> {
            self.give_back_the_keyboard();
            self.shared.events.take()
        }

        /// A click takes the keyboard into the player. Common's shortcuts and the essay need it, and the player's own
        /// menus stay open without it. Not before the button is let go, or a drag in the player would end.
        fn give_back_the_keyboard(&self) {
            // SAFETY: Both only ask.
            let held = |key: VIRTUAL_KEY| unsafe { GetAsyncKeyState(i32::from(key.0)) } < 0;
            let in_front = unsafe { GetForegroundWindow() } == self.parent;
            if !self.shared.has_keyboard.get() || !in_front || [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON].into_iter().any(held) {
                return;
            }
            self.shared.has_keyboard.set(false);
            // SAFETY: The parent is a window of this thread; one that is gone gives an error.
            unsafe { SetFocus(Some(self.parent)) }.ok();
            if self.pointer_is_over_it() {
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
                if !show.page.orders.is_empty()
                    && let Ok(web) = controller.CoreWebView2()
                {
                    for order in &show.page.orders {
                        web.PostWebMessageAsJson(&HSTRING::from(order)).ok();
                    }
                }
            }
        }
    }

    fn trouble(e: &windows::core::Error) -> Trouble {
        if e.code() == ERROR_FILE_NOT_FOUND.to_hresult() { Trouble::NoWebView } else { Trouble::Stopped }
    }

    /// Asks Windows for a web view. It comes later; `Shared` has it then, or hears why not.
    fn begin(shared: &Rc<Shared>, parent: HWND, address: String) -> Result<()> {
        let folder = folder();
        std::fs::create_dir_all(&folder).ok();
        let options = CoreWebView2EnvironmentOptions::default();
        // SAFETY: Written before anybody else has the options.
        // Playing begins with a click or a key in Common, which the web view does not see.
        unsafe { options.set_additional_browser_arguments("--autoplay-policy=no-user-gesture-required".to_owned()) };
        let options: ICoreWebView2EnvironmentOptions = options.into();
        let wanted = Rc::downgrade(shared);
        let made = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |result, environment| {
            let Some(shared) = wanted.upgrade() else { return Ok(()) };
            let asked = result.and_then(|()| {
                let environment = environment.ok_or_else(windows::core::Error::empty)?;
                ask_for_controller(&shared, &environment, parent, address)
            });
            if let Err(e) = asked {
                shared.tell(Event::Failed(trouble(&e)));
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
                unsafe { set_up(&wanted, &env, &controller, &address) }
            });
            if let Err(e) = set_up {
                shared.tell(Event::Failed(trouble(&e)));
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
        address: &str,
    ) -> Result<()> {
        // SAFETY: Calls on the web view's own thread, with strings that outlive them. The handlers come back on it too,
        // and keep only a weak hold of `Shared`, so nothing keeps itself alive.
        unsafe {
            controller.SetIsVisible(false)?;
            let web = controller.CoreWebView2()?;
            only_a_player(&web, controller)?;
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
            )?;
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
                let refuse = DownloadStartingEventHandler::create(Box::new(|_, args| {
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
                        shared.tell(Event::Failed(Trouble::Stopped));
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
            web.Navigate(&HSTRING::from(address))
        }
    }

    /// Turns off what a browser has and a player does not need. An older web view does not know all of it.
    ///
    /// # Safety
    /// On the thread that made the web view.
    unsafe fn only_a_player(web: &ICoreWebView2, controller: &ICoreWebView2Controller) -> Result<()> {
        // SAFETY: As for the caller; they take plain values.
        unsafe {
            let settings = web.Settings()?;
            settings.SetAreDefaultContextMenusEnabled(false)?;
            settings.SetAreDevToolsEnabled(false)?;
            settings.SetAreDefaultScriptDialogsEnabled(false)?;
            settings.SetAreHostObjectsAllowed(false)?;
            settings.SetIsStatusBarEnabled(false)?;
            settings.SetIsZoomControlEnabled(false)?;
            if let Ok(settings) = settings.cast::<ICoreWebView2Settings3>() {
                settings.SetAreBrowserAcceleratorKeysEnabled(false).ok();
            }
            if let Ok(settings) = settings.cast::<ICoreWebView2Settings4>() {
                settings.SetIsGeneralAutofillEnabled(false).ok();
                settings.SetIsPasswordAutosaveEnabled(false).ok();
            }
            if let Ok(settings) = settings.cast::<ICoreWebView2Settings5>() {
                settings.SetIsPinchZoomEnabled(false).ok();
            }
            if let Ok(settings) = settings.cast::<ICoreWebView2Settings6>() {
                settings.SetIsSwipeNavigationEnabled(false).ok();
            }
            // It would tell Microsoft which addresses are opened. There is only our page, which cannot be left, and
            // nothing can be downloaded.
            if let Ok(settings) = settings.cast::<ICoreWebView2Settings8>() {
                settings.SetIsReputationCheckingRequired(false).ok();
            }
            if let Ok(controller) = controller.cast::<ICoreWebView2Controller2>() {
                controller.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR { A: 255, R: 0, G: 0, B: 0 }).ok();
            }
            // Files that are dropped on it are for Common.
            if let Ok(controller) = controller.cast::<ICoreWebView2Controller4>() {
                controller.SetAllowExternalDrop(false).ok();
            }
        }
        Ok(())
    }
}
