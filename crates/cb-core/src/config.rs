//! [`CoreConfig`]: everything [`start`](crate::start) needs (§4.16).

use std::sync::Arc;

use cb_api::RecoveryRegistry;
use cb_settings::AppDirs;
use cb_types::{Secrets, Settings};

use crate::KillSwitch;

/// Everything [`start`](crate::start) needs. `main()` builds it after the panic hook is installed and the settings are
/// loaded (§6.4). The [`KillSwitch`] and the [`RecoveryRegistry`] are created BEFORE `start` and passed in, so the panic
/// hook already holds clones of both and can fire and flush even if `start` itself panics.
pub struct CoreConfig {
    /// Resolved application folders (§5.2). `start` opens `<data>\commonbook.sqlite3`, replays `<capture>\journal.jsonl`
    /// and looks for `<data>\crash\marker.json` there.
    pub dirs: AppDirs,
    /// Settings as `main()` loaded (and migrated) them. From then on core's serialized settings actor owns the live copy
    /// and applies every `SettingsEdit` to the latest value (§4.16 `update_settings`).
    pub settings: Settings,
    /// DPAPI-decrypted API keys. Never logged (`Secrets` implements `Debug` without the key values).
    pub secrets: Secrets,
    /// Worker threads of the dedicated "cb-core" tokio runtime; [`CoreConfig::DEFAULT_WORKER_THREADS`].
    pub worker_threads: usize,
    /// The process-wide emergency stop; the host supervisor arms it when it spawns `ollama serve` (§6.4, §7.1).
    pub kill: KillSwitch,
    /// The registry from [`new_recovery_registry`](crate::new_recovery_registry), shared with the panic hook and with the
    /// editor (through `CoreApi::recovery`).
    pub recovery: Arc<dyn RecoveryRegistry>,
    /// The user-level `OLLAMA_HOST` environment variable as `main()` read it; fed to `cb_ollama_host::resolve_host`
    /// together with `settings.models.ollama_url` (§7.1).
    pub env_ollama_host: Option<String>,
}

impl CoreConfig {
    /// Worker threads of the "cb-core" runtime (§6.1: three workers; the only runtime that performs HTTP).
    pub const DEFAULT_WORKER_THREADS: usize = 3;
}
