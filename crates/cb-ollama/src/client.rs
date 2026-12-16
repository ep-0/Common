//! [`OllamaClient`]: one shared HTTP client and base URL for every Ollama endpoint.

use std::error::Error as StdError;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

use arc_swap::ArcSwap;
use futures::TryStreamExt as _;
use serde::Serialize;
use tokio_util::sync::CancellationToken;

use crate::{
    ChatRequest, ChatStream, DoneReason, EmbedRequest, KeepAlive, LoadOptions, ModelInfo,
    OllamaError, PullProgress, RawMetrics, RunningModel, ShowInfo, decode, stream,
};

/// Connect timeout for every request. The server is local; a slow first answer during GPU discovery (4.5 to 15 s) is a
/// read delay, which each call bounds separately.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
/// Whole-request limit of the metadata queries (`/api/tags`, `/api/ps`, `/api/show`). They answer in milliseconds,
/// but GPU discovery after a server start can hold every request for up to 15 s.
const QUERY_TIMEOUT: Duration = Duration::from_secs(30);
/// Safety net for [`OllamaClient::load`]: the Deep model takes about 30 s to load from a fast disk, much longer from a
/// slow one. Callers bound it more tightly by dropping the future.
const LOAD_TIMEOUT: Duration = Duration::from_secs(600);
/// Safety net for [`OllamaClient::embed`] (callers bound it more tightly with the token): a batch on the CPU embedder,
/// including its load, takes seconds to a few minutes.
const EMBED_TIMEOUT: Duration = Duration::from_secs(600);

/// The largest reply read for `/api/version`, `/api/ps`, a load or an unload (they are a few hundred bytes to a few KiB).
/// A longer reply is `Err(Decode)` instead of being buffered without bound.
const SMALL_REPLY_LIMIT: usize = 1024 * 1024;
/// The largest reply read for `/api/tags` and `/api/show` (a long model list; licenses and templates in `show`).
const LISTING_REPLY_LIMIT: usize = 8 * 1024 * 1024;
/// Bytes allowed per value of an embedding reply: Go writes a float32 in at most 15 characters ("-1.2345678e-05"),
/// plus a comma.
const EMBED_BYTES_PER_VALUE: usize = 32;
/// The vector length assumed when an embed request names no `dimensions`: above every embedding model in use
/// (qwen3-embedding:8b has 4096).
const EMBED_DIMS_FALLBACK: usize = 8192;
/// Room for the rest of an embed reply: the model name, metrics and whitespace.
const EMBED_REPLY_OVERHEAD: usize = 64 * 1024;

/// How much of an error reply's body is read for its message. The status is known from the head; the body only adds
/// Ollama's `{"error"}` text (a few hundred bytes, sent with the head).
const ERROR_BODY_LIMIT: usize = 8 * 1024;
/// How long an error reply's body is waited for: a body that stalls or never ends must not hold back the status.
const ERROR_BODY_TIMEOUT: Duration = Duration::from_secs(1);

/// Clone (an Arc inside): the same client is handed to `HostDeps::real` and `Scheduler::new`. Every clone shares one
/// base URL (ArcSwap), which only the host supervisor changes ([`OllamaClient::set_base_url`]) when it falls back to a
/// private port (§7.1).
///
/// Requests are never retried here (retry decisions belong to the caller, §8.10: a model request sent twice could load
/// a model twice), and nothing is logged above `debug` except a refused [`OllamaClient::set_base_url`] (`warn`); note
/// text never reaches a log line (§11).
///
/// Every reply is read with a size limit (and error replies with a time limit too), so a server that answers without
/// end cannot grow memory without bound. Chat, embed and load requests that would unload a model, keep it loaded
/// forever, load it without a chat (`chat_stream` with no messages) or carry `num_ctx` 0 are refused before anything is
/// sent (§7.4, §0.6), as a non-transient `Err(Decode("refused before sending: ..."))`.
#[derive(Clone)]
pub struct OllamaClient {
    inner: Arc<Inner>,
}

struct Inner {
    /// Built with `.no_proxy()` (reqwest 0.13 enables the system proxy by default), a 2 s connect timeout and no
    /// automatic retries.
    http: reqwest::Client,
    /// Without a trailing `/`.
    base_url: ArcSwap<String>,
}

