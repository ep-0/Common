//! The process panic hook (§4.16, §6.4 Tier 3, §11).

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use cb_api::RecoveryRegistry;
use cb_settings::AppDirs;

use crate::KillSwitch;

/// Re-entrancy guard of the hook.
static IN_HOOK: AtomicBool = AtomicBool::new(false);

/// Installed right after `cb_api::guard::register_main_thread()`, before tracing, settings or the DB. The hook never
/// takes a lock and never sleeps:
///
/// 1. Re-entrancy guard (`AtomicBool`): a nested panic returns at once.
/// 2. If `cb_api::guard::is_fatal(location)` (the panic will end the process: the registered main thread, outside any
///    guarded scope, not under `CAUGHT_UPSTREAM`): `kill.fire()` FIRST, then `recovery.flush_all_sync()`
///    (`fsx::Retry::None`), then the crash marker at `crash_marker` (one write attempt; time and panic location, never
///    note text), then log location and message through the lossy non-blocking appender, then the default hook.
/// 3. Otherwise: log, `cb_api::guard::report_nonfatal(summary)` and return. No flush, no fire.
pub fn install_panic_hook(
    kill: KillSwitch,
    recovery: Arc<dyn RecoveryRegistry>,
    crash_marker: PathBuf,
) {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if IN_HOOK.swap(true, Ordering::AcqRel) {
            return;
        }
        let location = info
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()))
            .unwrap_or_default();
        let file = info.location().map(|l| l.file()).unwrap_or("");
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| (*s).to_owned())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "panic".to_owned());
        if cb_api::guard::is_fatal(file) {
            kill.fire();
            recovery.flush_all_sync();
            let marker = serde_json::json!({
                "at": jiff::Timestamp::now().to_string(),
                "location": location,
            });
            if let Some(parent) = crash_marker.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = cb_settings::fsx::atomic_write_with(
                &crash_marker,
                marker.to_string().as_bytes(),
                cb_settings::fsx::Retry::None,
            );
            tracing::error!(location, message, "fatal panic");
            default(info);
        } else {
            tracing::error!(location, message, "panic in a guarded task");
            cb_api::guard::report_nonfatal(format!("Internal error at {location}"));
        }
        IN_HOOK.store(false, Ordering::Release);
    }));
}

/// `<data>\crash\marker.json` (§5.2): the path `main()` passes to [`install_panic_hook`] and the one [`start`](crate::start)
/// looks for (and renames to `last.json`) on the next launch. Additive helper so both sides agree on it.
pub fn crash_marker_path(dirs: &AppDirs) -> PathBuf {
    dirs.data.join("crash").join("marker.json")
}
