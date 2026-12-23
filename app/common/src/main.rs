//! Common: the app binary. Wires `cb-core` (the backend on its own tokio runtime) to the Studio UI (gpui-kit).
//!
//! `main()` order (DESIGN §6.4):
//! 1. `guard::register_main_thread`, `KillSwitch`, `AppDirs`.
//! 2. One copy at a time (`instance`): a second one hands its file to the first and ends. Then notes from the
//!    product's earlier name are brought over (`cb_core::adopt_previous`), recovery registry, panic hook.
//! 3. Settings (loaded and migrated), then tracing (daily log in `%LOCALAPPDATA%\Common\data\logs`).
//! 4. A backup asked for in Settings is restored (`recover`), then `cb_core::start` (dedicated tokio runtime; probes Ollama, starts it only if none runs and settings allow it),
//!    gpui application, `cb_ui_kit::init` (gpui-kit, theme, fonts), screens, the 1440x900 Workspace window.
//!
//! Quit (§6.4): closing the window runs `CoreApi::shutdown` (Tier 0: unloads only models this app loaded, stops only an
//! Ollama server this app started) before the window goes away; `on_app_quit` runs `emergency_stop` (Tier 1).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod anywhere;
mod instance;
mod recover;
mod selection;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use cb_api::CoreApi;
use cb_core::{Adopted, CoreConfig, CoreHandle, KillSwitch};
use cb_settings::{AppDirs, SettingsError, SettingsStore};
use cb_types::APP_NAME;
use cb_ui_kit::{Screen, Workspace};
use futures::StreamExt as _;
use gpui_kit::{AppContext as _, Bounds, QuitMode, WindowBounds, WindowOptions, px, size};

/// Title of the message box for anything that keeps the window from opening.
const CANNOT_START: &str = concat!(cb_types::app_name!(), " cannot start");

/// Budget of the Tier 0 shutdown (§6.4).
const SHUTDOWN_BUDGET: Duration = Duration::from_millis(1500);
/// The longest wait for the last words of the open essays before the core stops.
const SAVE_BUDGET: Duration = Duration::from_secs(3);

