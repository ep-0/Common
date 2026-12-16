//! Adversarial review tests for cb-ollama-host (written by the reviewer; they use only the public API).
//!
//! Nothing here touches the user's Ollama: the paused-clock tests use in-process mock seams (no sockets at all), and
//! the one real-HTTP test talks only to stub servers this test binds on ephemeral loopback ports. No process is ever
//! started (the spawner mocks either fail or return a scripted child).

use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use cb_ollama::{ModelInfo, OllamaClient, OllamaError};
use cb_ollama_host::{
    HostConfig, HostDeps, HostHandle, HostSource, KillSwitch, KillTarget, ModelsDirHint, Prober,
    ProcessScan, ResolvedHost, ServerChild, Spawner, SystemScan, resolve_host,
};
use cb_types::HostState;
use futures::future::BoxFuture;

// ---------------------------------------------------------------- mock seams (paused clock, no sockets)

/// What the (single) host address answers: `Some(version)` or connection refused.
struct Machine {
    answer: Mutex<Option<String>>,
    kills: Arc<AtomicU32>,
    spawns: AtomicU32,
}

impl Machine {
    fn new(answer: Option<&str>) -> Arc<Self> {
        Arc::new(Self {
            answer: Mutex::new(answer.map(str::to_owned)),
            kills: Arc::new(AtomicU32::new(0)),
            spawns: AtomicU32::new(0),
        })
    }
    fn set(&self, answer: Option<&str>) {
        *self.answer.lock().expect("machine lock") = answer.map(str::to_owned);
    }
}

struct MockProber(Arc<Machine>);

impl Prober for MockProber {
    fn version(&self, _timeout: Duration) -> BoxFuture<'static, Result<String, OllamaError>> {
        let answer = self.0.answer.lock().expect("machine lock").clone();
        Box::pin(async move {
            answer.ok_or_else(|| OllamaError::Connect("connection refused".to_owned()))
        })
    }
    fn tags(&self) -> BoxFuture<'static, Result<Vec<ModelInfo>, OllamaError>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

/// A child whose Job never empties, even after TerminateJobObject (a process stuck in a GPU driver call).
struct StuckChild;

impl ServerChild for StuckChild {
    fn pid(&self) -> u32 {
        777
    }
    fn try_wait(&mut self) -> io::Result<Option<i32>> {
        Ok(None)
    }
}

struct StuckSpawner(Arc<Machine>);

impl Spawner for StuckSpawner {
    fn spawn(
        &self,
        _exe: &Path,
        _env: &[(String, String)],
        _log: &Path,
    ) -> io::Result<(Box<dyn ServerChild>, KillTarget)> {
        self.0.spawns.fetch_add(1, Ordering::SeqCst);
        Ok((
            Box::new(StuckChild),
            KillTarget::Fake(Arc::clone(&self.0.kills)),
        ))
    }
}

/// Never starts anything (CreateProcess blocked, e.g. by an antivirus).
struct FailingSpawner;

impl Spawner for FailingSpawner {
    fn spawn(
        &self,
        _exe: &Path,
        _env: &[(String, String)],
        _log: &Path,
    ) -> io::Result<(Box<dyn ServerChild>, KillTarget)> {
        Err(io::Error::other("CreateProcess was blocked (review)"))
    }
}

/// No tray, no installer, ollama.exe "found"; ports are checked for real when `real_ports`.
struct Scan {
    real_ports: bool,
}

impl ProcessScan for Scan {
    fn tray_running(&self) -> bool {
        false
    }
    fn tray_installed(&self) -> bool {
        false
    }
    fn installer_running(&self) -> bool {
        false
    }
    fn locate_exe(&self, _override: Option<&Path>) -> Option<PathBuf> {
        Some(PathBuf::from(r"C:\review\not-run\ollama.exe"))
    }
    fn models_dir_hint(&self) -> ModelsDirHint {
        ModelsDirHint::Default { has_models: true }
    }
    fn port_free(&self, bind: &str) -> bool {
        !self.real_ports || SystemScan::new().port_free(bind)
    }
    fn free_loopback_port(&self) -> Option<u16> {
        if self.real_ports {
            SystemScan::new().free_loopback_port()
        } else {
            Some(50_000)
        }
    }
}