impl fmt::Debug for OllamaClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OllamaClient")
            .field("base_url", &self.base_url())
            .finish_non_exhaustive()
    }
}

fn normalize(url: &str) -> String {
    url.trim().trim_end_matches('/').to_owned()
}

/// The normalized base URL (trimmed, without a trailing `/`) if requests can be sent to it: `http` or `https`, a host,
/// and no query or fragment (endpoint paths are appended to it). Anything else (for example `localhost:11434`, which
/// parses with the scheme `localhost`) would fail every request with an error that looks like "nothing is listening".
fn checked_base_url(url: &str) -> Result<String, String> {
    let base = normalize(url);
    let invalid = |why: &dyn fmt::Display| format!("invalid Ollama URL {base:?}: {why}");
    let parsed = reqwest::Url::parse(&base).map_err(|e| invalid(&e))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(invalid(&"the scheme must be http or https"));
    }
    if parsed.host_str().is_none_or(str::is_empty) {
        return Err(invalid(&"no host"));
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err(invalid(&"a base URL takes no query or fragment"));
    }
    Ok(base)
}

/// The body of a load request: an `/api/chat` without messages, carrying the profile's load options and keep-alive
/// (Ollama answers `done_reason: "load"` once the model is resident).
#[derive(Serialize)]
struct LoadBody<'a> {
    model: &'a str,
    messages: [(); 0],
    stream: bool,
    options: &'a LoadOptions,
    keep_alive: &'a KeepAlive,
}

/// The body of an unload request: `/api/generate` without a prompt and `keep_alive: 0`.
#[derive(Serialize)]
struct UnloadBody<'a> {
    model: &'a str,
    stream: bool,
    keep_alive: u8,
}

#[derive(Serialize)]
struct ShowBody<'a> {
    model: &'a str,
}

#[derive(Serialize)]
struct PullBody<'a> {
    model: &'a str,
    stream: bool,
}

impl OllamaClient {
    /// A client for `base_url` (for example `http://127.0.0.1:11434`). `Err(Connect)` if the URL is not an `http` or
    /// `https` URL with a host and without a query or fragment, or the HTTP client cannot be built. Sends nothing.
    pub fn new(base_url: &str) -> Result<Self, OllamaError> {
        let base_url = checked_base_url(base_url).map_err(OllamaError::Connect)?;
        let http = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(CONNECT_TIMEOUT)
            .retry(reqwest::retry::never())
            .build()
            .map_err(|e| OllamaError::Connect(error_chain(&e)))?;
        Ok(Self {
            inner: Arc::new(Inner {
                http,
                base_url: ArcSwap::from_pointee(base_url),
            }),
        })
    }

    /// The current base URL, shared by every clone.
    pub fn base_url(&self) -> String {
        self.inner.base_url.load().as_ref().clone()
    }

    /// Re-targets every clone. Called only by the host supervisor (private-port fallback, §7.1).
    ///
    /// A URL [`OllamaClient::new`] would refuse is ignored (with a `warn` log): every clone keeps the current URL.
    pub fn set_base_url(&self, url: &str) {
        match checked_base_url(url) {
            Ok(base) => self.inner.base_url.store(Arc::new(base)),
            Err(why) => tracing::warn!(
                current = %self.base_url(),
                "Ollama base URL not changed: {why}"
            ),
        }
    }

    /// `GET /api/version` with a per-request `timeout` (10 s or more: GPU discovery blocks requests after a spawn).
    ///
    /// `Err(Connect)` when nothing answers, `Err(Timeout)` when the server accepted the connection but did not answer
    /// in time, `Err(Decode)` when something other than Ollama answered.
    pub async fn version(&self, timeout: Duration) -> Result<String, OllamaError> {
        let body = self
            .get_bytes("/api/version", timeout, SMALL_REPLY_LIMIT)
            .await?;
        decode::version(&body)
    }

    /// `GET /api/tags`: installed models.
    pub async fn tags(&self) -> Result<Vec<ModelInfo>, OllamaError> {
        let body = self
            .get_bytes("/api/tags", QUERY_TIMEOUT, LISTING_REPLY_LIMIT)
            .await?;
        decode::tags(&body)
    }

