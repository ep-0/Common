//! The HTTP plumbing both fakes share: a hyper 1 HTTP/1.1 server on `127.0.0.1:0` running on the caller's tokio
//! runtime, a body type that is either complete or fed by a channel (for NDJSON streams), availability switching
//! (refuse new connections and cut the open ones) and small response builders.

use std::convert::Infallible;
use std::fmt;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};
use std::time::Duration;

use bytes::Bytes;
use futures::future::BoxFuture;
use hyper::body::{Body, Frame, Incoming, SizeHint};
use hyper::header::{CONNECTION, CONTENT_TYPE, HeaderName, HeaderValue};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

pub(crate) const JSON: &str = "application/json; charset=utf-8";
pub(crate) const NDJSON: &str = "application/x-ndjson";
pub(crate) const TEXT: &str = "text/plain; charset=utf-8";

/// A response body: complete (`Content-Length`) or streamed from a channel (chunked), one chunk per message.
pub(crate) enum FakeBody {
    Full(Option<Bytes>),
    Channel(mpsc::Receiver<Bytes>),
}

impl Body for FakeBody {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        match self.get_mut() {
            FakeBody::Full(bytes) => Poll::Ready(bytes.take().map(|b| Ok(Frame::data(b)))),
            FakeBody::Channel(rx) => rx.poll_recv(cx).map(|b| b.map(|b| Ok(Frame::data(b)))),
        }
    }

    fn is_end_stream(&self) -> bool {
        matches!(self, FakeBody::Full(None))
    }

    fn size_hint(&self) -> SizeHint {
        match self {
            FakeBody::Full(Some(b)) => SizeHint::with_exact(b.len() as u64),
            FakeBody::Full(None) => SizeHint::with_exact(0),
            FakeBody::Channel(_) => SizeHint::default(),
        }
    }
}

/// Returned by a handler to drop the connection without answering (a server that dies mid-request).
#[derive(Debug)]
pub(crate) struct AbortConnection;

impl fmt::Display for AbortConnection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("connection aborted by the fake server")
    }
}

impl std::error::Error for AbortConnection {}

pub(crate) type HandlerResult = Result<Response<FakeBody>, AbortConnection>;

/// The request handler. The token is the connection's availability epoch: it is cancelled when the server goes away
/// (`set_available(false)`) or is dropped, so work spawned for a response can tell a server-side cut from a client
/// that went away.
pub(crate) type Handler = Arc<
    dyn Fn(Request<Incoming>, CancellationToken) -> BoxFuture<'static, HandlerResult> + Send + Sync,
>;

/// Whether the server accepts connections, plus the epoch token of the open ones.
pub(crate) struct Link {
    root: CancellationToken,
    /// `(up, epoch)` under one lock, so a connection admitted while the server goes away can never get the new epoch.
    state: Mutex<LinkState>,
}

struct LinkState {
    up: bool,
    epoch: CancellationToken,
}