fn mock_deps(machine: &Arc<Machine>) -> HostDeps {
    HostDeps {
        prober: Arc::new(MockProber(Arc::clone(machine))),
        spawner: Arc::new(StuckSpawner(Arc::clone(machine))),
        scan: Arc::new(Scan { real_ports: false }),
    }
}

fn config(dir: &tempfile::TempDir) -> HostConfig {
    // The mock prober never opens a socket, so the default URL is never contacted.
    HostConfig::new(
        resolve_host(None, None),
        dir.path().join("ollama-serve.log"),
    )
}

async fn wait_for(
    host: &HostHandle,
    within: Duration,
    what: &str,
    pred: impl FnMut(&HostState) -> bool,
) -> HostState {
    let mut rx = host.watch();
    match tokio::time::timeout(within, rx.wait_for(pred)).await {
        Ok(Ok(state)) => state.clone(),
        _ => panic!("timed out waiting for {what}; state is {:?}", host.state()),
    }
}

// ---------------------------------------------------------------- A: a restarted External server is a new instance

/// §4.6: `instance()` "bumps on every new server (... an external server reappearing)", and "ours" is cleared with
/// it. A health probe that is REFUSED (no listener on the port) followed by an answer means the server process went
/// away and a new one is listening: nothing we loaded is resident on it any more, and another client may load the
/// same model name there. Keeping the old instance keeps the stale "ours" set, so the quit-time `release_models`
/// (through the gate) can unload a model another client loaded on the new server.
#[tokio::test(start_paused = true)]
async fn review_external_server_that_refused_then_answers_is_a_new_instance() {
    let dir = tempfile::tempdir().unwrap();
    let machine = Machine::new(Some("0.30.0"));
    let host = HostHandle::start(
        config(&dir),
        mock_deps(&machine),
        KillSwitch::new(),
        &tokio::runtime::Handle::current(),
    );
    wait_for(&host, Duration::from_secs(5), "External", |s| {
        matches!(s, HostState::External { .. })
    })
    .await;
    let first = host.instance();
    host.note_loaded_by_us("qwen3.5:9b", first);

    // The server process exits right before the 5 s health probe (connection refused) ...
    tokio::time::sleep(Duration::from_millis(4900)).await;
    machine.set(None);
    tokio::time::sleep(Duration::from_millis(200)).await;
    // ... and a new process of the same version is listening before the confirming probe 250 ms later.
    machine.set(Some("0.30.0"));
    tokio::time::sleep(Duration::from_secs(20)).await;

    assert!(matches!(host.state(), HostState::External { .. }));
    assert!(
        host.ours().is_empty(),
        "the server restarted (a probe was refused), yet \"ours\" still lists {:?} on instance {}",
        host.ours(),
        host.instance()
    );
    assert_eq!(host.instance(), first + 1);
}

// ---------------------------------------------------------------- B: a foreign server is never reported as Owned

