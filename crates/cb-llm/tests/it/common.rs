//! Shared harness: a FakeOllama, a scheduler over it, a test `ModelUseSink`, a `FakeAsker` and an audit log.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cb_llm::gate::FakeAsker;
use cb_llm::{GenRequest, LanePolicy, ModelProfiles, ModelUseSink, Scheduler};
use cb_ollama::OllamaClient;
use cb_testkit::{
    FakeFootprint, FakeLoaded, FakeModel, FakeOllama, OllamaScript, RecordedRequest,
    assert_no_unapproved_foreign_eviction, assert_ollama_invariants,
};
use cb_types::{
    ChatMessage, EmbedProfile, GpuBackgroundPolicy, HostState, JobOwner, Lane, LlmAuditRecord,
    ModelProfile, ModelRole, Priority, Sampling, TaskKind,
};
use tokio::sync::watch;

pub const P9B: &str = "qwen3.5:9b";
pub const F4B: &str = "qwen3.5:4b";
pub const EMB: &str = "qwen3-embedding:0.6b";
pub const DEEP: &str = "qwen3.6:35b-a3b";
pub const LLAMA: &str = "llama3:8b";
pub const GIB: u64 = 1024 * 1024 * 1024;

/// "Ours" tracking like `HostHandle`: per server instance, cleared on a takeover.
pub struct TestSink {
    instance: AtomicU64,
    ours: Mutex<HashMap<String, u64>>,
}

impl Default for TestSink {
    fn default() -> Self {
        Self {
            instance: AtomicU64::new(1),
            ours: Mutex::new(HashMap::new()),
        }
    }
}

impl TestSink {
    /// A new server instance (a takeover or a restart): nothing is ours any more.
    pub fn take_over(&self) {
        self.instance.fetch_add(1, Ordering::SeqCst);
        self.ours.lock().unwrap().clear();
    }

    pub fn ours(&self) -> Vec<String> {
        let instance = self.instance();
        let mut v: Vec<String> = self
            .ours
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, i)| **i == instance)
            .map(|(m, _)| m.clone())
            .collect();
        v.sort();
        v
    }
}

impl ModelUseSink for TestSink {
    fn instance(&self) -> u64 {
        self.instance.load(Ordering::SeqCst)
    }

    fn loaded_by_us(&self, model: &str, instance: u64) {
        if instance == self.instance() {
            self.ours.lock().unwrap().insert(model.to_owned(), instance);
        }
    }

    fn unloaded(&self, model: &str) {
        self.ours.lock().unwrap().remove(model);
    }

    fn is_ours(&self, model: &str) -> bool {
        self.ours.lock().unwrap().get(model) == Some(&self.instance())
    }
}

fn chat_model(name: &str, size: u64) -> FakeModel {
    FakeModel {
        name: name.to_owned(),
        size,
        capabilities: vec!["completion".into(), "thinking".into()],
        thinking_values: vec![serde_json::json!(true), serde_json::json!(false)],
    }
}

pub fn installed() -> Vec<FakeModel> {
    vec![
        chat_model(P9B, 6_600_000_000),
        chat_model(F4B, 3_400_000_000),
        FakeModel {
            name: EMB.to_owned(),
            size: 640_000_000,
            capabilities: vec!["embedding".into()],
            thinking_values: Vec::new(),
        },
        chat_model(DEEP, 23_000_000_000),
        FakeModel {
            name: LLAMA.to_owned(),
            size: 4_700_000_000,
            capabilities: vec!["completion".into()],
            thinking_values: Vec::new(),
        },
    ]
}

pub fn profiles() -> ModelProfiles {
    ModelProfiles {
        primary: ModelProfile::recommended_primary(),
        fast: ModelProfile::recommended_fast(),
        embed: Some(EmbedProfile::recommended()),
        deep: Some(ModelProfile::recommended_deep()),
    }
}

/// R7: both roles are the 4B with GPU load options.
pub fn r7_profiles() -> (ModelProfiles, LanePolicy) {
    let gpu_fast = ModelProfile {
        lane: Lane::Gpu,
        num_gpu: None,
        ..ModelProfile::recommended_fast()
    };
    (
        ModelProfiles {
            primary: gpu_fast.clone(),
            fast: gpu_fast,
            ..profiles()
        },
        LanePolicy {
            single_model_mode: true,
            ..policy()
        },
    )
}

