//! Test seams for the supervisor: a scripted "machine" ([`World`]) behind a mock [`Prober`], [`Spawner`] and
//! [`ProcessScan`]. Everything runs on tokio's paused clock: a spawned child answers on its bind address once its
//! `ready_after` has elapsed, exits when its `exit_after` elapses or its Job is terminated (`KillTarget::Fake`), and
//! an "external" server answers on whatever authority the test puts it on.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cb_ollama::{ModelInfo, OllamaClient, OllamaError};
use cb_types::HostState;
use futures::future::BoxFuture;
use tempfile::TempDir;
use tokio::time::Instant;

use crate::resolve::authority;
use crate::{
    HostConfig, HostDeps, HostHandle, KillSwitch, KillTarget, ModelsDirHint, Prober, ProcessScan,
    ResolvedHost, ServerChild, Spawner, resolve_host, retarget,
};

pub(crate) const EXTERNAL_VERSION: &str = "0.30.0";
pub(crate) const OWNED_VERSION: &str = "0.30.1";

/// How a spawned child behaves.
#[derive(Debug, Clone)]
pub(crate) struct ChildSpec {
    /// It answers `/api/version` this long after the spawn.
    pub ready_after: Duration,
    /// It exits by itself this long after the spawn.
    pub exit_after: Option<Duration>,
    pub exit_code: i32,
    /// Written to the serve log at spawn.
    pub log: String,
    /// The spawn itself fails.
    pub fail_spawn: bool,
    /// Its Job does not empty when terminated (a process stuck in a driver call): only `exit_after` or an external
    /// kill ends it. It never answers once terminated.
    pub ignores_kill: bool,
}

impl Default for ChildSpec {
    fn default() -> Self {
        Self {
            ready_after: Duration::from_secs(1),
            exit_after: None,
            exit_code: 1,
            log: String::new(),
            fail_spawn: false,
            ignores_kill: false,
        }
    }
}

/// One child the mock spawner started.
#[derive(Debug)]
pub(crate) struct ChildRecord {
    pub bind: String,
    pub models_dir: Option<String>,
    pub spawned_at: Instant,
    pub spec: ChildSpec,
    /// Terminations of its Job (the KillSwitch and the supervisor's deliberate kills).
    pub kills: Arc<AtomicU32>,
    /// Killed by someone else (the tray's reapServers, a crash).
    pub killed_externally: bool,
}

impl ChildRecord {
    fn exited(&self, now: Instant) -> bool {
        self.killed_externally
            || (self.kill_count() > 0 && !self.spec.ignores_kill)
            || self
                .spec
                .exit_after
                .is_some_and(|after| now >= self.spawned_at + after)
    }

    fn answers(&self, now: Instant) -> bool {
        !self.exited(now)
            && self.kill_count() == 0
            && now >= self.spawned_at + self.spec.ready_after
    }

    pub fn kill_count(&self) -> u32 {
        self.kills.load(Ordering::SeqCst)
    }
}

/// One `Spawner::spawn` call.
#[derive(Debug, Clone)]
pub(crate) struct SpawnCall {
    pub exe: PathBuf,
    pub env: Vec<(String, String)>,
    pub log: PathBuf,
}

impl SpawnCall {
    pub fn var(&self, key: &str) -> Option<&str> {
        self.env
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Debug)]
pub(crate) struct WorldState {
    /// A server that is not ours: (authority, version).
    pub external: Option<(String, String)>,
    pub external_models: Vec<String>,
    /// The external server's next probes time out (it is still discovering GPUs) instead of answering.
    pub slow_external: u32,
    pub children: Vec<ChildRecord>,
    /// Specs for the next spawns, in order; then `default_spec`.
    pub script: VecDeque<ChildSpec>,
    pub default_spec: ChildSpec,
    /// Models a child of ours lists, by its `OLLAMA_MODELS` ("" = the default folder).
    pub models_by_dir: HashMap<String, Vec<String>>,
    pub tray_running: bool,
    pub tray_installed: bool,
    pub installer_running: bool,
    pub exe: Option<PathBuf>,
    pub hint: ModelsDirHint,
    /// Binds another program holds.
    pub held: HashSet<String>,
    pub free_port: Option<u16>,
    /// The supervisor's next `try_wait` calls panic (after releasing this lock).
    pub panics_left: u32,
    pub probes: u32,
    pub tags_calls: u32,
    pub locate_calls: u32,
    pub locate_overrides: Vec<Option<PathBuf>>,
    pub spawns: Vec<SpawnCall>,
}

#[derive(Debug)]
pub(crate) struct World {
    state: Mutex<WorldState>,
}

impl World {
    pub fn new() -> Arc<Self> {
        Arc::new(World {
            state: Mutex::new(WorldState {
                external: None,
                external_models: vec!["qwen3.5:9b".to_owned()],
                slow_external: 0,
                children: Vec::new(),
                script: VecDeque::new(),
                default_spec: ChildSpec::default(),
                models_by_dir: HashMap::from([(String::new(), vec!["qwen3.5:9b".to_owned()])]),
                tray_running: false,
                tray_installed: false,
                installer_running: false,
                exe: Some(PathBuf::from(r"C:\Ollama\ollama.exe")),
                hint: ModelsDirHint::Default { has_models: true },
                held: HashSet::new(),
                free_port: Some(54_321),
                panics_left: 0,
                probes: 0,
                tags_calls: 0,
                locate_calls: 0,
                locate_overrides: Vec::new(),
                spawns: Vec::new(),
            }),
        })
    }

