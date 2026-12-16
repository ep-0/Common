//! The process panic hook (§4.16, §6.4 Tier 3, §11).

use std::path::PathBuf;
use std::sync::Arc;

use cb_api::RecoveryRegistry;
use cb_settings::AppDirs;

use crate::KillSwitch;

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
    todo!("core")
}

/// `<data>\crash\marker.json` (§5.2): the path `main()` passes to [`install_panic_hook`] and the one [`start`](crate::start)
/// looks for (and renames to `last.json`) on the next launch. Additive helper so both sides agree on it.
pub fn crash_marker_path(dirs: &AppDirs) -> PathBuf {
    dirs.data.join("crash").join("marker.json")
}
