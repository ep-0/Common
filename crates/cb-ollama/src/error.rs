//! [`OllamaError`]: every failure the client reports.

/// A failed Ollama request (DESIGN §4.5, §11).
///
/// `cb-llm` maps it to `LlmError` (`Unavailable` / `Ollama` / `Cancelled` / `ContextOverflow`); retry decisions use
/// [`OllamaError::is_transient`] (§8.10).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OllamaError {
    /// The server could not be reached (connection refused, reset, DNS), or the client could not be built.
    #[error("cannot connect to Ollama: {0}")]
    Connect(String),
    /// No answer within the request's timeout.
    #[error("Ollama did not answer in time")]
    Timeout,
    /// A non-success HTTP status with the server's `{"error"}` message, if any.
    #[error("Ollama answered HTTP {status}: {message}")]
    Http { status: u16, message: String },
    /// The named model is not installed on this server (HTTP 404 on chat, embed, show or generate).
    #[error("model not found: {0}")]
    ModelNotFound(String),
    /// An `{"error": ...}` NDJSON line in a stream, even one delivered with HTTP 200.
    #[error("Ollama reported an error: {0}")]
    StreamError(String),
    /// The stream ended (EOF) without a `done: true` line.
    #[error("the response from Ollama ended before it was done")]
    Incomplete,
    /// The request's `CancellationToken` was cancelled; the connection was dropped, so Ollama aborts the request.
    #[error("the request was cancelled")]
    Cancelled,
    /// A body or NDJSON line that is not the JSON shape expected.
    #[error("unreadable response from Ollama: {0}")]
    Decode(String),
    /// The input does not fit the model's context (we always send `truncate:false` for chat).
    #[error("the prompt does not fit the context window: {0}")]
    ContextOverflow(String),
}

impl OllamaError {
    /// A request the client refuses to send (§7.4: a keep-alive that would unload the model or keep it forever, a
    /// load-only chat, no `num_ctx`). Nothing was sent, and a retry cannot help.
    ///
    /// Reported as [`Decode`](Self::Decode) (never transient) until the enum gains a dedicated variant: adding one
    /// changes the frozen §4.5 contract (contract-change request of the `ollama` unit).
    pub(crate) fn refused(reason: impl std::fmt::Display) -> Self {
        Self::Decode(format!("refused before sending: {reason}"))
    }

    /// Whether a retry with backoff may succeed: connection failures, timeouts, 5xx statuses and the like (§8.10).
    /// Cancellation, a missing model, decode errors and context overflow are never transient.
    ///
    /// Transient: [`Connect`](Self::Connect), [`Timeout`](Self::Timeout), HTTP 408, 429 and every 5xx (Ollama
    /// answers 503 when its queue is full and 500 when a runner fails), [`StreamError`](Self::StreamError) (the
    /// same runner failures reported under HTTP 200) and [`Incomplete`](Self::Incomplete) (the server went away
    /// mid-reply, for example the tray's reapServers). Every other HTTP status (400 bad request, 404, 499 cancelled
    /// by the client, ...) is not.
    pub fn is_transient(&self) -> bool {
        match self {
            Self::Connect(_) | Self::Timeout | Self::StreamError(_) | Self::Incomplete => true,
            Self::Http { status, .. } => matches!(*status, 408 | 429 | 500..=599),
            Self::ModelNotFound(_)
            | Self::Cancelled
            | Self::Decode(_)
            | Self::ContextOverflow(_) => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transient_table() {
        let http = |status| OllamaError::Http {
            status,
            message: String::new(),
        };
        let cases = [
            (OllamaError::Connect("refused".into()), true),
            (OllamaError::Timeout, true),
            (OllamaError::StreamError("runner died".into()), true),
            (OllamaError::Incomplete, true),
            (http(500), true),
            (http(502), true),
            (http(503), true),
            (http(599), true),
            (http(408), true),
            (http(429), true),
            (http(400), false),
            (http(401), false),
            (http(404), false),
            (http(499), false),
            (http(600), false),
            (OllamaError::ModelNotFound("m".into()), false),
            (OllamaError::Cancelled, false),
            (OllamaError::Decode("bad".into()), false),
            (OllamaError::ContextOverflow("too long".into()), false),
        ];
        for (err, transient) in cases {
            assert_eq!(err.is_transient(), transient, "{err:?}");
        }
        let refused = OllamaError::refused("keep_alive 0 would unload the model");
        assert!(!refused.is_transient());
        assert_eq!(
            refused.to_string(),
            "unreadable response from Ollama: refused before sending: keep_alive 0 would unload the model"
        );
    }

    #[test]
    fn messages_name_the_problem() {
        assert_eq!(
            OllamaError::Http {
                status: 503,
                message: "server busy".into()
            }
            .to_string(),
            "Ollama answered HTTP 503: server busy"
        );
        assert_eq!(
            OllamaError::ModelNotFound("qwen3.5:9b".into()).to_string(),
            "model not found: qwen3.5:9b"
        );
    }
}