    /// `GET /api/ps`: resident models.
    pub async fn ps(&self) -> Result<Vec<RunningModel>, OllamaError> {
        let body = self
            .get_bytes("/api/ps", QUERY_TIMEOUT, SMALL_REPLY_LIMIT)
            .await?;
        decode::ps(&body)
    }

    /// `POST /api/show`. `Err(ModelNotFound)` when the model is not installed.
    pub async fn show(&self, model: &str) -> Result<ShowInfo, OllamaError> {
        let request = self
            .post("/api/show")
            .json(&ShowBody { model })
            .timeout(QUERY_TIMEOUT);
        let body = self
            .send_read("/api/show", request, Some(model), LISTING_REPLY_LIMIT)
            .await?;
        decode::show(&body)
    }

    /// `POST /api/chat`. Streams NDJSON; a mid-stream `{"error"}` becomes `Err(StreamError)` (`Err(ContextOverflow)`
    /// for an over-long prompt); EOF without `done` = `Err(Incomplete)`. Dropping the stream (or cancelling the token)
    /// drops the connection, which makes Ollama abort the request.
    ///
    /// Returns once the response headers arrive, which Ollama sends with the first token (after any model load and the
    /// prompt's prefill); cancelling the token before then drops the request and returns `Err(Cancelled)`, and a token
    /// cancelled before the call sends nothing. Errors before the stream starts are the HTTP status mapped as usual
    /// (`ModelNotFound`, `ContextOverflow`, `Http`). The stream's last item is `ChatDelta::Done` or one error.
    ///
    /// A request without messages (Ollama would only load the model, or unload it with a zero keep-alive), with
    /// `num_ctx` 0, or with a keep-alive that is zero, negative or not finite is refused without sending anything
    /// (`Err(Decode("refused before sending: ..."))`, never transient): loads and unloads go through
    /// [`OllamaClient::load`] and [`OllamaClient::unload`], which only the lifecycle gate calls (§7.4).
    pub async fn chat_stream(
        &self,
        req: ChatRequest,
        cancel: CancellationToken,
    ) -> Result<ChatStream, OllamaError> {
        if cancel.is_cancelled() {
            return Err(OllamaError::Cancelled);
        }
        req.check().map_err(OllamaError::refused)?;
        let model = req.model().to_owned();
        let request = self.post("/api/chat").json(&req);
        let resp = until_cancelled(&cancel, self.send("/api/chat", request, Some(&model))).await?;
        let pumped = stream::spawn(resp, cancel, decode::chat_line, "chat")?;
        Ok(Box::pin(pumped))
    }

    /// `POST /api/embed`: one vector per input, in order (L2-normalized by Ollama). An empty input list returns an
    /// empty list without sending anything. Cancelling the token drops the request (`Err(Cancelled)`); a 600 s
    /// safety net (`Err(Timeout)`) bounds a request whose token is never cancelled.
    ///
    /// The reply is read up to a limit sized from the batch (`Err(Decode)` beyond it). `num_ctx` 0 or a keep-alive
    /// that is zero, negative or not finite is refused without sending anything, as in [`OllamaClient::chat_stream`].
    pub async fn embed(
        &self,
        req: EmbedRequest,
        cancel: CancellationToken,
    ) -> Result<Vec<Vec<f32>>, OllamaError> {
        if cancel.is_cancelled() {
            return Err(OllamaError::Cancelled);
        }
        req.check().map_err(OllamaError::refused)?;
        let inputs = req.input_count();
        if inputs == 0 {
            return Ok(Vec::new());
        }
        let limit = embed_reply_limit(inputs, req.dimensions());
        let model = req.model().to_owned();
        let request = self.post("/api/embed").json(&req).timeout(EMBED_TIMEOUT);
        let body = until_cancelled(
            &cancel,
            self.send_read("/api/embed", request, Some(&model), limit),
        )
        .await?;
        decode::embeddings(&body, inputs)
    }

