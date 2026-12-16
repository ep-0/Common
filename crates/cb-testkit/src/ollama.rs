//! FakeOllama: a hyper 1 server on 127.0.0.1:0 that imitates the Ollama HTTP API and records every request.
//! Its behaviour is documented on [`FakeOllama`].

mod serve;
mod state;

use std::fmt;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use futures::FutureExt as _;
use tokio::sync::Notify;
use tokio::time::Instant;

use crate::http::{Handler, Server};
use state::State;

/// A running fake Ollama server. Dropping it stops the server.
///
/// Implements `/api/version`, `/api/tags`, `/api/ps`, `/api/show`, `/api/chat` (NDJSON, scripted replies selected by
/// the `prompt_id` found in the system prompt, configurable tokens per second, mid-stream errors, `done_reason`
/// length, disconnect detection), `/api/embed` (deterministic hash-seeded unit vectors), `/api/pull` (scripted
/// progress) and `/api/generate` (load and unload) (§12).
///
/// FakeOllama reports `load_duration` > 1 s on the first request that "loads" a model (absent from its `/api/ps`
/// state, or resident with different load options, which it reloads like Ollama's needsReload) and a few ms
/// afterwards, and unloads on `keep_alive` 0, so "ours" tracking and the lifecycle gate are testable.
///
/// **Replies.** A chat (or generate) request is answered from the first `OllamaScript::replies` entry whose key occurs
/// in its system text (`system` messages; for `/api/generate` the `system` field and the prompt). The empty key
/// matches every request, so `("", ..)` placed last is a catch-all. Each entry's replies are served in order; leading
/// [`ScriptedReply::Delay`]s are added up and waited before the response headers (like Ollama, which sends nothing
/// until the first token); once the list is used up its last non-`Delay` reply repeats. A request no entry matches
/// gets `"{}"` when it has a `format`, else `"OK"`. Text is streamed in word-sized chunks, paced at
/// `tokens_per_s` (`0` or non-finite: unpaced); thinking streams before content. `options.num_predict` caps the
/// generated chunks (thinking included) and ends with `done_reason: "length"`. [`ScriptedReply::MidStreamError`]
/// streams a little content, then an `{"error"}` line under HTTP 200; [`ScriptedReply::DisconnectAfter`] sends that
/// many content chunks and ends the response cleanly without a `done` line (`Connection: close`: "EOF without
/// done"); [`ScriptedReply::ContextOverflow`] answers HTTP 400 `{"error":"the input length exceeds the context
/// length"}`, which is also the answer when `truncate: false` and the prompt estimate (4 characters per token)
/// exceeds the model's context. With `stream: false` the reply is one JSON object (a mid-stream error becomes HTTP
/// 500, a disconnect drops the connection without an answer).
///
/// **Loads.** A request naming a model that is not resident loads it; one naming a resident model whose load options
/// (`num_ctx`, `num_gpu`, `num_thread`, `draft_num_predict`, with Ollama's defaults filled in) differ reloads it. A
/// (re)load reports `load_duration` 1.5 s (or [`FakeFootprint::load_ms`]); a resident model reports 5.7 ms. Like
/// Ollama's handlers, load-only requests (`/api/chat` with no messages, `/api/generate` with no prompt) answer
/// `done_reason: "load"` **without** any duration fields. A load-only request with `keep_alive: 0` (a zero duration:
/// `"500ms"` is a short load, as in Ollama 0.40.22) answers `done_reason: "unload"` right after the model lookup,
/// before any capability or `think` check (so an embedding-only model unloads through `/api/generate` too), and the
/// model leaves at once, or as soon as its in-flight requests end. A loaded model's `/api/ps` entry has
/// `context_length = num_ctx` (default 4096), `size` = the model's size + 32 KiB per context token and
/// `size_vram = size`, or `0` with `num_gpu: 0`, unless a [`FakeFootprint`] scripts them. `expires_at` follows the
/// request's `keep_alive` (default 5 minutes; negative = about 292 years ahead), in Ollama's local-offset format with
/// 7 fractional digits. Like Ollama's expire timer it runs only while the model is idle: it restarts when the model's
/// last request ends, and expired models leave `/api/ps` lazily on tokio's clock.
///
/// **Scheduling, capacity and foreign models.** Like Ollama's scheduler, a model serving a request (streaming,
/// waiting out a scripted [`ScriptedReply::Delay`], or answering `stream: false`) is never purged or evicted. A
/// request for a resident model whose load options match is served at once. Requests that need a (re)load go through
/// one queue in arrival order: a reload waits for the old copy's requests to end; any load first makes room below
/// `max_loaded` (`0` = Ollama's automatic 3), then a GPU load makes room in `vram_bytes` among GPU models (and loads
/// partially offloaded when no GPU model is left to evict). Room is made from idle models first, least recently used
/// first (§4.17's LRU; Ollama 0.40.22 orders idle runners by shortest keep_alive, then name); when only busy models
/// are in the way, the least recently used one is marked to leave once idle and the load (and every load queued
/// behind it) waits until then. Models put in place by [`FakeOllama::set_loaded`] with `foreign: true` belong to
/// "another client": every request that names one is recorded in [`FakeOllama::foreign_evictions`]
/// ([`EvictionKind::KeepAliveZero`] for `keep_alive: 0`, else [`EvictionKind::Reload`]; Ollama reloads it unless the
/// request matches its context length and GPU placement), and so is every capacity or VRAM eviction of one
/// ([`EvictionKind::LruOrVram`], when it actually leaves).
///
/// **Thinking.** `think: true` (or a level) for a model whose capabilities lack `thinking` answers 400, like Ollama.
/// A value missing from the model's `thinking_values` is accepted silently, as Ollama does; use
/// [`crate::assert_think_values`] to catch it.
///
/// **Request bodies** over 64 MiB answer 413 and are not recorded.
///
/// **Metrics.** `prompt_eval_count` estimates the rendered prompt (Qwen chat template) at 4 characters per token and
/// `eval_count` is the number of streamed chunks. With `prefix_cache`, `prompt_eval_cached_count` is the previous
/// prompt plus reply of the same resident copy when the new prompt extends them (a multi-turn dialogue), else their
/// common prefix at 4 characters per token, never the whole prompt; without it, 0. A (re)load empties the cache.
/// Durations follow the decode speed (`tokens_per_s`, or the footprint's; the footprint's busy speed while another
/// model generates or embeds) and the prefill speed (the footprint's, or 50 times the decode speed).
///
/// **Embeddings.** `/api/embed` returns one L2-normalized vector per input: the sum of hash-seeded random vectors of
/// its lowercased words (texts sharing words are similar, identical bags of words identical), 1024 dimensions cut to
/// `dimensions` like Matryoshka embeddings.
///
/// **Availability.** Requests wait until `gpu_discovery_delay` after start (and after the server comes back).
/// `set_available(false)` resets new connections, cuts the open ones (including requests waiting in the load queue)
/// and forgets every resident model (a server that comes back is a new process); a request cut that way changes
/// nothing afterwards. [`FakeOllama::disconnects`] counts model requests (chat, generate, embed, pull) the client
/// abandoned before their reply completed; cuts made by the fake itself are not counted.
///
/// **Pulls.** `/api/pull` streams Ollama's status lines with per-layer progress for a model of the registry
/// ([`FakeOllama::set_registry`]; by default qwen3.5:9b, qwen3.5:4b, qwen3-embedding:0.6b and qwen3.6:35b-a3b), after
/// which the model is installed; an installed model re-verifies at once; any other name streams
/// `{"error":"pull model manifest: file does not exist"}` under HTTP 200. A pull the client cancels resumes from the
/// bytes already sent.
pub struct FakeOllama {
    server: Server,
    shared: Arc<Shared>,
}