fn main() {
    // ---- 1. process-wide safety nets, before anything else ----
    cb_api::guard::register_main_thread();
    recover::wait_for_the_other();
    let kill = KillSwitch::new();
    let (mut dirs, previous) = match app_dirs() {
        Ok(d) => d,
        Err(e) => {
            fatal_box(CANNOT_START, &format!("Windows reported no profile folders: {e}"));
            std::process::exit(1);
        }
    };
    // ---- 2. one copy at a time: another one that has these notes open comes to the front instead ----
    let to_open = instance::file_to_open();
    let mut only = match instance::claim(&dirs.data, &to_open, instance::PATIENCE) {
        instance::Claim::First(only) => only,
        instance::Claim::HandedOver => return,
        instance::Claim::NoAnswer => {
            fatal_box(
                concat!(cb_types::app_name!(), " is already open"),
                &format!(
                    "{APP_NAME} is open but does not answer. Close it and try again. If you can't see its window, \
                     restart the PC."
                ),
            );
            std::process::exit(1);
        }
    };
    let others = only.asked();
    let closing = only.closing();

    // Before anything else uses the folders: the first start under this name copies the notes from the earlier one.
    let adopted = cb_core::adopt_previous(&dirs, &previous);
    match &adopted {
        Adopted::OldAppRunning => {
            fatal_box(
                "Close Common Book first",
                "Common Book is now called Common. Close every Common Book and Common window, then open Common again. \
                 Your notes will be there. If no such window is open, restart the PC first.",
            );
            std::process::exit(1);
        }
        Adopted::Failed { previous, .. } => dirs = (**previous).clone(),
        Adopted::Nothing | Adopted::BroughtOver { .. } => {}
    }
    let recovery = cb_core::new_recovery_registry(&dirs);
    cb_core::install_panic_hook(kill.clone(), Arc::clone(&recovery), cb_core::crash_marker_path(&dirs));

    // ---- 3. settings, then tracing ----
    if let Err(e) = dirs.ensure() {
        let reason = match &adopted {
            Adopted::Failed { reason, .. } => format!("{reason}; {e}"),
            _ => e.to_string(),
        };
        // Usually a folder the person moved to a drive that is not connected now.
        fatal_box(
            CANNOT_START,
            &format!(
                "{APP_NAME} keeps your notes in this folder, which can't be opened right now:\n{}\n\nIf it is on \
                 another drive, connect the drive and open {APP_NAME} again. Don't delete the folder.\n\nWhat went \
                 wrong: {reason}",
                dirs.data.display()
            ),
        );
        std::process::exit(1);
    }
    init_tracing(&dirs);
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "{APP_NAME} starting");
    match &adopted {
        Adopted::BroughtOver { from, notes } => {
            tracing::info!(from = %from.display(), notes, "brought the notes over from the earlier name's folder");
        }
        Adopted::Failed { previous, reason } => {
            tracing::error!(%reason, using = %previous.data.display(), "could not bring the notes over; using the old folders");
        }
        Adopted::Nothing | Adopted::OldAppRunning => {}
    }
    let store = SettingsStore::new(&dirs);
    let settings = store.load_or_default().unwrap_or_else(|e| {
        tracing::warn!(%e, "settings could not be loaded; using the recommended settings");
        cb_settings::recommended(&dirs)
    });
    let secrets = store.load_secrets().unwrap_or_else(|e| {
        tracing::warn!(%e, "API keys could not be loaded");
        Default::default()
    });

    let ui_settings = settings.ui.clone();
    let capture = settings.capture.clone();

    // ---- 4. core ----
    // A backup takes the place of the notes while nothing has them open.
    let library = settings.library_dir.clone();
    let asked = recover::as_asked(&dirs, &library);
    let config = || CoreConfig {
        dirs: dirs.clone(),
        settings: settings.clone(),
        secrets: secrets.clone(),
        worker_threads: CoreConfig::DEFAULT_WORKER_THREADS,
        kill: kill.clone(),
        recovery: Arc::clone(&recovery),
        env_ollama_host: std::env::var("OLLAMA_HOST").ok(),
    };
    let (core, offered) = recover::start(&dirs, &library, config);
    let restored = asked || offered;
    tracing::info!("core started");
    if let Adopted::Failed { previous, reason } = &adopted {
        // Said in a box, every time: whoever takes the old folder for a leftover and deletes it deletes their notes.
        warning_box(
            APP_NAME,
            &format!(
                "{APP_NAME} could not copy your notes to its new folder, so it is still using the old one. Nothing is \
                 lost, and it will try again the next time you open it.\n\nDon't delete this folder. It holds your \
                 notes:\n{}\n\nWhat went wrong: {reason}",
                previous.data.display()
            ),
        );
    }
    let api = core.api();
    let core_slot: Rc<RefCell<Option<CoreHandle>>> = Rc::new(RefCell::new(Some(core)));

    // CB_SCREEN=welcome|essay|book|dialogue|settings picks the first screen (dev convenience). Otherwise it is what was
    // open last time.
    let first = match std::env::var("CB_SCREEN").as_deref() {
        Ok("welcome") => Some(Screen::Welcome),
        Ok("essay") => Some(Screen::Essay { doc: None }),
        Ok("book") => Some(Screen::Book),
        Ok("dialogue") => Some(Screen::Dialogue { id: None }),
        Ok("settings") => Some(Screen::Settings),
        _ => None,
    };

    // The words read in the pictures of scanned books, for the next time such a book is opened.
    cb_ui_screens::reader::keep_read_pages_in(dirs.cache.join("read pages"));
    // What YouTube's player and the pages of lessons store, as a browser would keep it.
    cb_ui_screens::webview::keep_in(dirs.cache.clone());

    gpui_kit::application()
        .with_assets(cb_ui_screens::ScreenAssets)
        .run(move |cx| {
            cx.set_quit_mode(QuitMode::Explicit);
            cb_ui_kit::init(cx, Arc::clone(&api));
            // Before the window opens, so it never starts in the wrong look.
            cb_ui_kit::theme::apply(&ui_settings, cx);
            cb_ui_screens::register(cx);

            // Tier 1: synchronous, idempotent; fires the kill switch (only armed if we started Ollama), flushes
            // unsaved text.
            let api_quit = Arc::clone(&api);
            cx.on_app_quit(move |_| {
                api_quit.emergency_stop();
                tracing::info!("emergency stop done; exiting");
                async {}
            })
            .detach();

            let bounds = Bounds::centered(None, size(px(1440.), px(900.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(960.), px(600.))),
                ..gpui_kit::component::TitleBar::window_options()
            };
            let api_close = Arc::clone(&api);
            let slot = Rc::clone(&core_slot);
            let again = Rc::new(Cell::new(false));
            let restart = Rc::clone(&again);
            gpui_kit::open_window(options, cx, move |window, cx| {
                // The title bar is drawn by the app; this is what the taskbar and Alt+Tab show.
                window.set_window_title(APP_NAME);
                let close = install_close_handler(window, cx, api_close, slot, again, closing);
                cb_ui_screens::backups::set_restart(cx, move |_, cx| {
                    restart.set(true);
                    close(cx);
                });
                anywhere::start(window.window_handle(), capture, cx);
                tracing::info!("workspace window opened");
                let workspace = cx.new(|cx| match first {
                    Some(first) => Workspace::new(first, window, cx),
                    None => Workspace::reopening(window, cx),
                });
                if restored {
                    let workspace = workspace.clone();
                    window.defer(cx, move |window, cx| workspace.update(cx, |ws, cx| ws.show_backups(window, cx)));
                }
                if let Some(path) = to_open {
                    let workspace = workspace.clone();
                    window.defer(cx, move |window, cx| cb_ui_screens::open_file(&workspace, path, window, cx));
                }
                if let Some(mut others) = others {
                    let workspace = workspace.clone();
                    let wait = window.spawn(cx, async move |cx| {
                        while let Some(asked) = others.next().await {
                            let shown = cx.update(|window, cx| {
                                window.activate_window();
                                if let Some(path) = asked {
                                    cb_ui_screens::open_file(&workspace, path, window, cx);
                                }
                            });
                            if shown.is_err() {
                                return;
                            }
                        }
                    });
                    wait.detach();
                }
                workspace
            })
            .detach();
            cx.activate(true);
        });
    tracing::info!("application loop ended");
}