    /// Empty-messages chat: returns when `done_reason == "load"`. Called only through `cb_llm::gate` (xtask
    /// check-contracts guards `.load(` outside crates/cb-llm/src/gate.rs).
    ///
    /// `load` and `keep_alive` must be the profile's values (identical to the later requests, or Ollama reloads the
    /// model). A keep-alive that is zero (Ollama would unload the model, whoever loaded it), negative (keep it
    /// forever) or not finite, and `num_ctx` 0, are refused without sending anything
    /// (`Err(Decode("refused before sending: ..."))`, never transient). The metrics are Ollama's: its load reply
    /// carries none, so they are usually all `None`.
    ///
    /// A model that cannot chat (an embedding model: Ollama answers 400 "does not support chat" before loading
    /// anything) is loaded with an empty-input `/api/embed` instead, carrying the same options and keep-alive.
    pub async fn load(
        &self,
        model: &str,
        load: &LoadOptions,
        keep_alive: KeepAlive,
    ) -> Result<RawMetrics, OllamaError> {
        load.check()
            .and_then(|()| keep_alive.check())
            .map_err(OllamaError::refused)?;
        let body = LoadBody {
            model,
            messages: [],
            stream: false,
            options: load,
            keep_alive: &keep_alive,
        };
        let request = self.post("/api/chat").json(&body).timeout(LOAD_TIMEOUT);
        match self
            .send_read("/api/chat", request, Some(model), SMALL_REPLY_LIMIT)
            .await
        {
            Ok(reply) => match decode::done_reply(&reply)? {
                (DoneReason::Load, metrics) => Ok(metrics),
                (other, _) => Err(unexpected_done("load", &other)),
            },
            Err(e) if decode::is_not_a_chat_model(&e) => {
                tracing::debug!(
                    model,
                    "Ollama: not a chat model; loading it through /api/embed"
                );
                let req = EmbedRequest::new(model, Vec::new(), None, load).keep_alive(keep_alive);
                let request = self.post("/api/embed").json(&req).timeout(LOAD_TIMEOUT);
                let reply = self
                    .send_read("/api/embed", request, Some(model), SMALL_REPLY_LIMIT)
                    .await?;
                decode::embed_load_reply(&reply)
            }
            Err(e) => Err(e),
        }
    }

    /// `POST /api/generate {model, keep_alive: 0}`: returns when `done_reason == "unload"`. Called ONLY by
    /// `cb_llm::gate` (§7.4); `cargo xtask check-contracts` fails if `.unload(` appears in non-test code outside
    /// crates/cb-llm/src/gate.rs.
    ///
    /// `timeout` bounds the whole request. A model that is not installed is `Err(ModelNotFound)` (Ollama looks the
    /// name up before unloading); one that is installed but not resident unloads trivially (`Ok`).
    pub async fn unload(&self, model: &str, timeout: Duration) -> Result<(), OllamaError> {
        let body = UnloadBody {
            model,
            stream: false,
            keep_alive: 0,
        };
        let request = self.post("/api/generate").json(&body).timeout(timeout);
        let reply = self
            .send_read("/api/generate", request, Some(model), SMALL_REPLY_LIMIT)
            .await?;
        match decode::done_reply(&reply)? {
            (DoneReason::Unload, _) => Ok(()),
            (other, _) => Err(unexpected_done("unload", &other)),
        }
    }

    /// `POST /api/pull` as a stream of progress lines, ending after `status: "success"`. An `{"error"}` line with HTTP
    /// 200 is `Err(ModelNotFound)` when it says the registry has no such model ("pull model manifest: file does not
    /// exist"; never transient), else `Err(StreamError)`. Dropping the stream (or cancelling the token) drops the
    /// connection; a later pull resumes.
    ///
    /// Nothing is sent until the stream is first polled. The download has no time limit; the connect timeout (2 s)
    /// still applies.
    pub fn pull(
        &self,
        model: &str,
        cancel: CancellationToken,
    ) -> Pin<Box<dyn futures::Stream<Item = Result<PullProgress, OllamaError>> + Send>> {
        let client = self.clone();
        let model = model.to_owned();
        let start = async move {
            let request = client.post("/api/pull").json(&PullBody {
                model: &model,
                stream: true,
            });
            let resp = until_cancelled(&cancel, client.send("/api/pull", request, None))
                .await
                .map_err(|e| decode::pull_request_error(e, &model))?;
            stream::spawn(
                resp,
                cancel,
                move |line: &serde_json::Value| decode::pull_line(line, &model),
                "pull",
            )
        };
        Box::pin(futures::stream::once(start).try_flatten())
    }

    // ---- plumbing ----------------------------------------------------------------------------------------------