/// State shared by the handle and the request handlers.
struct Shared {
    script: OllamaScript,
    state: Mutex<State>,
    disconnects: AtomicU32,
    /// Ollama's pending-request queue: requests that need a (re)load are scheduled one at a time, in arrival order,
    /// and the head waits here while a busy model it must evict finishes.
    load_queue: tokio::sync::Mutex<()>,
    /// Signalled whenever a resident model goes idle or leaves, so a waiting load re-evaluates.
    idle: Notify,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl FakeOllama {
    /// Binds 127.0.0.1:0 and starts serving `script` on the current tokio runtime.
    ///
    /// # Panics
    /// If no loopback port can be bound.
    pub async fn start(script: OllamaScript) -> Self {
        let state = State::new(&script, Instant::now());
        let shared = Arc::new(Shared {
            script,
            state: Mutex::new(state),
            disconnects: AtomicU32::new(0),
            load_queue: tokio::sync::Mutex::new(()),
            idle: Notify::new(),
        });
        let for_handler = Arc::clone(&shared);
        let handler: Handler =
            Arc::new(move |req, epoch| serve::handle(Arc::clone(&for_handler), req, epoch).boxed());
        let server = Server::bind("FakeOllama", handler).await;
        Self { server, shared }
    }

    /// `http://127.0.0.1:<port>` (no trailing slash).
    #[must_use]
    pub fn base_url(&self) -> String {
        self.server.base_url()
    }

    /// Every request received so far, in arrival order, with full JSON bodies (for invariant and golden tests).
    #[must_use]
    pub fn requests(&self) -> Vec<RecordedRequest> {
        self.shared.lock().requests.clone()
    }

    /// Streams closed by the client before `done`.
    #[must_use]
    pub fn disconnects(&self) -> u32 {
        self.shared.disconnects.load(Ordering::SeqCst)
    }

    /// Replaces the resident-model state that drives `/api/ps` (`size`, `size_vram`); `foreign: true` entries model
    /// another client's models.
    pub fn set_loaded(&self, models: Vec<FakeLoaded>) {
        self.shared.lock().set_loaded(models);
        self.shared.idle.notify_waiters();
    }

    /// Simulates the server going away (`false`: connections refused or reset) and coming back (`true`).
    pub fn set_available(&self, up: bool) {
        if !self.server.link().set_up(up) {
            return;
        }
        // The epoch is cancelled before this lock is taken; handlers check it under the same lock, so nothing they do
        // survives `server_gone`.
        let mut state = self.shared.lock();
        if up {
            state.discovery_until = Instant::now() + self.shared.script.gpu_discovery_delay;
        } else {
            state.server_gone();
        }
        drop(state);
        self.shared.idle.notify_waiters();
    }

    /// Every request that unloaded, reloaded or evicted a foreign model: (request index, model, how).
    #[must_use]
    pub fn foreign_evictions(&self) -> Vec<(usize, String, EvictionKind)> {
        self.shared.lock().evictions.clone()
    }

    /// Additive (beyond §4.17): scripts the `/api/ps` footprint and the speeds of models per `num_ctx` (calibration,
    /// co-residency and spill tests). Replaces earlier footprints; applies to loads from now on.
    pub fn set_footprints(&self, footprints: Vec<FakeFootprint>) {
        self.shared.lock().footprints = footprints;
    }

    /// Additive: adds one resident model (or replaces the one with its name), leaving the others in place.
    pub fn add_loaded(&self, model: FakeLoaded) {
        self.shared.lock().add_loaded(model);
        self.shared.idle.notify_waiters();
    }

    /// Additive: removes a resident model, as if its client unloaded it or its keep_alive ran out.
    pub fn remove_loaded(&self, name: &str) {
        self.shared.lock().remove_loaded(name);
        self.shared.idle.notify_waiters();
    }

    /// Additive: the models `/api/pull` can download (replaces the default registry).
    pub fn set_registry(&self, models: Vec<FakeModel>) {
        self.shared.lock().registry = models;
    }
}

impl fmt::Debug for FakeOllama {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FakeOllama")
            .field("base_url", &self.base_url())
            .finish_non_exhaustive()
    }
}