/// Tier 0 (§6.4): the first close request is refused; the core shuts down (cancel jobs, unload only our models, stop
/// only our server, close the DB) while the window still exists, then the window is removed and the app quits, and
/// starts again if `again` says so. Returns the same for closing from inside the app.
fn install_close_handler(
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
    api: Arc<dyn CoreApi>,
    slot: Rc<RefCell<Option<CoreHandle>>>,
    again: Rc<Cell<bool>>,
    going: instance::Closing,
) -> Rc<dyn Fn(&mut gpui_kit::App)> {
    let closing = Cell::new(false);
    let handle = window.window_handle();
    let close: Rc<dyn Fn(&mut gpui_kit::App)> = Rc::new(move |cx| {
        if closing.replace(true) {
            // A second request while shutting down: keep waiting (the task below closes the window).
            return;
        }
        going.now();
        tracing::info!("close requested; shutting the core down");
        let api = Arc::clone(&api);
        let slot = Rc::clone(&slot);
        let again = Rc::clone(&again);
        // Before what is open is remembered. It would be heard until everything is shut down.
        cb_ui_screens::video::pause_all(cx);
        cb_ui_screens::web_page::close_all(cx);
        let mut unsaved = cb_ui_screens::save_open_essays(cx);
        // After the essays: one that gets its file only now is remembered too, and one that was never begun is not.
        if let Some(workspace) = Workspace::global(cx) {
            unsaved.extend(workspace.update(cx, |ws, cx| ws.remember_now(cx)));
        }
        let note = cb_ui_screens::save_open_note(cx);
        let edit = cb_ui_screens::save_open_edit(cx);
        anywhere::stop(cx);
        cx.spawn(async move |cx| {
            let saved = async {
                if let Some(Err(e)) = futures::future::OptionFuture::from(note).await {
                    tracing::error!(%e, "the note in the capture box could not be saved at quit");
                }
                if let Some(Err(e)) = futures::future::OptionFuture::from(edit).await {
                    tracing::error!(%e, "the change of a note could not be saved at quit");
                }
                futures::future::join_all(unsaved).await
            };
            let saved = std::pin::pin!(saved);
            let timer = cx.background_executor().timer(SAVE_BUDGET);
            match futures::future::select(saved, timer).await {
                futures::future::Either::Left((results, _)) => {
                    for e in results.into_iter().filter_map(Result::err) {
                        tracing::error!(%e, "an essay could not be saved at quit");
                    }
                }
                futures::future::Either::Right(_) => tracing::error!("saving the open essays timed out"),
            }
            let shutdown = api.shutdown(SHUTDOWN_BUDGET);
            let timer = cx.background_executor().timer(SHUTDOWN_BUDGET + Duration::from_secs(2));
            match futures::future::select(shutdown, timer).await {
                futures::future::Either::Left((Ok(r), _)) => tracing::info!(
                    mode = %r.mode,
                    killed = r.killed,
                    unloaded = ?r.unloaded,
                    elapsed_ms = r.elapsed_ms,
                    "core shutdown finished"
                ),
                futures::future::Either::Left((Err(e), _)) => tracing::warn!(%e, "core shutdown failed"),
                futures::future::Either::Right(_) => tracing::warn!("core shutdown timed out"),
            }
            if let Some(core) = slot.borrow_mut().take() {
                core.release_runtime(Duration::from_secs(2));
            }
            if again.get() {
                recover::start_again();
            }
            let _ = cx.update(|cx| {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
                cx.quit();
            });
        })
        .detach();
    });
    let on_request = Rc::clone(&close);
    window.on_window_should_close(cx, move |_window, cx| {
        on_request(cx);
        false
    });
    close
}