    fn url(&self, path: &str) -> String {
        let base = self.inner.base_url.load();
        format!("{}{path}", base.as_str())
    }

    fn post(&self, path: &str) -> reqwest::RequestBuilder {
        self.inner.http.post(self.url(path))
    }

    async fn get_bytes(
        &self,
        path: &str,
        timeout: Duration,
        limit: usize,
    ) -> Result<Vec<u8>, OllamaError> {
        let request = self.inner.http.get(self.url(path)).timeout(timeout);
        self.send_read(path, request, None, limit).await
    }

    /// Sends a request and checks its status: `Ok` for 2xx, else the mapped error with the server's message (`model`:
    /// the model the request names, so a 404 becomes [`OllamaError::ModelNotFound`]).
    async fn send(
        &self,
        path: &str,
        request: reqwest::RequestBuilder,
        model: Option<&str>,
    ) -> Result<reqwest::Response, OllamaError> {
        let started = Instant::now();
        let resp = match request.send().await {
            Ok(resp) => resp,
            Err(e) => {
                let err = send_error(&e);
                tracing::debug!(
                    path,
                    model,
                    elapsed_ms = elapsed_ms(started),
                    error = %error_chain(&e),
                    "Ollama request failed: {err}"
                );
                return Err(err);
            }
        };
        let status = resp.status();
        tracing::debug!(
            path,
            model,
            status = status.as_u16(),
            elapsed_ms = elapsed_ms(started),
            "Ollama answered"
        );
        if status.is_success() {
            return Ok(resp);
        }
        let reason = status.canonical_reason().unwrap_or("error");
        // A body that breaks off, stalls or never ends still leaves the status to report.
        let body = read_error_body(resp).await;
        let err = decode::http_error(
            status.as_u16(),
            decode::error_body_message(&body, reason),
            model,
        );
        tracing::debug!(path, model, "Ollama request failed: {err}");
        Err(err)
    }

    /// [`Self::send`], then the whole body, which must not exceed `limit` bytes (`Err(Decode)` beyond it: the
    /// connection is dropped instead of buffering a reply without bound).
    async fn send_read(
        &self,
        path: &str,
        request: reqwest::RequestBuilder,
        model: Option<&str>,
        limit: usize,
    ) -> Result<Vec<u8>, OllamaError> {
        let resp = self.send(path, request, model).await?;
        read_capped(resp, limit)
            .await
            .map_err(|failure| match failure {
                ReadFailure::TooLarge => {
                    let err =
                        OllamaError::Decode(format!("the reply is larger than {limit} bytes"));
                    tracing::debug!(path, model, "Ollama reply refused: {err}");
                    err
                }
                ReadFailure::Body(e) => {
                    let err = body_error(&e);
                    tracing::debug!(path, model, error = %error_chain(&e), "Ollama reply broke off: {err}");
                    err
                }
            })
    }
}

/// Why [`read_capped`] stopped.
enum ReadFailure {
    /// The body is longer than the limit (by its `Content-Length`, or once that many bytes arrived).
    TooLarge,
    /// The body could not be read to its end.
    Body(reqwest::Error),
}