/// What FakeOllama serves and how it behaves.
#[derive(Clone, Debug, PartialEq)]
pub struct OllamaScript {
    /// `/api/version`.
    pub version: String,
    /// Installed models (`/api/tags`, `/api/show`).
    pub models: Vec<FakeModel>,
    /// `(prompt_id found in the system prompt, replies served in order)`.
    pub replies: Vec<(String, Vec<ScriptedReply>)>,
    pub tokens_per_s: f32,
    /// Report `prompt_eval_cached_count` for repeated prefixes.
    pub prefix_cache: bool,
    /// Delay before the first request is answered (Ollama's GPU discovery at start-up).
    pub gpu_discovery_delay: Duration,
    /// Like `OLLAMA_MAX_LOADED_MODELS`; LRU eviction beyond it; default 3.
    pub max_loaded: u32,
    /// A GPU load evicts other GPU models that no longer fit.
    pub vram_bytes: u64,
}

impl Default for OllamaScript {
    /// Ollama 0.40.22 (the recommended version, §7.2), no models, no scripted replies, 1000 tok/s (fast tests), no
    /// prefix cache, no discovery delay, 3 loaded models at most, 8 GiB of VRAM (the target PC's RTX 4060 Ti).
    fn default() -> Self {
        Self {
            version: "0.40.22".to_owned(),
            models: Vec::new(),
            replies: Vec::new(),
            tokens_per_s: 1000.0,
            prefix_cache: false,
            gpu_discovery_delay: Duration::ZERO,
            max_loaded: 3,
            vram_bytes: 8 * 1024 * 1024 * 1024,
        }
    }
}