pub fn policy() -> LanePolicy {
    LanePolicy {
        single_gpu_lane: false,
        pause_cpu_lane_during_dialogue: false,
        single_model_mode: false,
        fast_on_gpu: false,
        gpu_for_background: GpuBackgroundPolicy::Auto,
        gpu_reservation_secs: 120,
        allow_evict_foreign: None,
    }
}

pub fn sampling() -> Sampling {
    Sampling {
        temperature: 0.2,
        top_p: 0.9,
        top_k: 20,
        min_p: 0.0,
        presence_penalty: 0.0,
        repeat_penalty: 1.0,
        repeat_last_n: 64,
        num_predict: 256,
        seed: Some(7),
        stop: Vec::new(),
    }
}

/// A chat job whose system prompt carries `key` (FakeOllama picks its scripted reply by it).
pub fn job(task: TaskKind, priority: Priority, models: &[ModelRole], key: &str) -> GenRequest {
    GenRequest {
        task,
        priority,
        models: models.to_vec(),
        messages: vec![
            ChatMessage::system(format!("{key}: a test prompt.")),
            ChatMessage::user("Hello."),
        ],
        think: false,
        sampling: sampling(),
        format: None,
        family: "test",
        owner: JobOwner::System,
    }
}

pub fn turn(key: &str) -> GenRequest {
    job(
        TaskKind::DialogueTurn,
        Priority::Interactive,
        &[ModelRole::Primary],
        key,
    )
}

pub fn analyze(key: &str) -> GenRequest {
    job(
        TaskKind::Analyze,
        Priority::Background,
        &[ModelRole::Fast],
        key,
    )
}

/// A foreign resident model (another client's), on the GPU when `gpu`.
pub fn foreign(name: &str, gpu: bool) -> FakeLoaded {
    let size = installed()
        .into_iter()
        .find(|m| m.name == name)
        .map_or(1_000_000_000, |m| m.size + 4096 * 32 * 1024);
    FakeLoaded {
        name: name.to_owned(),
        size,
        size_vram: if gpu { size.min(7 * GIB) } else { 0 },
        context_length: 4096,
        expires_at: None,
        foreign: true,
    }
}

pub struct Setup {
    pub script: OllamaScript,
    pub profiles: ModelProfiles,
    pub policy: LanePolicy,
    pub asker: FakeAsker,
    pub loaded: Vec<FakeLoaded>,
    pub footprints: Vec<FakeFootprint>,
    pub host: HostState,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            script: OllamaScript {
                models: installed(),
                ..OllamaScript::default()
            },
            profiles: profiles(),
            policy: policy(),
            asker: FakeAsker::new(),
            loaded: Vec::new(),
            footprints: Vec::new(),
            host: HostState::External {
                version: "0.40.22".into(),
            },
        }
    }
}

pub struct H {
    pub fake: FakeOllama,
    pub sched: Scheduler,
    pub sink: Arc<TestSink>,
    pub asker: Arc<FakeAsker>,
    pub audit: Arc<Mutex<Vec<LlmAuditRecord>>>,
    pub host: watch::Sender<HostState>,
    pub ram: Arc<AtomicU64>,
}

pub async fn start(setup: Setup) -> H {
    let fake = FakeOllama::start(setup.script).await;
    if !setup.loaded.is_empty() {
        fake.set_loaded(setup.loaded);
    }
    if !setup.footprints.is_empty() {
        fake.set_footprints(setup.footprints);
    }
    let client = OllamaClient::new(&fake.base_url()).unwrap();
    let sink = Arc::new(TestSink::default());
    let asker = Arc::new(setup.asker);
    let audit = Arc::new(Mutex::new(Vec::new()));
    let (host, host_rx) = watch::channel(setup.host);
    let log = Arc::clone(&audit);
    let sched = Scheduler::new(
        client,
        setup.profiles,
        setup.policy,
        host_rx,
        Arc::clone(&sink) as Arc<dyn ModelUseSink>,
        Arc::clone(&asker) as Arc<dyn cb_llm::Asker>,
        Arc::new(move |r| log.lock().unwrap().push(r)),
        &tokio::runtime::Handle::current(),
    );
    let ram = Arc::new(AtomicU64::new(32 * GIB));
    let probe = Arc::clone(&ram);
    sched.set_free_ram_probe(Arc::new(move || probe.load(Ordering::SeqCst)));
    H {
        fake,
        sched,
        sink,
        asker,
        audit,
        host,
        ram,
    }
}