    pub fn lock(&self) -> MutexGuard<'_, WorldState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn set_external(&self, authority: &str, version: &str) {
        self.lock().external = Some((authority.to_owned(), version.to_owned()));
    }

    pub fn clear_external(&self) {
        self.lock().external = None;
    }

    pub fn push_spec(&self, spec: ChildSpec) {
        self.lock().script.push_back(spec);
    }

    pub fn spawn_count(&self) -> usize {
        self.lock().spawns.len()
    }

    pub fn spawn(&self, index: usize) -> SpawnCall {
        self.lock().spawns[index].clone()
    }

    pub fn kills(&self, index: usize) -> u32 {
        self.lock().children[index].kill_count()
    }

    pub fn total_kills(&self) -> u32 {
        self.lock()
            .children
            .iter()
            .map(ChildRecord::kill_count)
            .sum()
    }

    pub fn probes(&self) -> u32 {
        self.lock().probes
    }

    /// The tray's reapServers (or a crash) kills child `index`.
    pub fn kill_externally(&self, index: usize) {
        self.lock().children[index].killed_externally = true;
    }

    fn version(&self, url: &str) -> Result<String, OllamaError> {
        let now = Instant::now();
        let wanted = authority(url);
        let mut state = self.lock();
        state.probes += 1;
        let external = state
            .external
            .as_ref()
            .filter(|(at, _)| at == wanted)
            .map(|(_, version)| version.clone());
        if let Some(version) = external {
            if state.slow_external > 0 {
                state.slow_external -= 1;
                return Err(OllamaError::Timeout);
            }
            return Ok(version);
        }
        if state
            .children
            .iter()
            .any(|c| c.bind == wanted && c.answers(now))
        {
            return Ok(OWNED_VERSION.to_owned());
        }
        Err(OllamaError::Connect(format!(
            "{wanted}: connection refused"
        )))
    }

    fn tags(&self, url: &str) -> Result<Vec<ModelInfo>, OllamaError> {
        let now = Instant::now();
        let wanted = authority(url);
        let mut state = self.lock();
        state.tags_calls += 1;
        let names = if state.external.as_ref().is_some_and(|(at, _)| at == wanted) {
            state.external_models.clone()
        } else if let Some(child) = state
            .children
            .iter()
            .rev()
            .find(|c| c.bind == wanted && c.answers(now))
        {
            let dir = child.models_dir.clone().unwrap_or_default();
            state.models_by_dir.get(&dir).cloned().unwrap_or_default()
        } else {
            return Err(OllamaError::Connect(format!(
                "{wanted}: connection refused"
            )));
        };
        Ok(names.into_iter().map(model).collect())
    }
}

fn model(name: String) -> ModelInfo {
    ModelInfo {
        name,
        digest: "sha256:00".to_owned(),
        size: 1,
        family: "qwen3".to_owned(),
        parameter_size: "9B".to_owned(),
        quantization: "Q4_K_M".to_owned(),
        context_length: Some(32_768),
        capabilities: vec!["completion".to_owned()],
    }
}

/// Answers for whatever the shared client points at.
pub(crate) struct MockProber {
    world: Arc<World>,
    client: OllamaClient,
}

impl Prober for MockProber {
    fn version(&self, _timeout: Duration) -> BoxFuture<'static, Result<String, OllamaError>> {
        let world = Arc::clone(&self.world);
        let url = self.client.base_url();
        Box::pin(async move { world.version(&url) })
    }

    fn tags(&self) -> BoxFuture<'static, Result<Vec<ModelInfo>, OllamaError>> {
        let world = Arc::clone(&self.world);
        let url = self.client.base_url();
        Box::pin(async move { world.tags(&url) })
    }
}

pub(crate) struct MockSpawner {
    world: Arc<World>,
}

impl Spawner for MockSpawner {
    fn spawn(
        &self,
        exe: &Path,
        env: &[(String, String)],
        log: &Path,
    ) -> io::Result<(Box<dyn ServerChild>, KillTarget)> {
        let mut state = self.world.lock();
        let call = SpawnCall {
            exe: exe.to_path_buf(),
            env: env.to_vec(),
            log: log.to_path_buf(),
        };
        let spec = state
            .script
            .pop_front()
            .unwrap_or_else(|| state.default_spec.clone());
        state.spawns.push(call.clone());
        if spec.fail_spawn {
            return Err(io::Error::other("CreateProcess failed (scripted)"));
        }
        if let Some(dir) = log.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(log, &spec.log)?;
        let kills = Arc::new(AtomicU32::new(0));
        let index = state.children.len();
        state.children.push(ChildRecord {
            bind: call.var("OLLAMA_HOST").unwrap_or_default().to_owned(),
            models_dir: call.var("OLLAMA_MODELS").map(str::to_owned),
            spawned_at: Instant::now(),
            spec,
            kills: Arc::clone(&kills),
            killed_externally: false,
        });
        let child = MockChild {
            world: Arc::clone(&self.world),
            index,
        };
        Ok((Box::new(child), KillTarget::Fake(kills)))
    }
}