/// One scripted `/api/chat` reply.
#[derive(Clone, Debug, PartialEq)]
pub enum ScriptedReply {
    /// Streamed content, then `done_reason: "stop"`.
    Content(String),
    WithThinking {
        thinking: String,
        content: String,
    },
    /// Streamed content, then `done_reason: "length"`.
    Length(String),
    /// An `{"error": ..}` line in the middle of the stream.
    MidStreamError(String),
    /// Closes the connection after this many chunks.
    DisconnectAfter(usize),
    /// The context-overflow error Ollama returns with `truncate: false`.
    ContextOverflow,
    /// Waits before replying (preemption and timeout tests).
    Delay(Duration),
}

/// An installed model (`/api/tags`, `/api/show`).
#[derive(Clone, Debug, PartialEq)]
pub struct FakeModel {
    pub name: String,
    pub size: u64,
    /// `completion`, `thinking`, `embedding`, ...
    pub capabilities: Vec<String>,
    /// `/api/show` `thinking.values` (booleans for qwen3.5 and qwen3.6).
    pub thinking_values: Vec<serde_json::Value>,
}

/// A resident model (`/api/ps`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FakeLoaded {
    pub name: String,
    pub size: u64,
    pub size_vram: u64,
    pub context_length: u32,
    /// `None` = now + keep_alive of the last request; a far-future date = keep_alive -1.
    pub expires_at: Option<String>,
    /// true = loaded by "another client" (set_loaded), with load options unknown to us: ANY request naming it, a
    /// keep_alive:0 for it, or a load that evicts it (max_loaded, vram_bytes) is recorded as a foreign eviction.
    pub foreign: bool,
}

/// How a foreign model was disturbed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EvictionKind {
    /// A `keep_alive: 0` request named it.
    KeepAliveZero,
    /// A request named it (its load options are unknown to us, so Ollama may reload it).
    Reload,
    /// Another load pushed it out (`max_loaded` LRU or `vram_bytes`).
    LruOrVram,
}

/// One request FakeOllama received.
#[derive(Clone, Debug, PartialEq)]
pub struct RecordedRequest {
    /// `/api/chat`, `/api/embed`, ...
    pub path: String,
    /// The full JSON body (`Value::Null` for a GET).
    pub body: serde_json::Value,
    /// Arrival time on tokio's clock, so paused-time tests see virtual time.
    pub at: Instant,
}

/// Additive (beyond §4.17): the scripted `/api/ps` footprint and speeds of one model at one `num_ctx`, for
/// calibration (§7.3), co-residency, spill and NUM_PARALLEL-inflation tests (§12).
///
/// `num_ctx: 0` applies to every context of `model` without an exact entry. `size: 0` keeps the default footprint
/// (the model's size + 32 KiB per context token, entirely on the GPU) and scripts only speeds and load time. A
/// `num_gpu: 0` load always reports `size_vram: 0`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FakeFootprint {
    pub model: String,
    pub num_ctx: u32,
    /// `/api/ps` `size` once loaded at this context.
    pub size: u64,
    /// `/api/ps` `size_vram` for a GPU load (less if other GPU models leave less VRAM free).
    pub size_vram: u64,
    /// `size_vram` while any other model is resident too (a co-residency ratio drop); `None` = unchanged.
    pub size_vram_shared: Option<u64>,
    /// Decode speed in the reply metrics; `None` = `OllamaScript::tokens_per_s`.
    pub decode_tok_s: Option<f32>,
    /// Decode speed while another model generates or embeds during the reply (busy CPU lanes); `None` = unchanged.
    pub decode_tok_s_busy: Option<f32>,
    /// Prefill speed; `None` = 50 times the decode speed.
    pub prefill_tok_s: Option<f32>,
    /// `load_duration` of a (re)load in milliseconds; `None` = 1500.
    pub load_ms: Option<u64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_script_matches_the_documented_values() {
        let s = OllamaScript::default();
        assert_eq!(s.max_loaded, 3);
        assert_eq!(s.vram_bytes, 8 * 1024 * 1024 * 1024);
        assert!(s.models.is_empty() && s.replies.is_empty());
    }

    #[test]
    fn handles_are_send_and_sync() {
        fn check<T: Send + Sync>() {}
        check::<FakeOllama>();
        check::<RecordedRequest>();
    }
}
