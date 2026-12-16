//! [`HostConfig`]: what the supervisor needs to know, fixed at [`crate::HostHandle::start`].

use std::path::PathBuf;
use std::time::Duration;

use crate::ResolvedHost;

/// Supervisor configuration (§4.6, §7.1).
///
/// The environment of an owned spawn is built by the supervisor: `OLLAMA_HOST=<bind>`, `OLLAMA_NO_CLOUD=1`,
/// `OLLAMA_NUM_PARALLEL=1`, `OLLAMA_MAX_LOADED_MODELS=3`, `OLLAMA_NOPRUNE=1` (our server may share its models folder
/// with another Ollama, whose pull in progress a startup prune could damage), + `OLLAMA_MODELS=<dir>` when
/// `ProcessScan::models_dir_hint()` finds the tray's custom folder, + `extra_env` (cb-core puts
/// `OLLAMA_FLASH_ATTENTION=1` and `OLLAMA_KV_CACHE_TYPE=q8_0` there only when `settings.models.owned_kv_cache_q8`,
/// default off; the real spawner never lets a user-level value of those two through).
///
/// The timings are clamped when the supervisor starts: `poll_interval` 10 ms to 60 s, `probe_timeout` 100 ms to
/// 10 min, `readiness_timeout` and `tray_wait` at most 1 h.
#[derive(Debug, Clone)]
pub struct HostConfig {
    pub host: ResolvedHost,
    /// Settings override for the `ollama.exe` location (still only `ollama.exe` is ever run).
    pub exe_override: Option<PathBuf>,
    pub allow_spawn: bool,
    /// Rotated on every spawn: `ollama-serve.log` -> `ollama-serve.1.log` (the older `.1` is deleted).
    pub serve_log: PathBuf,
    /// 60 s.
    pub readiness_timeout: Duration,
    /// 250 ms.
    pub poll_interval: Duration,
    /// 10 s: GPU discovery blocks requests for 4.5 to 15 s.
    pub probe_timeout: Duration,
    /// 15 s.
    pub tray_wait: Duration,
    /// Configured profiles, for the post-spawn `/api/tags` check.
    pub expected_models: Vec<String>,
    /// Added to the spawn environment after the fixed variables above.
    pub extra_env: Vec<(String, String)>,
}

impl HostConfig {
    /// Additive (not in §4.6): the design's timings (readiness 60 s, poll 250 ms, probe 10 s, tray wait 15 s),
    /// `allow_spawn` on, no exe override, no expected models and no extra environment.
    pub fn new(host: ResolvedHost, serve_log: PathBuf) -> Self {
        Self {
            host,
            exe_override: None,
            allow_spawn: true,
            serve_log,
            readiness_timeout: Duration::from_secs(60),
            poll_interval: Duration::from_millis(250),
            probe_timeout: Duration::from_secs(10),
            tray_wait: Duration::from_secs(15),
            expected_models: Vec::new(),
            extra_env: Vec::new(),
        }
    }
}