impl Link {
    fn new(root: CancellationToken) -> Self {
        let epoch = root.child_token();
        Self {
            root,
            state: Mutex::new(LinkState { up: true, epoch }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, LinkState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The epoch for a newly accepted connection, or `None` while the server is down (reset it).
    fn admit(&self) -> Option<CancellationToken> {
        let state = self.lock();
        state.up.then(|| state.epoch.clone())
    }

    /// Switches availability; returns whether it changed. Going down cuts every open connection (and the streams
    /// feeding them) and starts a new epoch for the connections accepted after coming back.
    pub(crate) fn set_up(&self, up: bool) -> bool {
        let mut state = self.lock();
        let was = state.up;
        state.up = up;
        if was && !up {
            state.epoch.cancel();
            state.epoch = self.root.child_token();
        }
        was != up
    }
}

/// A running server; dropping it stops accepting and cuts every connection.
pub(crate) struct Server {
    addr: SocketAddr,
    root: CancellationToken,
    link: Arc<Link>,
}

impl Server {
    /// Binds `127.0.0.1:0` and serves `handler` on the current tokio runtime.
    ///
    /// # Panics
    /// If the loopback listener cannot be bound (test support: there is nothing sensible to fall back to).
    pub(crate) async fn bind(name: &'static str, handler: Handler) -> Self {
        let listener = match TcpListener::bind(("127.0.0.1", 0)).await {
            Ok(l) => l,
            Err(e) => panic!("{name}: cannot bind 127.0.0.1:0: {e}"),
        };
        let addr = match listener.local_addr() {
            Ok(a) => a,
            Err(e) => panic!("{name}: no local address: {e}"),
        };
        let root = CancellationToken::new();
        let link = Arc::new(Link::new(root.clone()));
        tokio::spawn(accept_loop(
            name,
            listener,
            handler,
            Arc::clone(&link),
            root.clone(),
        ));
        tracing::debug!(%addr, "{name} listening");
        Self { addr, root, link }
    }

    pub(crate) fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }

    pub(crate) fn link(&self) -> &Link {
        &self.link
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.root.cancel();
    }
}

async fn accept_loop(
    name: &'static str,
    listener: TcpListener,
    handler: Handler,
    link: Arc<Link>,
    root: CancellationToken,
) {
    loop {
        let accepted = tokio::select! {
            () = root.cancelled() => break,
            accepted = listener.accept() => accepted,
        };
        let stream = match accepted {
            Ok((stream, _)) => stream,
            Err(e) => {
                tracing::warn!("{name}: accept failed: {e}");
                tokio::time::sleep(Duration::from_millis(5)).await;
                continue;
            }
        };
        let Some(epoch) = link.admit() else {
            // "Server gone": reset the connection at once (RST, not a graceful close).
            if let Err(e) = stream.set_zero_linger() {
                tracing::debug!("{name}: SO_LINGER: {e}");
            }
            drop(stream);
            continue;
        };
        tokio::spawn(serve_connection(stream, Arc::clone(&handler), epoch));
    }
}

async fn serve_connection(stream: TcpStream, handler: Handler, epoch: CancellationToken) {
    if let Err(e) = stream.set_nodelay(true) {
        tracing::debug!("TCP_NODELAY: {e}");
    }
    let service_epoch = epoch.clone();
    let service = service_fn(move |req| handler(req, service_epoch.clone()));
    let conn = http1::Builder::new().serve_connection(TokioIo::new(stream), service);
    tokio::select! {
        // Biased: once the epoch is cancelled the connection is never polled again (its handlers also re-check the
        // epoch before touching state).
        biased;
        () = epoch.cancelled() => {}
        result = conn => {
            if let Err(e) = result {
                tracing::debug!("fake server connection ended: {e}");
            }
        }
    }
}

/// A complete response.
pub(crate) fn full(
    status: StatusCode,
    content_type: &str,
    body: impl Into<Bytes>,
) -> Response<FakeBody> {
    let body: Bytes = body.into();
    let body = if body.is_empty() { None } else { Some(body) };
    let mut resp = Response::new(FakeBody::Full(body));
    *resp.status_mut() = status;
    set_header(&mut resp, CONTENT_TYPE.as_str(), content_type);
    resp
}

/// A JSON response.
pub(crate) fn json(status: StatusCode, value: &serde_json::Value) -> Response<FakeBody> {
    full(status, JSON, value.to_string())
}

/// `{"error": message}` with `status`, the shape every Ollama error has.
pub(crate) fn json_error(status: StatusCode, message: &str) -> Response<FakeBody> {
    json(status, &serde_json::json!({ "error": message }))
}

/// A streamed (chunked) response fed by the returned sender; dropping the sender ends the body.
pub(crate) fn streamed(
    content_type: &str,
    close: bool,
) -> (Response<FakeBody>, mpsc::Sender<Bytes>) {
    let (tx, rx) = mpsc::channel(16);
    let mut resp = Response::new(FakeBody::Channel(rx));
    set_header(&mut resp, CONTENT_TYPE.as_str(), content_type);
    if close {
        resp.headers_mut()
            .insert(CONNECTION, HeaderValue::from_static("close"));
    }
    (resp, tx)
}

/// Sets a header, skipping (with a log line) names or values that are not valid HTTP.
pub(crate) fn set_header<B>(resp: &mut Response<B>, name: &str, value: &str) {
    match (
        HeaderName::from_bytes(name.as_bytes()),
        HeaderValue::from_str(value),
    ) {
        (Ok(n), Ok(v)) => {
            resp.headers_mut().insert(n, v);
        }
        _ => tracing::warn!("skipping invalid header {name}: {value}"),
    }
}
