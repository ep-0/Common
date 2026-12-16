//! FakeOllama's HTTP handlers and the tasks that stream its NDJSON replies.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt as _, LengthLimitError, Limited};
use hyper::body::Incoming;
use hyper::{Method, Request, Response, StatusCode};
use serde_json::{Map, Value, json};
use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::state::{self, Limits, LoadOpts, MustWait, Need, Speeds, State, Use};
use super::{FakeModel, ScriptedReply, Shared};
use crate::http::{self, AbortConnection, FakeBody, HandlerResult};
use crate::wire::{self, KeepAlive};

/// The largest request body FakeOllama accepts (a runaway client under test answers 413 instead of filling memory;
/// every accepted body is kept in `requests()`).
const MAX_BODY: usize = 64 << 20;

/// Ollama's runner error for a prompt longer than the context when `truncate` is false.
const OVERFLOW: &str = "the input length exceeds the context length";
/// What `/api/pull` streams for a name the registry does not know.
const PULL_MISSING: &str = "pull model manifest: file does not exist";
/// Content streamed before a scripted mid-stream error.
const PARTIAL: &str = "Partial reply before the error ";
/// Content cycled for `DisconnectAfter`.
const FILLER: &str = "This reply stops before it is done ";
/// Native embedding width (qwen3-embedding:0.6b); `dimensions` truncates it (MRL) and re-normalizes.
const NATIVE_DIMS: usize = 1024;
/// Pause between `/api/pull` progress lines.
const PULL_LINE: Duration = Duration::from_millis(2);

type Resp = Response<FakeBody>;

pub(super) async fn handle(
    shared: Arc<Shared>,
    req: Request<Incoming>,
    epoch: CancellationToken,
) -> HandlerResult {
    let method = req.method().clone();
    let path = req.uri().path().to_owned();
    let model_work = matches!(
        path.as_str(),
        "/api/chat" | "/api/generate" | "/api/embed" | "/api/pull"
    );
    let bytes = match Limited::new(req.into_body(), MAX_BODY).collect().await {
        Ok(collected) => collected.to_bytes(),
        Err(e) if e.downcast_ref::<LengthLimitError>().is_some() => {
            tracing::warn!("FakeOllama: refusing a {path} body over {MAX_BODY} bytes");
            let message = format!("request body larger than {MAX_BODY} bytes");
            return Ok(http::json_error(StatusCode::PAYLOAD_TOO_LARGE, &message));
        }
        Err(e) => {
            let message = format!("reading the request body: {e}");
            return Ok(http::json_error(StatusCode::BAD_REQUEST, &message));
        }
    };
    let body = parse_body(&bytes);
    let now = Instant::now();
    let (index, ready_at) = {
        let mut st = shared.lock();
        // Checked under the state lock: a request still arriving while the server goes away is not recorded.
        if epoch.is_cancelled() {
            return Err(AbortConnection);
        }
        let index = st.record(&path, body.clone(), now);
        (index, st.discovery_until)
    };
    // From here on, a client that goes away before its reply is handed over has abandoned the request.
    let mut guard = AbandonGuard {
        shared: Arc::clone(&shared),
        epoch: epoch.clone(),
        armed: model_work,
    };
    if ready_at > now {
        tokio::time::sleep_until(ready_at).await;
    }
    let result = route(&shared, &method, &path, index, &body, &epoch).await;
    guard.armed = false;
    result
}

fn parse_body(bytes: &[u8]) -> Value {
    if bytes.iter().all(u8::is_ascii_whitespace) {
        return Value::Null;
    }
    serde_json::from_slice(bytes)
        .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(bytes).into_owned()))
}

async fn route(
    shared: &Arc<Shared>,
    method: &Method,
    path: &str,
    index: usize,
    body: &Value,
    epoch: &CancellationToken,
) -> HandlerResult {
    let get = *method == Method::GET || *method == Method::HEAD;
    let post = *method == Method::POST;
    let resp = match path {
        "/" if get => http::full(StatusCode::OK, http::TEXT, "Ollama is running"),
        "/api/version" if get => {
            http::json(StatusCode::OK, &json!({ "version": shared.script.version }))
        }
        "/api/tags" if get => tags(shared),
        "/api/ps" if get => ps(shared),
        "/api/show" if post => show(shared, body),
        "/api/chat" if post => return generate(shared, index, body, Endpoint::Chat, epoch).await,
        "/api/generate" if post => {
            return generate(shared, index, body, Endpoint::Generate, epoch).await;
        }
        "/api/embed" if post => return embed(shared, index, body, epoch).await,
        "/api/pull" if post => pull(shared, body, epoch),
        "/" | "/api/version" | "/api/tags" | "/api/ps" | "/api/show" | "/api/chat"
        | "/api/generate" | "/api/embed" | "/api/pull" => {
            http::json_error(StatusCode::METHOD_NOT_ALLOWED, "method not allowed")
        }
        _ => http::full(StatusCode::NOT_FOUND, http::TEXT, "404 page not found"),
    };
    Ok(resp)
}

/// Counts a model request the client abandoned before its reply was handed over (during the discovery wait or a
/// scripted delay). Cuts made by the fake itself (its epoch is cancelled) are not counted.
struct AbandonGuard {
    shared: Arc<Shared>,
    epoch: CancellationToken,
    armed: bool,
}

impl Drop for AbandonGuard {
    fn drop(&mut self) {
        if self.armed && !self.epoch.is_cancelled() {
            self.shared.disconnects.fetch_add(1, Ordering::SeqCst);
        }
    }
}

