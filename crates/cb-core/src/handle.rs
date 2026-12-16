//! [`CoreHandle`]: what [`start`](crate::start) returns to `main()` (§4.16).

use std::sync::Arc;
use std::time::Duration;

use cb_api::{CoreApi, RecoveryRegistry};

use crate::KillSwitch;

/// The running core: the `CoreApi` the UI talks to, the shared [`KillSwitch`] and [`RecoveryRegistry`], and the
/// dedicated "cb-core" tokio runtime.
///
/// `Drop` is NOT a quit backstop: on `WM_ENDSESSION` gpui calls `process::exit(0)` after the quit callback, so
/// destructors may never run (§6.4 Tier 2). Quit goes through `CoreApi::shutdown`, then [`CoreHandle::release_runtime`];
/// `on_app_quit` calls `CoreApi::emergency_stop`.
pub struct CoreHandle {
    pub(crate) api: Arc<dyn CoreApi>,
    pub(crate) kill: KillSwitch,
    pub(crate) recovery: Arc<dyn RecoveryRegistry>,
    pub(crate) runtime: Option<tokio::runtime::Runtime>,
}

impl CoreHandle {
    /// The `CoreApi` implementation (a cheap `Arc` clone). Its futures complete on any executor (gpui's included).
    pub fn api(&self) -> Arc<dyn CoreApi> {
        Arc::clone(&self.api)
    }

    /// The same [`KillSwitch`] that was passed in [`CoreConfig::kill`](crate::CoreConfig::kill).
    pub fn kill_switch(&self) -> KillSwitch {
        self.kill.clone()
    }

    /// The same registry that was passed in [`CoreConfig::recovery`](crate::CoreConfig::recovery).
    pub fn recovery(&self) -> Arc<dyn RecoveryRegistry> {
        Arc::clone(&self.recovery)
    }

    /// Called after `CoreApi::shutdown` resolved (or its budget expired). Moves the runtime to a helper thread and shuts
    /// it down there with `budget` as the time limit, so the UI thread never waits on runtime teardown.
    pub fn release_runtime(mut self, budget: Duration) {
        if let Some(rt) = self.runtime.take() {
            let spawned = std::thread::Builder::new()
                .name("cb-core-teardown".into())
                .spawn(move || rt.shutdown_timeout(budget));
            if let Err(e) = spawned {
                tracing::warn!(%e, "could not spawn the runtime teardown thread");
            }
        }
    }
}

impl Drop for CoreHandle {
    fn drop(&mut self) {
        // Dropping a runtime inside an async context panics; hand it to a background shutdown instead.
        if let Some(rt) = self.runtime.take() {
            rt.shutdown_background();
        }
    }
}