/// Our child never answers within the readiness timeout and its Job does not empty within the kill wait (a process
/// stuck in a driver call). The supervisor parks Unreachable with the child still in the slot. When the Ollama app's
/// server then comes up on the port, `external()` sees our (draining, terminated) child as Running and publishes
/// Owned for a server that is not ours.
#[tokio::test(start_paused = true)]
async fn review_a_foreign_server_is_never_published_as_owned() {
    let dir = tempfile::tempdir().unwrap();
    let machine = Machine::new(None);
    let host = HostHandle::start(
        config(&dir),
        mock_deps(&machine),
        KillSwitch::new(),
        &tokio::runtime::Handle::current(),
    );
    let state = wait_for(&host, Duration::from_secs(120), "Unreachable", |s| {
        matches!(s, HostState::Unreachable { .. })
    })
    .await;
    assert!(format!("{state:?}").contains("did not start"), "{state:?}");
    assert_eq!(
        machine.kills.load(Ordering::SeqCst),
        1,
        "our unresponsive server was terminated"
    );

    // The tray's own server comes up on the port.
    machine.set(Some("0.40.22-tray"));
    tokio::time::sleep(Duration::from_secs(40)).await;
    let state = host.state();
    assert!(
        matches!(state, HostState::External { .. }),
        "a server we did not start (ours never answered and was terminated) is published as {state:?}"
    );
    assert_eq!(machine.spawns.load(Ordering::SeqCst), 1);
}

// ---------------------------------------------------------------- C: unchecked config arithmetic panics

/// `HostConfig`'s fields are public; `probe_timeout + PROBE_GRACE` (and `Instant::now() + tray_wait` /
/// `readiness_timeout`) are unchecked, so an out-of-range value panics the supervisor on its first probe, four times
/// in a row, and it gives up for the session ("stopped watching Ollama after repeated internal errors").
#[tokio::test(start_paused = true)]
async fn review_an_out_of_range_timeout_does_not_kill_the_supervisor() {
    let dir = tempfile::tempdir().unwrap();
    let machine = Machine::new(Some("0.30.0"));
    let mut cfg = config(&dir);
    cfg.probe_timeout = Duration::MAX;
    let host = HostHandle::start(
        cfg,
        mock_deps(&machine),
        KillSwitch::new(),
        &tokio::runtime::Handle::current(),
    );
    tokio::time::sleep(Duration::from_secs(5)).await;
    let state = host.state();
    assert!(
        matches!(state, HostState::External { .. }),
        "a server that answers is not adopted; state is {state:?}"
    );
}

// ---------------------------------------------------------------- E: log rotation failure blocks the spawn

/// `rotate_log` deletes `ollama-serve.1.log` and renames the current log; if either is held open by another program
/// without FILE_SHARE_DELETE (a log viewer, an indexer), `ProcessWrapSpawner::spawn` returns that error and the app
/// cannot start Ollama at all ("Could not start Ollama: ... being used by another process"). Rotation is housekeeping
/// and should never block the spawn. The "exe" is an empty file: CreateProcess refuses it, so nothing ever runs.
#[cfg(windows)]
#[test]
fn review_a_locked_previous_log_does_not_block_the_spawn() {
    use std::os::windows::fs::OpenOptionsExt;

    use cb_ollama_host::ProcessWrapSpawner;

    const ERROR_SHARING_VIOLATION: i32 = 32;
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("ollama.exe");
    std::fs::write(&exe, b"").unwrap();
    let log = dir.path().join("ollama-serve.log");
    std::fs::write(&log, b"current").unwrap();
    let previous = dir.path().join("ollama-serve.1.log");
    std::fs::write(&previous, b"older").unwrap();
    let _viewer = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&previous)
        .unwrap();
    let Err(err) = ProcessWrapSpawner::new().spawn(&exe, &[], &log) else {
        panic!("an empty file was started");
    };
    assert_ne!(
        err.raw_os_error(),
        Some(ERROR_SHARING_VIOLATION),
        "log rotation blocked the spawn: {err}"
    );
}

// ---------------------------------------------------------------- D: the private-port fallback is sticky

const MODE_OTHER: u8 = 0;
const MODE_OLLAMA: u8 = 1;