/// Marks a model as generating until dropped (busy decode speeds of other models).
struct ActivityGuard {
    shared: Arc<Shared>,
    model: String,
}

impl ActivityGuard {
    fn begin(shared: &Arc<Shared>, model: &str, now: Instant) -> Self {
        shared.lock().begin_activity(model, now);
        Self {
            shared: Arc::clone(shared),
            model: model.to_owned(),
        }
    }
}

impl Drop for ActivityGuard {
    fn drop(&mut self) {
        self.shared.lock().end_activity(&self.model, Instant::now());
    }
}

/// Holds one resident copy busy (Ollama's `refCount`) from scheduling until its generation ends (the last token, an
/// error, or the client going away), so it is neither purged nor evicted meanwhile. Dropping it releases the copy and
/// wakes loads waiting for room.
struct BusyGuard {
    shared: Arc<Shared>,
    model: String,
    load_id: u64,
}

impl Drop for BusyGuard {
    fn drop(&mut self) {
        let idle = self
            .shared
            .lock()
            .release(&self.model, self.load_id, Instant::now());
        if idle {
            self.shared.idle.notify_waiters();
        }
    }
}

/// Which part of Ollama's scheduler a scheduling step may use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// Only a usable resident copy (requests for a loaded model bypass the load queue).
    Resident,
    /// Load or reload, evicting idle models; may have to wait for a busy one.
    Load,
}

/// The result of one scheduling step.
enum Step<T> {
    Done(T),
    /// `Mode::Resident` found no usable copy: go through the load queue.
    Queue,
    /// `Mode::Load` must wait until a busy model goes idle.
    Wait,
}

/// Runs `step` like Ollama's scheduler: first against the resident copies only (a request for a loaded, compatible
/// model is served at once), then in the FIFO load queue, where it is retried each time a busy model goes idle. While
/// the head of the queue waits for room, later loads queue behind it ("waiting for pending requests to complete and
/// unload to occur"); requests for loaded models still bypass it.
async fn schedule<T>(shared: &Shared, mut step: impl FnMut(Mode) -> Step<T>) -> T {
    match step(Mode::Resident) {
        Step::Done(t) => return t,
        Step::Queue | Step::Wait => {}
    }
    let _turn = shared.load_queue.lock().await;
    loop {
        // Registered before the step, so an idle notification between the step and the await is not lost.
        let notified = shared.idle.notified();
        let mut notified = std::pin::pin!(notified);
        notified.as_mut().enable();
        match step(Mode::Load) {
            Step::Done(t) => return t,
            Step::Queue | Step::Wait => notified.await,
        }
    }
}

/// Claims a resident copy for `need`: the fast path in `Mode::Resident`, a (re)load in `Mode::Load`.
fn claim(st: &mut State, index: usize, need: Need<'_>, mode: Mode, limits: Limits) -> Step<Use> {
    let now = Instant::now();
    match mode {
        Mode::Resident => st
            .use_resident(index, need, now)
            .map_or(Step::Queue, Step::Done),
        Mode::Load => match st.use_model(index, need, limits, now) {
            Ok(used) => Step::Done(used),
            Err(MustWait) => Step::Wait,
        },
    }
}