pub fn model_of(r: &RecordedRequest) -> Option<&str> {
    r.body.get("model").and_then(serde_json::Value::as_str)
}

pub fn is_unload(r: &RecordedRequest) -> bool {
    r.path == "/api/generate"
        && r.body
            .get("keep_alive")
            .is_some_and(|k| k.as_i64() == Some(0) || k.as_str() == Some("0"))
}

pub fn is_generating_chat(r: &RecordedRequest) -> bool {
    r.path == "/api/chat"
        && r.body
            .get("messages")
            .and_then(serde_json::Value::as_array)
            .is_some_and(|m| !m.is_empty())
}

/// The system text of a chat request.
pub fn system_of(r: &RecordedRequest) -> String {
    r.body
        .get("messages")
        .and_then(serde_json::Value::as_array)
        .and_then(|m| m.first())
        .and_then(|m| m.get("content"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

impl H {
    /// Every request that names `model` (chat, generate, embed).
    pub fn naming(&self, model: &str) -> Vec<RecordedRequest> {
        self.fake
            .requests()
            .into_iter()
            .filter(|r| model_of(r) == Some(model))
            .collect()
    }

    /// Every request that names any model.
    pub fn model_requests(&self) -> Vec<RecordedRequest> {
        self.fake
            .requests()
            .into_iter()
            .filter(|r| model_of(r).is_some())
            .collect()
    }

    pub fn unloads(&self) -> Vec<String> {
        self.fake
            .requests()
            .iter()
            .filter(|r| is_unload(r))
            .filter_map(|r| model_of(r).map(str::to_owned))
            .collect()
    }

    /// The §12 checks every FakeOllama test ends with, with the models the FakeAsker approved.
    pub fn check(&self) {
        self.check_with(&self.asker.approved());
    }

    pub fn check_with(&self, approved: &[String]) {
        let reqs = self.fake.requests();
        assert_ollama_invariants(&reqs);
        assert_no_unapproved_foreign_eviction(&self.fake.foreign_evictions(), approved);
    }

    pub fn status(&self) -> cb_llm::SchedulerStatus {
        self.sched.status().borrow().clone()
    }

    /// Waits (polling, up to `limit`) until the status satisfies `f`.
    pub async fn wait_status(
        &self,
        limit: Duration,
        f: impl Fn(&cb_llm::SchedulerStatus) -> bool,
    ) -> bool {
        let deadline = tokio::time::Instant::now() + limit;
        loop {
            if f(&self.status()) {
                return true;
            }
            if tokio::time::Instant::now() >= deadline {
                return false;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// Waits (polling, up to `limit`) until FakeOllama has recorded a request matching `f`.
    pub async fn wait_request(
        &self,
        limit: Duration,
        f: impl Fn(&RecordedRequest) -> bool,
    ) -> bool {
        let deadline = tokio::time::Instant::now() + limit;
        loop {
            if self.fake.requests().iter().any(&f) {
                return true;
            }
            if tokio::time::Instant::now() >= deadline {
                return false;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

/// A footprint at one context: `ratio` of `size` on the GPU, decoding at `tok_s`.
pub fn footprint(model: &str, num_ctx: u32, size: u64, ratio: f64, tok_s: f32) -> FakeFootprint {
    FakeFootprint {
        model: model.to_owned(),
        num_ctx,
        size,
        size_vram: (size as f64 * ratio).round() as u64,
        decode_tok_s: Some(tok_s),
        ..FakeFootprint::default()
    }
}

/// The recorded traffic, one line per request (for assertion messages).
pub fn dump(h: &H) -> String {
    let t0 = h.fake.requests().first().map(|r| r.at);
    h.fake
        .requests()
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let at = t0.map_or(0, |t| r.at.saturating_duration_since(t).as_millis());
            format!(
                "{i} +{at}ms {} {} ka={} sys={:?}\n",
                r.path,
                model_of(r).unwrap_or("-"),
                r.body
                    .get("keep_alive")
                    .map_or_else(String::new, ToString::to_string),
                system_of(r).chars().take(24).collect::<String>()
            )
        })
        .collect()
}

/// The index of the first generating chat request whose system prompt carries `key`.
pub fn first_chat_index(h: &H, key: &str) -> Option<usize> {
    h.fake
        .requests()
        .iter()
        .position(|r| is_generating_chat(r) && system_of(r).contains(key))
}
