//! Streaming NDJSON replies (`/api/chat`, `/api/pull`): a reader task owns the HTTP response and decodes it line by
//! line; the caller gets a [`Pumped`] stream fed through a bounded channel.
//!
//! Owning the response in a task (instead of in the stream) means cancellation closes the connection at once, even
//! while the consumer is not polling: the task watches the [`CancellationToken`] and the channel, and returning drops
//! the response, which closes the socket, which makes Ollama abort the request. Dropping the stream closes the
//! channel, which the task notices the same way.

use std::pin::Pin;
use std::task::{Context, Poll};

use serde_json::Value;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::client::{body_error, error_chain};
use crate::decode::Line;
use crate::{NdjsonDecoder, OllamaError};

/// Decoded items buffered between the reader task and a slow consumer (then TCP backpressure takes over).
const CHANNEL_CAPACITY: usize = 64;

/// What the reader task sends.
enum Msg<T> {
    Item(T),
    /// The stream completed (after its last item).
    End,
    /// The stream failed; nothing follows.
    Fail(OllamaError),
}

/// The consumer's side: items, then the end (`None`) or exactly one error. A channel that closes without either
/// (the reader task was dropped, for example when its runtime shut down) reads as `Err(Incomplete)`, or
/// `Err(Cancelled)` once the token is cancelled.
pub(crate) struct Pumped<T> {
    rx: mpsc::Receiver<Msg<T>>,
    cancel: CancellationToken,
    finished: bool,
}

impl<T> Pumped<T> {
    fn finish(&mut self) {
        self.finished = true;
        // Lets the reader task stop (and drop the connection) without waiting for this stream to be dropped.
        self.rx.close();
    }
}

impl<T> futures::Stream for Pumped<T> {
    type Item = Result<T, OllamaError>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        if this.finished {
            return Poll::Ready(None);
        }
        // Cancellation wins over buffered items: the caller asked to stop.
        if this.cancel.is_cancelled() {
            this.finish();
            return Poll::Ready(Some(Err(OllamaError::Cancelled)));
        }
        match this.rx.poll_recv(cx) {
            Poll::Ready(Some(Msg::Item(item))) => Poll::Ready(Some(Ok(item))),
            Poll::Ready(Some(Msg::End)) => {
                this.finish();
                Poll::Ready(None)
            }
            Poll::Ready(Some(Msg::Fail(e))) => {
                this.finish();
                Poll::Ready(Some(Err(e)))
            }
            Poll::Ready(None) => {
                this.finish();
                let e = if this.cancel.is_cancelled() {
                    OllamaError::Cancelled
                } else {
                    OllamaError::Incomplete
                };
                Poll::Ready(Some(Err(e)))
            }
            Poll::Pending => Poll::Pending,
        }
    }
}

/// Starts the reader task for a response whose status was already checked. `decode` turns one NDJSON line into items
/// and whether it ends the stream.
pub(crate) fn spawn<T, D>(
    resp: reqwest::Response,
    cancel: CancellationToken,
    decode: D,
    what: &'static str,
) -> Result<Pumped<T>, OllamaError>
where
    T: Send + 'static,
    D: FnMut(&Value) -> Line<T> + Send + 'static,
{
    let rt = tokio::runtime::Handle::try_current().map_err(|_| {
        OllamaError::Connect("no tokio runtime to read the Ollama response on".to_owned())
    })?;
    let (tx, rx) = mpsc::channel(CHANNEL_CAPACITY);
    rt.spawn(pump(resp, cancel.clone(), tx, decode, what));
    Ok(Pumped {
        rx,
        cancel,
        finished: false,
    })
}

/// Sends one message unless the token is cancelled first; false when the consumer is gone or cancelled.
async fn deliver<T>(tx: &mpsc::Sender<Msg<T>>, cancel: &CancellationToken, msg: Msg<T>) -> bool {
    tokio::select! {
        biased;
        () = cancel.cancelled() => false,
        sent = tx.send(msg) => sent.is_ok(),
    }
}

async fn pump<T>(
    mut resp: reqwest::Response,
    cancel: CancellationToken,
    tx: mpsc::Sender<Msg<T>>,
    mut decode: impl FnMut(&Value) -> Line<T>,
    what: &'static str,
) {
    let mut decoder = NdjsonDecoder::new();
    loop {
        let next = tokio::select! {
            biased;
            () = cancel.cancelled() => {
                tracing::debug!("Ollama {what} cancelled; closing the connection");
                return;
            }
            () = tx.closed() => {
                tracing::debug!("Ollama {what} stream dropped; closing the connection");
                return;
            }
            next = resp.chunk() => next,
        };
        let (lines, eof) = match next {
            Ok(Some(chunk)) => (decoder.push(&chunk), false),
            // Accept a last line without its newline (a plain JSON reply), then require the end of the stream.
            Ok(None) => (decoder.push(b"\n"), true),
            Err(e) => {
                let err = body_error(&e);
                tracing::debug!(error = %error_chain(&e), "Ollama {what} reply broke off: {err}");
                deliver(&tx, &cancel, Msg::Fail(err)).await;
                return;
            }
        };
        for line in lines {
            let step = match line {
                Ok(value) => decode(&value),
                // The connection ended inside a line.
                Err(_) if eof => Err(OllamaError::Incomplete),
                Err(e) => Err(e),
            };
            match step {
                Ok((items, end)) => {
                    for item in items {
                        if !deliver(&tx, &cancel, Msg::Item(item)).await {
                            return;
                        }
                    }
                    if end {
                        deliver(&tx, &cancel, Msg::End).await;
                        return;
                    }
                }
                Err(e) => {
                    tracing::debug!("Ollama {what} failed: {e}");
                    deliver(&tx, &cancel, Msg::Fail(e)).await;
                    return;
                }
            }
        }
        if eof {
            tracing::debug!("Ollama {what} reply ended before it was done");
            deliver(&tx, &cancel, Msg::Fail(OllamaError::Incomplete)).await;
            return;
        }
    }
}