fn model_name(body: &Value) -> Option<String> {
    body.get("model")
        .or_else(|| body.get("name"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn bad_request(message: &str) -> Resp {
    http::json_error(StatusCode::BAD_REQUEST, message)
}

fn not_found(model: &str) -> Resp {
    http::json_error(StatusCode::NOT_FOUND, &format!("model '{model}' not found"))
}

fn secs_to_ns(secs: f64) -> u64 {
    // `as` saturates; NaN becomes 0.
    (secs * 1e9).round() as u64
}

fn tags(shared: &Shared) -> Resp {
    let st = shared.lock();
    let modified_at = wire::local_time_in(Some(Duration::ZERO));
    let models: Vec<Value> = st
        .installed
        .iter()
        .map(|m| {
            json!({
                "name": m.name,
                "model": m.name,
                "modified_at": modified_at,
                "size": m.size,
                "digest": wire::digest_hex(&m.name),
                "details": state::details_json(&m.name, Some(m), true),
                "capabilities": m.capabilities,
            })
        })
        .collect();
    http::json(StatusCode::OK, &json!({ "models": models }))
}

fn ps(shared: &Shared) -> Resp {
    let now = Instant::now();
    let mut st = shared.lock();
    st.purge(now);
    let models = st.ps(now);
    http::json(StatusCode::OK, &json!({ "models": models }))
}

fn show(shared: &Shared, body: &Value) -> Resp {
    let Some(name) = model_name(body) else {
        return bad_request("model is required");
    };
    let Some(model) = shared.lock().model_info(&name) else {
        return not_found(&name);
    };
    let family = state::family(&name);
    let embedding = state::is_embedding(&name, Some(&model));
    let mut model_info = Map::new();
    model_info.insert("general.architecture".into(), json!(family));
    model_info.insert(
        format!("{family}.context_length"),
        json!(state::context_length_of(&name, Some(&model))),
    );
    model_info.insert(
        format!("{family}.embedding_length"),
        json!(state::embedding_length_of(&name, Some(&model))),
    );
    let parameters = if embedding {
        ""
    } else {
        "temperature 1\ntop_k 20\ntop_p 0.95\npresence_penalty 1.5"
    };
    let mut out = Map::new();
    out.insert("license".into(), json!("FakeOllama test model"));
    out.insert(
        "modelfile".into(),
        json!(format!(
            "# Modelfile generated by \"ollama show\"\nFROM {name}\n"
        )),
    );
    out.insert("parameters".into(), json!(parameters));
    out.insert("template".into(), json!("{{ .Prompt }}"));
    out.insert(
        "details".into(),
        state::details_json(&name, Some(&model), false),
    );
    out.insert("model_info".into(), Value::Object(model_info));
    out.insert("capabilities".into(), json!(model.capabilities));
    out.insert(
        "modified_at".into(),
        json!(wire::local_time_in(Some(Duration::ZERO))),
    );
    out.insert("requires".into(), json!("0.30.0"));
    if !model.thinking_values.is_empty() {
        out.insert(
            "thinking".into(),
            json!({ "values": model.thinking_values, "default": true }),
        );
    }
    http::json(StatusCode::OK, &Value::Object(out))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Endpoint {
    Chat,
    Generate,
}

/// A parsed `/api/chat` or `/api/generate` request.
struct GenRequest {
    endpoint: Endpoint,
    model: String,
    /// The rendered prompt (Qwen chat-template style), for token estimates and the prefix cache.
    prompt: String,
    /// Where the scripted reply's prompt id is looked for.
    haystack: String,
    /// No messages (chat) or no prompt (generate): a load or unload request.
    load_only: bool,
    stream: bool,
    think: Option<Value>,
    has_format: bool,
    opts: LoadOpts,
    keep_alive: Option<KeepAlive>,
    truncate: bool,
    num_predict: Option<usize>,
}

fn parse_gen(endpoint: Endpoint, body: &Value) -> Result<GenRequest, Resp> {
    let Some(model) = model_name(body) else {
        return Err(bad_request("model is required"));
    };
    let keep_alive = wire::parse_keep_alive(body.get("keep_alive").unwrap_or(&Value::Null))
        .map_err(|e| bad_request(&e))?;
    let (prompt, haystack, load_only) = match endpoint {
        Endpoint::Chat => {
            let messages = match body.get("messages") {
                None | Some(Value::Null) => &[][..],
                Some(Value::Array(a)) => a.as_slice(),
                Some(_) => return Err(bad_request("messages must be an array")),
            };
            let mut prompt = String::new();
            let mut haystack = String::new();
            for m in messages {
                let role = m.get("role").and_then(Value::as_str).unwrap_or("user");
                let content = m.get("content").and_then(Value::as_str).unwrap_or_default();
                prompt.push_str(&format!("<|im_start|>{role}\n{content}<|im_end|>\n"));
                if role == "system" {
                    haystack.push_str(content);
                    haystack.push('\n');
                }
            }
            prompt.push_str("<|im_start|>assistant\n");
            (prompt, haystack, messages.is_empty())
        }
        Endpoint::Generate => {
            let user = body
                .get("prompt")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let system = body
                .get("system")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let mut prompt = String::new();
            if !system.is_empty() {
                prompt.push_str(&format!("<|im_start|>system\n{system}<|im_end|>\n"));
            }
            prompt.push_str(&format!(
                "<|im_start|>user\n{user}<|im_end|>\n<|im_start|>assistant\n"
            ));
            (prompt, format!("{system}\n{user}"), user.is_empty())
        }
    };
    let think = body.get("think").filter(|v| !v.is_null()).cloned();
    if think
        .as_ref()
        .is_some_and(|t| !(t.is_boolean() || t.is_string()))
    {
        return Err(bad_request(
            "think must be a boolean or string; supported values: [false,true]",
        ));
    }
    let options = body.get("options");
    let num_predict = options
        .and_then(|o| o.get("num_predict"))
        .and_then(Value::as_i64)
        .filter(|n| *n > 0)
        .and_then(|n| usize::try_from(n).ok());
    Ok(GenRequest {
        endpoint,
        model,
        prompt,
        haystack,
        load_only,
        stream: body.get("stream").and_then(Value::as_bool).unwrap_or(true),
        think,
        has_format: body.get("format").is_some_and(|f| !f.is_null()),
        opts: LoadOpts::from_options(options),
        keep_alive,
        truncate: body
            .get("truncate")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        num_predict,
    })
}

/// How a scripted reply ends.
#[derive(Clone, Debug, PartialEq, Eq)]
enum End {
    Done(&'static str),
    Error(String),
    /// The response ends without a `done` line.
    Cut,
}

/// Everything needed to answer one generation request.
struct Plan {
    endpoint: Endpoint,
    model: String,
    stream: bool,
    thinking: Vec<String>,
    content: Vec<String>,
    end: End,
    /// `Connection: close` (the server goes away after this response).
    close: bool,
    prompt_tokens: u32,
    cached_tokens: u32,
    load_ns: u64,
    speeds: Speeds,
    tokens_per_s: Option<f64>,
}

impl Plan {
    /// `None` for [`ScriptedReply::ContextOverflow`].
    fn new(g: &GenRequest, reply: ScriptedReply, tokens_per_s: f32) -> Option<Self> {
        let (thinking, content, end, close) = match reply {
            ScriptedReply::Content(text) => (
                Vec::new(),
                wire::split_tokens(&text),
                End::Done("stop"),
                false,
            ),
            ScriptedReply::WithThinking { thinking, content } => (
                wire::split_tokens(&thinking),
                wire::split_tokens(&content),
                End::Done("stop"),
                false,
            ),
            ScriptedReply::Length(text) => (
                Vec::new(),
                wire::split_tokens(&text),
                End::Done("length"),
                false,
            ),
            ScriptedReply::MidStreamError(message) => (
                Vec::new(),
                wire::split_tokens(PARTIAL),
                End::Error(message),
                false,
            ),
            ScriptedReply::DisconnectAfter(n) => {
                let filler: Vec<String> = wire::split_tokens(FILLER)
                    .into_iter()
                    .cycle()
                    .take(n)
                    .collect();
                (Vec::new(), filler, End::Cut, true)
            }
            ScriptedReply::ContextOverflow => return None,
            // pick_reply never hands out a Delay; answer like an unmatched request.
            ScriptedReply::Delay(_) => (
                Vec::new(),
                wire::split_tokens("OK"),
                End::Done("stop"),
                false,
            ),
        };
        let mut plan = Self {
            endpoint: g.endpoint,
            model: g.model.clone(),
            stream: g.stream,
            thinking,
            content,
            end,
            close,
            prompt_tokens: 0,
            cached_tokens: 0,
            load_ns: 0,
            speeds: Speeds {
                decode: 1.0,
                decode_busy: 1.0,
                prefill: 1.0,
            },
            tokens_per_s: Some(f64::from(tokens_per_s)).filter(|t| t.is_finite() && *t > 0.0),
        };
        if let (Some(limit), End::Done(_)) = (g.num_predict, &plan.end)
            && plan.thinking.len() + plan.content.len() > limit
        {
            plan.thinking.truncate(limit);
            plan.content.truncate(limit - plan.thinking.len());
            plan.end = End::Done("length");
        }
        Some(plan)
    }

    /// What the runner evaluates after the prompt (its prefix cache then holds prompt + this).
    fn generated_text(&self) -> String {
        if self.thinking.is_empty() {
            self.content.concat()
        } else {
            format!(
                "<think>\n{}\n</think>\n\n{}",
                self.thinking.concat(),
                self.content.concat()
            )
        }
    }

    fn chunk(&self, thinking: bool, piece: &str) -> Value {
        let created_at = wire::created_at();
        match (self.endpoint, thinking) {
            (Endpoint::Chat, false) => json!({
                "model": self.model, "created_at": created_at,
                "message": { "role": "assistant", "content": piece }, "done": false,
            }),
            (Endpoint::Chat, true) => json!({
                "model": self.model, "created_at": created_at,
                "message": { "role": "assistant", "content": "", "thinking": piece }, "done": false,
            }),
            (Endpoint::Generate, false) => json!({
                "model": self.model, "created_at": created_at, "response": piece, "done": false,
            }),
            (Endpoint::Generate, true) => json!({
                "model": self.model, "created_at": created_at, "response": "", "thinking": piece, "done": false,
            }),
        }
    }

    /// The `done` object; `full` carries the whole text (a `stream: false` answer).
    fn done(&self, reason: &str, busy: bool, full: bool) -> Value {
        let decode = if busy {
            self.speeds.decode_busy
        } else {
            self.speeds.decode
        };
        let eval_count = self.thinking.len() + self.content.len();
        #[expect(clippy::cast_precision_loss, reason = "token counts are small")]
        let eval_ns = secs_to_ns(eval_count as f64 / decode);
        let evaluated = self.prompt_tokens.saturating_sub(self.cached_tokens).max(1);
        let prompt_ns = secs_to_ns(f64::from(evaluated) / self.speeds.prefill);
        let total = self
            .load_ns
            .saturating_add(prompt_ns)
            .saturating_add(eval_ns)
            .saturating_add(1_000_000);
        let content = if full {
            self.content.concat()
        } else {
            String::new()
        };
        let mut out = Map::new();
        out.insert("model".into(), json!(self.model));
        out.insert("created_at".into(), json!(wire::created_at()));
        match self.endpoint {
            Endpoint::Chat => {
                let mut message = Map::new();
                message.insert("role".into(), json!("assistant"));
                message.insert("content".into(), json!(content));
                if full && !self.thinking.is_empty() {
                    message.insert("thinking".into(), json!(self.thinking.concat()));
                }
                out.insert("message".into(), Value::Object(message));
            }
            Endpoint::Generate => {
                out.insert("response".into(), json!(content));
                if full && !self.thinking.is_empty() {
                    out.insert("thinking".into(), json!(self.thinking.concat()));
                }
            }
        }
        out.insert("done".into(), json!(true));
        out.insert("done_reason".into(), json!(reason));
        out.insert("total_duration".into(), json!(total));
        out.insert("load_duration".into(), json!(self.load_ns));
        out.insert("prompt_eval_count".into(), json!(self.prompt_tokens));
        out.insert("prompt_eval_cached_count".into(), json!(self.cached_tokens));
        out.insert("prompt_eval_duration".into(), json!(prompt_ns));
        out.insert("eval_count".into(), json!(eval_count));
        out.insert("eval_duration".into(), json!(eval_ns));
        Value::Object(out)
    }
}

/// A load-only or unload answer: one JSON object without durations (Ollama's handlers answer these directly).
fn done_only(g: &GenRequest, reason: &str) -> Resp {
    let created_at = wire::created_at();
    let v = match g.endpoint {
        Endpoint::Chat => json!({
            "model": g.model, "created_at": created_at,
            "message": { "role": "assistant", "content": "" }, "done": true, "done_reason": reason,
        }),
        Endpoint::Generate => json!({
            "model": g.model, "created_at": created_at, "response": "", "done": true, "done_reason": reason,
        }),
    };
    http::json(StatusCode::OK, &v)
}

enum Decision {
    Respond(Resp),
    /// The reply plan, the scripted delay before it, and the resident copy (`load_id`) now busy with it.
    Generate(Plan, Duration, u64),
    /// The server went away while the request was being scheduled.
    Abort,
}

async fn generate(
    shared: &Arc<Shared>,
    index: usize,
    body: &Value,
    endpoint: Endpoint,
    epoch: &CancellationToken,
) -> HandlerResult {
    let g = match parse_gen(endpoint, body) {
        Ok(g) => g,
        Err(resp) => return Ok(resp),
    };
    if g.load_only && g.keep_alive.is_some_and(KeepAlive::is_unload) {
        return expire(shared, index, &g, epoch);
    }
    let decision = schedule(shared, |mode| decide(shared, index, &g, mode, epoch)).await;
    match decision {
        Decision::Respond(resp) => Ok(resp),
        Decision::Abort => Err(AbortConnection),
        Decision::Generate(plan, delay, load_id) => {
            let busy = BusyGuard {
                shared: Arc::clone(shared),
                model: g.model.clone(),
                load_id,
            };
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
            respond(shared, plan, epoch, busy).await
        }
    }
}

/// "Expire the runner": a load-only request with `keep_alive: 0`. Like Ollama 0.40.22's chat and generate handlers,
/// this is answered right after the model lookup, before any capability or `think` check and outside the load queue,
/// so an embedding-only model unloads through `/api/generate` too. A busy model leaves once its requests end.
fn expire(
    shared: &Shared,
    index: usize,
    g: &GenRequest,
    epoch: &CancellationToken,
) -> HandlerResult {
    {
        let mut st = shared.lock();
        if epoch.is_cancelled() {
            return Err(AbortConnection);
        }
        st.purge(Instant::now());
        if st.model_info(&g.model).is_none() {
            return Ok(not_found(&g.model));
        }
        st.unload(index, &g.model);
    }
    shared.idle.notify_waiters();
    Ok(done_only(g, "unload"))
}

/// One scheduling step of a generation request (under the lock, no awaits).
fn decide(
    shared: &Shared,
    index: usize,
    g: &GenRequest,
    mode: Mode,
    epoch: &CancellationToken,
) -> Step<Decision> {
    let script = &shared.script;
    let mut st = shared.lock();
    // Checked under the state lock, which `set_available(false)` takes after cancelling the epoch: a request cut by
    // the server going away never loads a model into the restarted server.
    if epoch.is_cancelled() {
        return Step::Done(Decision::Abort);
    }
    st.purge(Instant::now());
    let Some(info) = st.model_info(&g.model) else {
        return Step::Done(Decision::Respond(not_found(&g.model)));
    };
    if let Some(problem) = capability_problem(g, &info) {
        return Step::Done(Decision::Respond(bad_request(&problem)));
    }
    let need = Need {
        name: &g.model,
        opts: g.opts,
        keep_alive: g.keep_alive,
    };
    let used = match claim(&mut st, index, need, mode, Limits::of(script)) {
        Step::Done(used) => used,
        Step::Queue => return Step::Queue,
        Step::Wait => return Step::Wait,
    };
    if g.load_only {
        return Step::Done(Decision::Respond(done_only(g, "load")));
    }
    let prompt_tokens = wire::estimate_tokens(&g.prompt);
    if !g.truncate && prompt_tokens > used.context_length {
        return Step::Done(Decision::Respond(bad_request(OVERFLOW)));
    }
    let (delay, reply) = st.pick_reply(script, &g.haystack);
    let reply = reply.unwrap_or_else(|| {
        ScriptedReply::Content(if g.has_format { "{}" } else { "OK" }.to_owned())
    });
    let Some(mut plan) = Plan::new(g, reply, script.tokens_per_s) else {
        return Step::Done(Decision::Respond(bad_request(OVERFLOW)));
    };
    let after = format!("{}{}", g.prompt, plan.generated_text());
    let generated = u32::try_from(plan.thinking.len() + plan.content.len()).unwrap_or(u32::MAX);
    let after_tokens = prompt_tokens.saturating_add(generated);
    let cached = st.swap_cache(&g.model, used.load_id, &g.prompt, after, after_tokens);
    plan.prompt_tokens = prompt_tokens;
    plan.cached_tokens = if script.prefix_cache {
        cached.min(prompt_tokens.saturating_sub(1))
    } else {
        0
    };
    plan.load_ns = used.load_ns;
    plan.speeds = st.speeds(&g.model, used.context_length, script.tokens_per_s);
    // Busy from here until the reply ends (the caller's BusyGuard releases it).
    st.hold(&g.model, used.load_id);
    Step::Done(Decision::Generate(plan, delay, used.load_id))
}

/// Ollama refuses chat with a model that cannot complete, and thinking with one that cannot think. Models scripted
/// without capabilities accept everything.
fn capability_problem(g: &GenRequest, model: &FakeModel) -> Option<String> {
    if model.capabilities.is_empty() {
        return None;
    }
    let has = |c: &str| model.capabilities.iter().any(|x| x == c);
    if !has("completion") {
        let what = match g.endpoint {
            Endpoint::Chat => "chat",
            Endpoint::Generate => "generate",
        };
        return Some(format!("\"{}\" does not support {what}", g.model));
    }
    let wants_thinking = match &g.think {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => !matches!(s.as_str(), "false" | "off" | "none"),
        _ => false,
    };
    (wants_thinking && !has("thinking"))
        .then(|| format!("\"{}\" does not support thinking", g.model))
}

/// Answers a scheduled generation request; `busy` keeps its model busy until the reply is complete.
async fn respond(
    shared: &Arc<Shared>,
    plan: Plan,
    epoch: &CancellationToken,
    busy: BusyGuard,
) -> HandlerResult {
    if plan.stream {
        let (resp, tx) = http::streamed(http::NDJSON, plan.close);
        tokio::spawn(stream_reply(
            Arc::clone(shared),
            plan,
            tx,
            epoch.clone(),
            busy,
        ));
        return Ok(resp);
    }
    // stream: false: take as long as the stream would, then answer at once (busy until then).
    let _busy = busy;
    let start = Instant::now();
    let _activity = ActivityGuard::begin(shared, &plan.model, start);
    let pieces = plan.thinking.len() + plan.content.len();
    if let Some(due) = due_at(start, pieces, plan.tokens_per_s) {
        tokio::time::sleep_until(due).await;
    }
    match &plan.end {
        End::Done(reason) => {
            let others = shared.lock().others_busy(&plan.model, start);
            Ok(http::json(StatusCode::OK, &plan.done(reason, others, true)))
        }
        End::Error(message) => Ok(http::json_error(StatusCode::INTERNAL_SERVER_ERROR, message)),
        End::Cut => Err(AbortConnection),
    }
}

/// When piece `i` of a stream paced at `tokens_per_s` is due (`None`: unpaced).
fn due_at(start: Instant, i: usize, tokens_per_s: Option<f64>) -> Option<Instant> {
    #[expect(clippy::cast_precision_loss, reason = "chunk indices are small")]
    let secs = i as f64 / tokens_per_s?;
    start.checked_add(Duration::try_from_secs_f64(secs).ok()?)
}

/// Waits until `due`; false if the client went away (or the server was cut) meanwhile.
async fn wait_due(
    due: Option<Instant>,
    tx: &mpsc::Sender<Bytes>,
    epoch: &CancellationToken,
) -> bool {
    match due {
        Some(due) if due > Instant::now() => tokio::select! {
            () = tokio::time::sleep_until(due) => !tx.is_closed(),
            () = tx.closed() => false,
            () = epoch.cancelled() => false,
        },
        _ => !tx.is_closed() && !epoch.is_cancelled(),
    }
}

async fn send_line(tx: &mpsc::Sender<Bytes>, value: &Value) -> bool {
    let mut line = value.to_string();
    line.push('\n');
    tx.send(Bytes::from(line)).await.is_ok()
}

async fn stream_reply(
    shared: Arc<Shared>,
    plan: Plan,
    tx: mpsc::Sender<Bytes>,
    epoch: CancellationToken,
    busy: BusyGuard,
) {
    let start = Instant::now();
    let activity = ActivityGuard::begin(&shared, &plan.model, start);
    let pieces = plan
        .thinking
        .iter()
        .map(|p| (true, p))
        .chain(plan.content.iter().map(|p| (false, p)));
    let mut gone = false;
    for (i, (thinking, piece)) in pieces.enumerate() {
        if !wait_due(due_at(start, i, plan.tokens_per_s), &tx, &epoch).await
            || !send_line(&tx, &plan.chunk(thinking, piece)).await
        {
            gone = true;
            break;
        }
    }
    let last = if gone {
        None
    } else {
        match &plan.end {
            End::Done(reason) => {
                let others = shared.lock().others_busy(&plan.model, start);
                Some(plan.done(reason, others, false))
            }
            End::Error(message) => Some(json!({ "error": message })),
            End::Cut => None,
        }
    };
    // The generation is over: the model goes idle before the final line (or the end of the body) goes out, so a
    // client that has seen the reply end always finds it idle.
    drop(busy);
    if let Some(last) = last {
        gone = !send_line(&tx, &last).await;
    }
    drop(activity);
    if gone && !epoch.is_cancelled() {
        shared.disconnects.fetch_add(1, Ordering::SeqCst);
    }
}

async fn embed(
    shared: &Shared,
    index: usize,
    body: &Value,
    epoch: &CancellationToken,
) -> HandlerResult {
    let req = match parse_embed(body) {
        Ok(req) => req,
        Err(resp) => return Ok(resp),
    };
    match schedule(shared, |mode| embed_step(shared, index, &req, mode, epoch)).await {
        Some(resp) => Ok(resp),
        None => Err(AbortConnection),
    }
}

/// A parsed `/api/embed` request.
struct EmbedRequest {
    model: String,
    inputs: Vec<String>,
    keep_alive: Option<KeepAlive>,
    truncate: bool,
    dims: usize,
    opts: LoadOpts,
}

fn parse_embed(body: &Value) -> Result<EmbedRequest, Resp> {
    let Some(model) = model_name(body) else {
        return Err(bad_request("model is required"));
    };
    let inputs: Vec<String> = match body.get("input") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::String(s)) => vec![s.clone()],
        Some(Value::Array(items)) => {
            let texts: Option<Vec<String>> = items
                .iter()
                .map(|v| v.as_str().map(str::to_owned))
                .collect();
            match texts {
                Some(t) => t,
                None => return Err(bad_request("invalid input type")),
            }
        }
        Some(_) => return Err(bad_request("invalid input type")),
    };
    let keep_alive = wire::parse_keep_alive(body.get("keep_alive").unwrap_or(&Value::Null))
        .map_err(|e| bad_request(&e))?;
    Ok(EmbedRequest {
        model,
        inputs,
        keep_alive,
        truncate: body
            .get("truncate")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        dims: body
            .get("dimensions")
            .and_then(Value::as_u64)
            .and_then(|d| usize::try_from(d).ok())
            .unwrap_or(NATIVE_DIMS),
        opts: LoadOpts::from_options(body.get("options")),
    })
}

/// One scheduling step of an embed request (under the lock). Ollama's EmbedHandler has no unload branch and no
/// capability check: `keep_alive: 0` loads, embeds, then unloads. `None`: the server went away meanwhile.
fn embed_step(
    shared: &Shared,
    index: usize,
    req: &EmbedRequest,
    mode: Mode,
    epoch: &CancellationToken,
) -> Step<Option<Resp>> {
    let now = Instant::now();
    let mut st = shared.lock();
    if epoch.is_cancelled() {
        return Step::Done(None);
    }
    st.purge(now);
    if st.model_info(&req.model).is_none() {
        return Step::Done(Some(not_found(&req.model)));
    }
    let need = Need {
        name: &req.model,
        opts: req.opts,
        keep_alive: req.keep_alive,
    };
    let used = match claim(&mut st, index, need, mode, Limits::of(&shared.script)) {
        Step::Done(used) => used,
        Step::Queue => return Step::Queue,
        Step::Wait => return Step::Wait,
    };
    let tokens: Vec<u32> = req
        .inputs
        .iter()
        .map(|t| wire::estimate_tokens(t))
        .collect();
    if !req.truncate && tokens.iter().any(|t| *t > used.context_length) {
        return Step::Done(Some(bad_request(OVERFLOW)));
    }
    st.begin_activity(&req.model, now);
    st.end_activity(&req.model, now);
    let speeds = st.speeds(&req.model, used.context_length, shared.script.tokens_per_s);
    // The embedding is computed at once, so the model is never busy; a `keep_alive: 0` copy leaves now.
    st.hold(&req.model, used.load_id);
    let idle = st.release(&req.model, used.load_id, now);
    drop(st);
    if idle {
        shared.idle.notify_waiters();
    }
    let prompt_tokens = tokens.iter().copied().fold(0_u32, u32::saturating_add);
    let embeddings: Vec<Vec<f32>> = req
        .inputs
        .iter()
        .map(|t| embedding(&req.model, t, req.dims))
        .collect();
    let prompt_ns = secs_to_ns(f64::from(prompt_tokens) / speeds.prefill);
    Step::Done(Some(http::json(
        StatusCode::OK,
        &json!({
            "model": req.model,
            "embeddings": embeddings,
            "total_duration": used.load_ns.saturating_add(prompt_ns).saturating_add(1_000_000),
            "load_duration": used.load_ns,
            "prompt_eval_count": prompt_tokens,
        }),
    )))
}

/// A deterministic unit vector for `text`: the sum of one hash-seeded random vector per lowercased word (so texts
/// sharing words are similar and identical bags of words are identical), cut to `dims` (Matryoshka style: a shorter
/// vector is a prefix of the longer one, re-normalized) and L2-normalized.
pub(super) fn embedding(model: &str, text: &str, dims: usize) -> Vec<f32> {
    let mut acc = vec![0.0_f64; NATIVE_DIMS];
    let mut add = |seed: &str| {
        let mut state = wire::fnv1a(format!("{model}\u{0}{seed}").as_bytes());
        for a in &mut acc {
            #[expect(clippy::cast_precision_loss, reason = "uniform noise in [-1, 1]")]
            let unit = wire::splitmix64(&mut state) as f64 / u64::MAX as f64;
            *a += unit.mul_add(2.0, -1.0);
        }
    };
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    if words.is_empty() {
        add(text);
    } else {
        for w in &words {
            add(w);
        }
    }
    acc.truncate(dims.clamp(1, NATIVE_DIMS));
    let norm = acc.iter().map(|x| x * x).sum::<f64>().sqrt();
    if norm > 0.0 {
        #[expect(clippy::cast_possible_truncation, reason = "f32 vectors on the wire")]
        acc.iter().map(|x| (x / norm) as f32).collect()
    } else {
        let mut v = vec![0.0_f32; acc.len()];
        if let Some(first) = v.first_mut() {
            *first = 1.0;
        }
        v
    }
}

fn pull(shared: &Arc<Shared>, body: &Value, epoch: &CancellationToken) -> Resp {
    let Some(name) = model_name(body) else {
        return bad_request("model is required");
    };
    let stream = body.get("stream").and_then(Value::as_bool).unwrap_or(true);
    let target = {
        let st = shared.lock();
        match st.installed_model(&name) {
            Some(m) => Some((m.clone(), true)),
            None => st
                .registry
                .iter()
                .find(|m| m.name == name)
                .map(|m| (m.clone(), false)),
        }
    };
    if !stream {
        return match target {
            Some((model, _)) => {
                install(shared, &model);
                http::json(StatusCode::OK, &json!({ "status": "success" }))
            }
            None => http::json_error(StatusCode::INTERNAL_SERVER_ERROR, PULL_MISSING),
        };
    }
    let (resp, tx) = http::streamed(http::NDJSON, false);
    tokio::spawn(stream_pull(Arc::clone(shared), target, tx, epoch.clone()));
    resp
}

/// The blobs of a model: weights, template and params (`sha256:` digests, sizes summing to the model's size).
fn layers(model: &FakeModel) -> Vec<(String, u64)> {
    let digest = |i: u32| {
        format!(
            "sha256:{}",
            wire::digest_hex(&format!("{}#{i}", model.name))
        )
    };
    vec![
        (digest(0), model.size.saturating_sub(2_000).max(1)),
        (digest(1), 1_400),
        (digest(2), 600),
    ]
}

fn install(shared: &Shared, model: &FakeModel) {
    let mut st = shared.lock();
    for (digest, total) in layers(model) {
        st.pulled.insert(digest, total);
    }
    if st.installed_model(&model.name).is_none() {
        st.installed.push(model.clone());
    }
}

/// Paced sender of `/api/pull` lines.
struct PullLines<'a> {
    tx: &'a mpsc::Sender<Bytes>,
    epoch: &'a CancellationToken,
    start: Instant,
    sent: u32,
}

impl PullLines<'_> {
    async fn send(&mut self, value: &Value) -> bool {
        let due = self.start.checked_add(PULL_LINE * self.sent);
        self.sent += 1;
        wait_due(due, self.tx, self.epoch).await && send_line(self.tx, value).await
    }
}

async fn stream_pull(
    shared: Arc<Shared>,
    target: Option<(FakeModel, bool)>,
    tx: mpsc::Sender<Bytes>,
    epoch: CancellationToken,
) {
    let mut lines = PullLines {
        tx: &tx,
        epoch: &epoch,
        start: Instant::now(),
        sent: 0,
    };
    let completed = pull_lines(&shared, target, &mut lines).await;
    if !completed && !epoch.is_cancelled() {
        shared.disconnects.fetch_add(1, Ordering::SeqCst);
    }
}

/// Sends every line of one pull; false if the client went away first.
async fn pull_lines(
    shared: &Shared,
    target: Option<(FakeModel, bool)>,
    lines: &mut PullLines<'_>,
) -> bool {
    if !lines.send(&json!({ "status": "pulling manifest" })).await {
        return false;
    }
    let Some((model, installed)) = target else {
        return lines.send(&json!({ "error": PULL_MISSING })).await;
    };
    for (digest, total) in layers(&model) {
        let short: String = digest.chars().skip("sha256:".len()).take(12).collect();
        let status = format!("pulling {short}");
        let from = if installed {
            total
        } else {
            shared
                .lock()
                .pulled
                .get(&digest)
                .copied()
                .unwrap_or(0)
                .min(total)
        };
        if from == 0
            && !lines
                .send(&json!({ "status": status, "digest": digest, "total": total }))
                .await
        {
            return false;
        }
        let steps: u64 = if total - from > 1_000_000 { 8 } else { 1 };
        for k in 1..=steps {
            let done = from
                + (total - from) / steps * k
                + if k == steps {
                    (total - from) % steps
                } else {
                    0
                };
            let line =
                json!({ "status": status, "digest": digest, "total": total, "completed": done });
            if !lines.send(&line).await {
                return false;
            }
            shared.lock().pulled.insert(digest.clone(), done);
        }
    }
    for status in ["verifying sha256 digest", "writing manifest"] {
        if !lines.send(&json!({ "status": status })).await {
            return false;
        }
    }
    install(shared, &model);
    lines.send(&json!({ "status": "success" })).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embeddings_are_deterministic_unit_vectors() {
        let a = embedding("m", "The quick brown fox", 1024);
        let b = embedding("m", "the QUICK brown fox!", 1024);
        assert_eq!(a.len(), 1024);
        assert_eq!(a, b);
        let norm: f32 = a.iter().map(|x| x * x).sum::<f32>().sqrt();
        assert!((norm - 1.0).abs() < 1e-4);
        let short = embedding("m", "The quick brown fox", 512);
        assert_eq!(short.len(), 512);
        // Matryoshka: the 512-d vector points the same way as the 1024-d prefix.
        let prefix_norm: f32 = a[..512].iter().map(|x| x * x).sum::<f32>().sqrt();
        for (s, p) in short.iter().zip(&a[..512]) {
            assert!((s - p / prefix_norm).abs() < 1e-4);
        }
        let dot = |x: &[f32], y: &[f32]| x.iter().zip(y).map(|(a, b)| a * b).sum::<f32>();
        let related = embedding("m", "the quick brown dog", 1024);
        let unrelated = embedding("m", "entirely different words here", 1024);
        assert!(dot(&a, &related) > 0.5);
        assert!(dot(&a, &unrelated).abs() < 0.2);
        assert_ne!(
            embedding("other-model", "The quick brown fox", 8),
            embedding("m", "The quick brown fox", 8)
        );
        assert_eq!(embedding("m", "", 4).len(), 4);
    }

    #[test]
    fn layers_sum_to_the_model_size() {
        let m = FakeModel {
            name: "x:1b".into(),
            size: 10_000_000,
            capabilities: vec![],
            thinking_values: vec![],
        };
        let l = layers(&m);
        assert_eq!(l.iter().map(|(_, s)| s).sum::<u64>(), 10_000_000);
        assert!(
            l.iter()
                .all(|(d, _)| d.starts_with("sha256:") && d.len() == 71)
        );
    }
}
