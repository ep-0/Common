//! Seams: the real implementations are the defaults ([`HostDeps::real`]); state-machine tests pass mocks
//! (`MockProber`, `MockSpawner` returning a scripted [`ServerChild`] and a `KillTarget::Fake`, `MockScan`). All timing
//! uses `tokio::time` (sleep, Instant, interval), so tests drive the clock with
//! `#[tokio::test(start_paused = true)]` instead of a Clock trait.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use cb_ollama::{ModelInfo, OllamaClient, OllamaError};
use futures::FutureExt;
use futures::future::BoxFuture;

use crate::{KillTarget, ProcessWrapSpawner, SystemScan};

/// Asks "is Ollama there, and what does it have?".
pub trait Prober: Send + Sync {
    fn version(&self, timeout: Duration) -> BoxFuture<'static, Result<String, OllamaError>>;
    fn tags(&self) -> BoxFuture<'static, Result<Vec<ModelInfo>, OllamaError>>;
}

impl Prober for OllamaClient {
    fn version(&self, timeout: Duration) -> BoxFuture<'static, Result<String, OllamaError>> {
        let client = self.clone();
        async move { client.version(timeout).await }.boxed()
    }

    fn tags(&self) -> BoxFuture<'static, Result<Vec<ModelInfo>, OllamaError>> {
        let client = self.clone();
        async move { client.tags().await }.boxed()
    }
}

/// The spawned server as the supervisor sees it. `try_wait() -> None` means "the leader or a runner (llama-server) is
/// still in the Job", not "alive": after a kill, `None` means "still draining".
pub trait ServerChild: Send {
    fn pid(&self) -> u32;
    /// `Some(exit code)` once the whole Job is empty.
    fn try_wait(&mut self) -> io::Result<Option<i32>>;
}

/// Starts our own server.
pub trait Spawner: Send + Sync {
    /// Returns the child (owned by `HostHandle`'s inner, §7.1) and its kill target (cloned into the `KillSwitch`).
    /// Always runs `<exe> serve` and nothing else: `ProcessWrapSpawner` returns `SpawnFailed` without starting anything
    /// unless exe's file name is `ollama.exe` (case-insensitive). There is deliberately no seam, method or unit that
    /// launches `ollama app.exe` or any other program (§0 principle 6).
    fn spawn(
        &self,
        exe: &Path,
        env: &[(String, String)],
        log: &Path,
    ) -> io::Result<(Box<dyn ServerChild>, KillTarget)>;
}

/// Read-only observation of the machine; it never starts anything.
pub trait ProcessScan: Send + Sync {
    /// "ollama app.exe" (its reapServers kills other `serve` processes).
    fn tray_running(&self) -> bool;
    /// "ollama app.exe" next to the located ollama.exe.
    fn tray_installed(&self) -> bool;
    /// OllamaSetup.exe (sysinfo process list).
    fn installer_running(&self) -> bool;
    /// `%LOCALAPPDATA%\Programs\Ollama\ollama.exe`, then HKCU/HKLM
    /// `Uninstall\{44E83376-CE68-45EB-8FC1-393500EB558C}_is1` InstallLocation, then PATH.
    fn locate_exe(&self, override_: Option<&Path>) -> Option<PathBuf>;
    /// Where a server we spawn would find models (§7.1 "empty /api/tags").
    fn models_dir_hint(&self) -> ModelsDirHint;
    /// Whether `bind` (`"127.0.0.1:<port>"`) can be bound right now (std `TcpListener::bind`, dropped at once). Used only
    /// when the probe got no Ollama answer, to tell "nothing there" from "another program holds the port" (§7.1).
    fn port_free(&self, bind: &str) -> bool;
    /// A free loopback port (bind 127.0.0.1:0, read the port, drop the listener).
    fn free_loopback_port(&self) -> Option<u16>;
}

/// Where the models a spawn of ours would see live.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelsDirHint {
    /// User-level `OLLAMA_MODELS` (our spawn inherits it).
    EnvVar(PathBuf),
    /// `%LOCALAPPDATA%\Ollama\db.sqlite` (opened read-only, immutable=1; schema-agnostic scan of text columns whose
    /// name contains "model" for an existing folder with a `manifests\` subfolder).
    TrayCustom(PathBuf),
    /// `%USERPROFILE%\.ollama\models\manifests` exists and is non-empty.
    Default { has_models: bool },
}

/// The supervisor's seams.
#[derive(Clone)]
pub struct HostDeps {
    pub prober: Arc<dyn Prober>,
    pub spawner: Arc<dyn Spawner>,
    pub scan: Arc<dyn ProcessScan>,
}

impl HostDeps {
    /// The real seams: the shared [`OllamaClient`] as the prober, [`ProcessWrapSpawner`] and [`SystemScan`].
    ///
    /// The client is also registered as the prober's re-target (see `retarget`), so a private-port fallback moves
    /// every clone of it (`OllamaClient::set_base_url`).
    pub fn real(client: OllamaClient) -> Self {
        let prober: Arc<dyn Prober> = Arc::new(client.clone());
        crate::retarget::register(&prober, client);
        Self {
            prober,
            spawner: Arc::new(ProcessWrapSpawner::new()),
            scan: Arc::new(SystemScan::new()),
        }
    }
}