pub(crate) struct MockChild {
    world: Arc<World>,
    index: usize,
}

pub(crate) fn pid_of(index: usize) -> u32 {
    4000 + u32::try_from(index).unwrap()
}

impl ServerChild for MockChild {
    fn pid(&self) -> u32 {
        pid_of(self.index)
    }

    fn try_wait(&mut self) -> io::Result<Option<i32>> {
        let now = Instant::now();
        let mut state = self.world.lock();
        if state.panics_left > 0 {
            state.panics_left -= 1;
            drop(state);
            panic!("injected supervisor panic");
        }
        let child = &state.children[self.index];
        Ok(child.exited(now).then_some(child.spec.exit_code))
    }
}

pub(crate) struct MockScan {
    world: Arc<World>,
}

impl ProcessScan for MockScan {
    fn tray_running(&self) -> bool {
        self.world.lock().tray_running
    }

    fn tray_installed(&self) -> bool {
        self.world.lock().tray_installed
    }

    fn installer_running(&self) -> bool {
        self.world.lock().installer_running
    }

    fn locate_exe(&self, override_: Option<&Path>) -> Option<PathBuf> {
        let mut state = self.world.lock();
        state.locate_calls += 1;
        state
            .locate_overrides
            .push(override_.map(Path::to_path_buf));
        state.exe.clone()
    }

    fn models_dir_hint(&self) -> ModelsDirHint {
        self.world.lock().hint.clone()
    }

    fn port_free(&self, bind: &str) -> bool {
        !self.world.lock().held.contains(bind)
    }

    fn free_loopback_port(&self) -> Option<u16> {
        self.world.lock().free_port
    }
}

/// A supervisor under test: its world, its shared client, its config and its kill switch.
pub(crate) struct Fixture {
    pub world: Arc<World>,
    pub client: OllamaClient,
    pub cfg: HostConfig,
    pub kill: KillSwitch,
    pub dir: TempDir,
}

impl Fixture {
    /// The default host (`http://127.0.0.1:11434`, `HostSource::Default`).
    pub fn new() -> Self {
        Self::with_host(resolve_host(None, None))
    }

    pub fn with_host(host: ResolvedHost) -> Self {
        let dir = tempfile::Builder::new()
            .prefix("cb host test ")
            .tempdir()
            .unwrap();
        let client = OllamaClient::new(&host.base_url).unwrap();
        let cfg = HostConfig::new(host, dir.path().join("logs").join("ollama-serve.log"));
        Self {
            world: World::new(),
            client,
            cfg,
            kill: KillSwitch::new(),
            dir,
        }
    }

    pub fn deps(&self) -> HostDeps {
        let prober: Arc<dyn Prober> = Arc::new(MockProber {
            world: Arc::clone(&self.world),
            client: self.client.clone(),
        });
        retarget::register(&prober, self.client.clone());
        HostDeps {
            prober,
            spawner: Arc::new(MockSpawner {
                world: Arc::clone(&self.world),
            }),
            scan: Arc::new(MockScan {
                world: Arc::clone(&self.world),
            }),
        }
    }

    /// Starts the supervisor on the test's runtime.
    pub fn start(&self) -> HostHandle {
        HostHandle::start(
            self.cfg.clone(),
            self.deps(),
            self.kill.clone(),
            &tokio::runtime::Handle::current(),
        )
    }
}

/// Waits (on the paused clock) until the state satisfies `pred`; panics with the last state after `within`.
pub(crate) async fn wait_state(
    host: &HostHandle,
    within: Duration,
    what: &str,
    pred: impl FnMut(&HostState) -> bool,
) -> HostState {
    let mut rx = host.watch();
    match tokio::time::timeout(within, rx.wait_for(pred)).await {
        Ok(Ok(state)) => state.clone(),
        Ok(Err(_)) => panic!("the state channel closed while waiting for {what}"),
        Err(_) => panic!("timed out waiting for {what}; state is {:?}", host.state()),
    }
}

pub(crate) fn is_owned(s: &HostState) -> bool {
    matches!(s, HostState::Owned { .. })
}

pub(crate) fn is_external(s: &HostState) -> bool {
    matches!(s, HostState::External { .. })
}

pub(crate) fn is_unreachable(s: &HostState) -> bool {
    matches!(s, HostState::Unreachable { .. })
}

pub(crate) fn unreachable_error(s: &HostState) -> String {
    match s {
        HostState::Unreachable { error } => error.clone(),
        other => panic!("expected Unreachable, got {other:?}"),
    }
}

/// Lets the supervisor run for `d` of paused time.
pub(crate) async fn run_for(d: Duration) {
    tokio::time::sleep(d).await;
}