/// Daily log file `common.YYYY-MM-DD.log` in `dirs.logs` (7 kept). `CB_LOG` overrides the filter (default
/// `info`). Writes are synchronous so nothing is lost when gpui exits the process.
fn init_tracing(dirs: &AppDirs) {
    use tracing_subscriber::EnvFilter;
    let appender = tracing_appender::rolling::RollingFileAppender::builder()
        .rotation(tracing_appender::rolling::Rotation::DAILY)
        .filename_prefix("common")
        .filename_suffix("log")
        .max_log_files(7)
        .build(&dirs.logs);
    let filter = EnvFilter::try_from_env("CB_LOG").unwrap_or_else(|_| EnvFilter::new("info"));
    match appender {
        Ok(appender) => {
            let _ = tracing_subscriber::fmt()
                .with_env_filter(filter)
                .with_ansi(false)
                .with_writer(appender)
                .try_init();
        }
        Err(_) => {
            let _ = tracing_subscriber::fmt()
                .with_env_filter(filter)
                .with_writer(std::io::stderr)
                .try_init();
        }
    }
}

/// This app's folders and the ones of its earlier names. `CB_HOME` puts them all below another folder, for trying the
/// app on a copy of the data.
fn app_dirs() -> Result<(AppDirs, Vec<AppDirs>), SettingsError> {
    match std::env::var_os("CB_HOME").filter(|v| !v.is_empty()) {
        Some(root) => Ok(AppDirs::under(std::path::Path::new(&root))),
        None => Ok((AppDirs::resolve()?, AppDirs::previous()?)),
    }
}

/// A blocking question with Yes and No. Returns whether it was Yes.
fn ask_box(title: &str, text: &str) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{IDYES, MB_ICONWARNING, MB_YESNO};
    message_box(title, text, MB_YESNO | MB_ICONWARNING) == IDYES
}

/// A blocking error box for failures before the window exists (the release build has no console).
fn fatal_box(title: &str, text: &str) {
    message_box(title, text, windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONERROR);
}

/// A blocking box for something the person must know before the window opens.
fn warning_box(title: &str, text: &str) {
    message_box(title, text, windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONWARNING);
}

#[allow(unsafe_code)]
fn message_box(title: &str, text: &str, style: u32) -> i32 {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_SETFOREGROUND, MessageBoxW};
    eprintln!("{title}: {text}");
    let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let (t, m) = (wide(title), wide(text));
    // SAFETY: both buffers are NUL-terminated UTF-16 and outlive the call; a null owner window is allowed.
    unsafe { MessageBoxW(std::ptr::null_mut(), m.as_ptr(), t.as_ptr(), MB_SETFOREGROUND | style) }
}
