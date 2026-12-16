//! Common Book: the app binary. Wires `cb-core` (the backend on its own tokio runtime) to the Studio UI (gpui-kit).
//!
//! `main()` order (DESIGN §6.4):
//! 1. `guard::register_main_thread`, `KillSwitch`, `AppDirs`, recovery registry, panic hook.
//! 2. Single-instance check. TODO(prototype): not done; a second instance opens its own window.
//! 3. Settings (loaded and migrated), then tracing (daily log in `%LOCALAPPDATA%\CommonBook\data\logs`).
//! 4. `cb_core::start` (dedicated tokio runtime; probes Ollama, starts it only if none runs and settings allow it),
//!    gpui application, `cb_ui_kit::init` (gpui-kit, theme, fonts), screens, the 1440x900 Workspace window.
//!
//! Quit (§6.4): closing the window runs `CoreApi::shutdown` (Tier 0: unloads only models this app loaded, stops only an
//! Ollama server this app started) before the window goes away; `on_app_quit` runs `emergency_stop` (Tier 1).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use cb_api::CoreApi;
use cb_core::{CoreConfig, CoreHandle, KillSwitch, StartError};
use cb_settings::{AppDirs, SettingsStore};
use cb_ui_kit::{Screen, Workspace};
use gpui_kit::{AppContext as _, Bounds, QuitMode, WindowBounds, WindowOptions, px, size};

/// Budget of the Tier 0 shutdown (§6.4).
const SHUTDOWN_BUDGET: Duration = Duration::from_millis(1500);

fn main() {
    // ---- 1. process-wide safety nets, before anything else ----
    cb_api::guard::register_main_thread();
    let kill = KillSwitch::new();
    let dirs = match AppDirs::resolve() {
        Ok(d) => d,
        Err(e) => {
            fatal_box("Common Book cannot start", &format!("Windows reported no profile folders: {e}"));
            std::process::exit(1);
        }
    };
    let recovery = cb_core::new_recovery_registry(&dirs);
    cb_core::install_panic_hook(kill.clone(), Arc::clone(&recovery), cb_core::crash_marker_path(&dirs));

    // ---- 2. single instance: TODO(prototype) ----

    // ---- 3. settings, then tracing ----
    if let Err(e) = dirs.ensure() {
        fatal_box("Common Book cannot start", &format!("Could not create the app folders: {e}"));
        std::process::exit(1);
    }
    init_tracing(&dirs);
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "Common Book starting");
    let store = SettingsStore::new(&dirs);
    let settings = store.load_or_default().unwrap_or_else(|e| {
        tracing::warn!(%e, "settings could not be loaded; using the recommended settings");
        cb_settings::recommended(&dirs)
    });
    let secrets = store.load_secrets().unwrap_or_else(|e| {
        tracing::warn!(%e, "API keys could not be loaded");
        Default::default()
    });

    // ---- 4. core ----
    let cfg = CoreConfig {
        dirs: dirs.clone(),
        settings,
        secrets,
        worker_threads: CoreConfig::DEFAULT_WORKER_THREADS,
        kill,
        recovery,
        env_ollama_host: std::env::var("OLLAMA_HOST").ok(),
    };
    let core = match cb_core::start(cfg) {
        Ok(c) => c,
        Err(e) => {
            // TODO(prototype): the §9.6 recovery window (restore from backup / show data folder / quit).
            tracing::error!(%e, "core start failed");
            let detail = match &e {
                StartError::Database { backups, .. } => format!(
                    "{e}\n\nBackups found: {}. Data folder: {}",
                    backups.len(),
                    dirs.data.display()
                ),
                _ => e.to_string(),
            };
            fatal_box("Common Book cannot start", &detail);
            std::process::exit(1);
        }
    };
    tracing::info!("core started");
    let api = core.api();
    let core_slot: Rc<RefCell<Option<CoreHandle>>> = Rc::new(RefCell::new(Some(core)));

    // CB_SCREEN=essay|book|dialogue|settings picks the first screen (dev convenience).
    let first = match std::env::var("CB_SCREEN").as_deref() {
        Ok("essay") => Screen::Essay { doc: None },
        Ok("book") => Screen::Book,
        Ok("dialogue") => Screen::Dialogue { id: None },
        Ok("settings") => Screen::Settings,
        _ => Screen::Welcome,
    };

    gpui_kit::application()
        .with_assets(cb_ui_screens::ScreenAssets)
        .run(move |cx| {
            cx.set_quit_mode(QuitMode::Explicit);
            cb_ui_kit::init(cx, Arc::clone(&api));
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
            gpui_kit::open_window(options, cx, move |window, cx| {
                install_close_handler(window, cx, api_close, slot);
                tracing::info!("workspace window opened");
                cx.new(|cx| Workspace::new(first, window, cx))
            })
            .detach();
            cx.activate(true);
        });
    tracing::info!("application loop ended");
}

/// Tier 0 (§6.4): the first close request is refused; the core shuts down (cancel jobs, unload only our models, stop
/// only our server, close the DB) while the window still exists, then the window is removed and the app quits.
fn install_close_handler(
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
    api: Arc<dyn CoreApi>,
    slot: Rc<RefCell<Option<CoreHandle>>>,
) {
    let closing = Rc::new(Cell::new(false));
    let handle = window.window_handle();
    window.on_window_should_close(cx, move |_window, cx| {
        if closing.replace(true) {
            // A second request while shutting down: keep waiting (the task below closes the window).
            return false;
        }
        tracing::info!("close requested; shutting the core down");
        let api = Arc::clone(&api);
        let slot = Rc::clone(&slot);
        cx.spawn(async move |cx| {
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
            let _ = cx.update(|cx| {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
                cx.quit();
            });
        })
        .detach();
        false
    });
}

/// Daily log file `common-book.YYYY-MM-DD.log` in `dirs.logs` (7 kept). `CB_LOG` overrides the filter (default
/// `info`). Writes are synchronous so nothing is lost when gpui exits the process. TODO(prototype): the lossy
/// non-blocking appender of the design.
fn init_tracing(dirs: &AppDirs) {
    use tracing_subscriber::EnvFilter;
    let appender = tracing_appender::rolling::RollingFileAppender::builder()
        .rotation(tracing_appender::rolling::Rotation::DAILY)
        .filename_prefix("common-book")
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

/// A blocking error box for failures before the window exists (the release build has no console).
#[allow(unsafe_code)]
fn fatal_box(title: &str, text: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
    eprintln!("{title}: {text}");
    let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let (t, m) = (wide(title), wide(text));
    // SAFETY: both buffers are NUL-terminated UTF-16 and outlive the call; a null owner window is allowed.
    unsafe {
        MessageBoxW(std::ptr::null_mut(), m.as_ptr(), t.as_ptr(), MB_OK | MB_ICONERROR);
    }
}