/// The whole body of `resp`, unless it is longer than `limit` bytes. Dropping the response on the way out closes a
/// connection whose body was not read to its end.
async fn read_capped(mut resp: reqwest::Response, limit: usize) -> Result<Vec<u8>, ReadFailure> {
    let limit_u64 = u64::try_from(limit).unwrap_or(u64::MAX);
    let announced = resp.content_length();
    if announced.is_some_and(|len| len > limit_u64) {
        return Err(ReadFailure::TooLarge);
    }
    let capacity = announced
        .and_then(|len| usize::try_from(len).ok())
        .unwrap_or(0);
    let mut body = Vec::with_capacity(capacity);
    while let Some(chunk) = resp.chunk().await.map_err(ReadFailure::Body)? {
        if chunk.len() > limit - body.len() {
            return Err(ReadFailure::TooLarge);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// The start of an error reply's body: at most [`ERROR_BODY_LIMIT`] bytes, waited for at most [`ERROR_BODY_TIMEOUT`].
/// What arrived by then is the message (or nothing, and the caller falls back to the status's reason phrase); the
/// response is dropped afterwards, which closes the connection if its body was not finished.
async fn read_error_body(mut resp: reqwest::Response) -> Vec<u8> {
    let mut body = Vec::new();
    let read = async {
        while body.len() < ERROR_BODY_LIMIT {
            match resp.chunk().await {
                Ok(Some(chunk)) => body.extend_from_slice(&chunk),
                Ok(None) | Err(_) => break,
            }
        }
    };
    if tokio::time::timeout(ERROR_BODY_TIMEOUT, read)
        .await
        .is_err()
    {
        tracing::debug!("Ollama error reply: the body did not finish in time; using what arrived");
    }
    body.truncate(ERROR_BODY_LIMIT);
    body
}

/// The reply limit of an embed request: `inputs` vectors of `dims` values (an assumed maximum when the request names
/// no `dimensions`), each value at most [`EMBED_BYTES_PER_VALUE`] bytes, plus room for the rest of the reply.
fn embed_reply_limit(inputs: usize, dims: Option<u32>) -> usize {
    let dims = dims.filter(|&d| d > 0).map_or(EMBED_DIMS_FALLBACK, |d| {
        usize::try_from(d).unwrap_or(usize::MAX)
    });
    inputs
        .saturating_mul(dims)
        .saturating_mul(EMBED_BYTES_PER_VALUE)
        .saturating_add(EMBED_REPLY_OVERHEAD)
}

/// Runs `fut` unless `cancel` fires first (checked first, so a token cancelled before the call sends nothing).
/// Dropping `fut` drops its connection.
async fn until_cancelled<T>(
    cancel: &CancellationToken,
    fut: impl Future<Output = Result<T, OllamaError>>,
) -> Result<T, OllamaError> {
    tokio::select! {
        biased;
        () = cancel.cancelled() => Err(OllamaError::Cancelled),
        result = fut => result,
    }
}

fn unexpected_done(wanted: &str, got: &DoneReason) -> OllamaError {
    OllamaError::Decode(format!("expected done_reason \"{wanted}\", got {got:?}"))
}

fn elapsed_ms(since: Instant) -> u64 {
    u64::try_from(since.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// A failure before any response arrived: the request could not be built (`Decode`: an unusable URL; a retry cannot
/// help), nothing answered (`Connect`, including a connect timeout), or the server accepted the request and did not
/// answer within the request's timeout (`Timeout`).
pub(crate) fn send_error(e: &reqwest::Error) -> OllamaError {
    if e.is_builder() {
        OllamaError::Decode(format!("cannot build the request: {}", error_chain(e)))
    } else if e.is_connect() {
        OllamaError::Connect(error_chain(e))
    } else if e.is_timeout() {
        OllamaError::Timeout
    } else {
        // Reset or closed before a response: the server went away.
        OllamaError::Connect(error_chain(e))
    }
}

/// A failure while reading a body: a timeout, a compressed body that does not decompress (`InvalidData`; Ollama does
/// not compress, so this means something else answered), or else the connection went away mid-reply ("ended before it
/// was done").
///
/// reqwest's own classification cannot tell the last two apart: with its decompression layer in the stack, a
/// connection cut mid-body is also reported as `is_decode()` ("error decoding response body: ... unexpected EOF
/// during chunk size line"), so the I/O error kind in the source chain decides.
pub(crate) fn body_error(e: &reqwest::Error) -> OllamaError {
    if e.is_timeout() {
        return OllamaError::Timeout;
    }
    let mut source = e.source();
    while let Some(s) = source {
        if s.downcast_ref::<std::io::Error>()
            .is_some_and(|io| io.kind() == std::io::ErrorKind::InvalidData)
        {
            return OllamaError::Decode(error_chain(e));
        }
        source = s.source();
    }
    OllamaError::Incomplete
}

/// An error and its sources, joined with `": "` (reqwest's own message rarely names the cause).
pub(crate) fn error_chain(e: &(dyn StdError + 'static)) -> String {
    let mut out = e.to_string();
    let mut source = e.source();
    while let Some(s) = source {
        let text = s.to_string();
        if !out.contains(&text) {
            out.push_str(": ");
            out.push_str(&text);
        }
        source = s.source();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_join_the_shared_base() {
        let c = OllamaClient::new(" http://127.0.0.1:11434/ ").unwrap();
        assert_eq!(c.base_url(), "http://127.0.0.1:11434");
        assert_eq!(c.url("/api/chat"), "http://127.0.0.1:11434/api/chat");
        c.set_base_url("http://[::1]:11500/");
        assert_eq!(c.clone().url("/api/ps"), "http://[::1]:11500/api/ps");
        assert!(matches!(
            OllamaClient::new("not a url"),
            Err(OllamaError::Connect(m)) if m.contains("invalid Ollama URL")
        ));
    }

    #[test]
    fn only_http_base_urls_with_a_host_are_accepted() {
        for ok in [
            "http://127.0.0.1:11434",
            "https://ollama.lan:443/",
            "http://[::1]:11500",
            "http://localhost:11434/proxy/ollama",
        ] {
            assert!(OllamaClient::new(ok).is_ok(), "{ok}");
        }
        for (bad, why) in [
            ("localhost:11434", "scheme"),
            ("ftp://127.0.0.1:9", "scheme"),
            ("127.0.0.1.example:9", "invalid Ollama URL"),
            ("file:///C:/ollama", "scheme"),
            ("http://127.0.0.1:11434?x=1", "query"),
            ("http://127.0.0.1:11434/#top", "fragment"),
            ("", "invalid Ollama URL"),
        ] {
            match OllamaClient::new(bad) {
                Err(OllamaError::Connect(m)) => assert!(m.contains(why), "{bad}: {m}"),
                other => panic!("{bad}: {other:?}"),
            }
        }

        // An unusable URL leaves every clone on the current one.
        let c = OllamaClient::new("http://127.0.0.1:11434").unwrap();
        let clone = c.clone();
        c.set_base_url("localhost:11500");
        c.set_base_url("http://127.0.0.1:11500?q");
        assert_eq!(clone.base_url(), "http://127.0.0.1:11434");
        c.set_base_url("http://127.0.0.1:11500/");
        assert_eq!(clone.base_url(), "http://127.0.0.1:11500");
    }

    #[test]
    fn embed_reply_limits_scale_with_the_batch() {
        // One input, native length unknown: 8192 values of 32 bytes, plus 64 KiB.
        assert_eq!(embed_reply_limit(1, None), 8192 * 32 + 64 * 1024);
        assert_eq!(embed_reply_limit(1, Some(0)), embed_reply_limit(1, None));
        assert_eq!(
            embed_reply_limit(64, Some(1024)),
            64 * 1024 * 32 + 64 * 1024
        );
        // A realistic reply fits: 64 vectors of 1024 values written as "-0.012345678," (13 bytes).
        assert!(64 * 1024 * 13 < embed_reply_limit(64, Some(1024)));
        assert_eq!(embed_reply_limit(usize::MAX, None), usize::MAX);
    }

    #[test]
    fn request_bodies() {
        let load = LoadOptions::new(8192, Some(0), Some(8), None);
        let body = LoadBody {
            model: "qwen3.5:4b",
            messages: [],
            stream: false,
            options: &load,
            keep_alive: &KeepAlive::Duration("10m".into()),
        };
        assert_eq!(
            serde_json::to_string(&body).unwrap(),
            r#"{"model":"qwen3.5:4b","messages":[],"stream":false,"options":{"num_ctx":8192,"num_gpu":0,"num_thread":8},"keep_alive":"10m"}"#
        );
        let body = UnloadBody {
            model: "qwen3.5:4b",
            stream: false,
            keep_alive: 0,
        };
        assert_eq!(
            serde_json::to_string(&body).unwrap(),
            r#"{"model":"qwen3.5:4b","stream":false,"keep_alive":0}"#
        );
    }

    #[test]
    fn error_chain_names_every_cause_once() {
        #[derive(Debug)]
        struct E(&'static str, Option<Box<E>>);
        impl fmt::Display for E {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.0)
            }
        }
        impl StdError for E {
            fn source(&self) -> Option<&(dyn StdError + 'static)> {
                self.1.as_deref().map(|e| e as &(dyn StdError + 'static))
            }
        }
        let e = E(
            "error sending request: connection refused",
            Some(Box::new(E(
                "client error",
                Some(Box::new(E("connection refused", None))),
            ))),
        );
        assert_eq!(
            error_chain(&e),
            "error sending request: connection refused: client error"
        );
    }
}