/// A loopback HTTP stub on an ephemeral port: "another program" (404 for everything) or a minimal Ollama.
struct Stub {
    port: u16,
    mode: Arc<AtomicU8>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Stub {
    fn start(mode: u8) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
        listener
            .set_nonblocking(true)
            .expect("non-blocking listener");
        let port = listener.local_addr().expect("the bound address").port();
        let mode = Arc::new(AtomicU8::new(mode));
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let mode = Arc::clone(&mode);
            let stop = Arc::clone(&stop);
            std::thread::spawn(move || {
                while !stop.load(Ordering::SeqCst) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            let _ = answer(stream, mode.load(Ordering::SeqCst));
                        }
                        Err(_) => std::thread::sleep(Duration::from_millis(5)),
                    }
                }
            })
        };
        Self {
            port,
            mode,
            stop,
            thread: Some(thread),
        }
    }
    fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }
}

impl Drop for Stub {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn answer(mut stream: TcpStream, mode: u8) -> io::Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    let mut head = Vec::new();
    let mut chunk = [0u8; 1024];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        head.extend_from_slice(&chunk[..n]);
    }
    let text = String::from_utf8_lossy(&head);
    let path = text.split_whitespace().nth(1).unwrap_or("/").to_owned();
    let (status, body) = match (mode, path.as_str()) {
        (MODE_OLLAMA, "/api/version") => ("200 OK", r#"{"version":"0.30.0"}"#),
        (MODE_OLLAMA, "/api/tags") => ("200 OK", r#"{"models":[]}"#),
        _ => ("404 Not Found", "404 page not found"),
    };
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )?;
    stream.flush()
}

/// The default host's port is held by another program, so the supervisor moves the shared client to a private port
/// (§7.1) and tries to spawn there; the spawn fails. Later the other program is gone and an Ollama answers on the
/// configured port, and the user clicks Check again (`retry_now` = "re-probe now"). The supervisor only ever probes
/// the private port from then on, so the running Ollama is never adopted and the client stays pointed at a port
/// where nothing listens. (Same root cause: after our private-port server is reaped by the tray, the re-probe that
/// should find the tray's server on 11434 looks at the private port instead.)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn review_after_a_private_port_fallback_retry_still_probes_the_configured_host() {
    let stub = Stub::start(MODE_OTHER);
    let configured = stub.url();
    let host_cfg = ResolvedHost {
        base_url: configured.clone(),
        bind: Some(format!("127.0.0.1:{}", stub.port)),
        // Only a Default host may fall back (it is 127.0.0.1:11434 in production; an ephemeral port here, so the
        // user's own Ollama is never contacted).
        source: HostSource::Default,
    };
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = HostConfig::new(host_cfg, dir.path().join("ollama-serve.log"));
    cfg.poll_interval = Duration::from_millis(50);
    cfg.probe_timeout = Duration::from_secs(2);
    cfg.tray_wait = Duration::from_millis(500);
    cfg.readiness_timeout = Duration::from_secs(5);

    let client = OllamaClient::new(&configured).unwrap();
    let real = HostDeps::real(client.clone());
    let deps = HostDeps {
        prober: real.prober,
        spawner: Arc::new(FailingSpawner),
        scan: Arc::new(Scan { real_ports: true }),
    };
    let host = HostHandle::start(
        cfg,
        deps,
        KillSwitch::new(),
        &tokio::runtime::Handle::current(),
    );
    let state = wait_for(&host, Duration::from_secs(10), "Unreachable", |s| {
        matches!(s, HostState::Unreachable { .. })
    })
    .await;
    assert!(format!("{state:?}").contains("blocked"), "{state:?}");
    assert_ne!(client.base_url(), configured, "fell back to a private port");

    // The other program is gone and an Ollama now answers on the configured port.
    stub.mode.store(MODE_OLLAMA, Ordering::SeqCst);
    host.retry_now().await;
    let adopted = tokio::time::timeout(
        Duration::from_secs(10),
        host.watch()
            .wait_for(|s| matches!(s, HostState::External { .. })),
    )
    .await
    .is_ok();
    assert!(
        adopted,
        "the Ollama answering on the configured host {configured} was never probed; state {:?}, client at {}",
        host.state(),
        client.base_url()
    );
    assert_eq!(client.base_url(), configured);
    host.begin_shutdown();
}
