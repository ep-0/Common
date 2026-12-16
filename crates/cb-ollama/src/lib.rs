//! The Ollama HTTP client at wire level: request types whose load options are mandatory by construction, NDJSON
//! streaming, `/api/pull` aggregation and embeddings (DESIGN §4.5). Independent of cb-types.
//!
//! Module layout (the whole crate belongs to the `ollama` unit, §13):
//! - `client`: [`OllamaClient`], one shared `reqwest::Client` and base URL for every endpoint;
//! - `wire`: request types ([`ChatRequest`], [`EmbedRequest`], [`LoadOptions`], [`SamplingOptions`], ...);
//! - `response`: decoded replies ([`ChatDelta`], [`RawMetrics`], [`ModelInfo`], [`RunningModel`], [`ShowInfo`], ...);
//! - `ndjson`: [`NdjsonDecoder`], the chunk-boundary-safe line decoder every streaming endpoint uses;
//! - `pull`: [`PullAggregator`], which folds `/api/pull` progress into one [`PullSummary`];
//! - `error`: [`OllamaError`];
//! - `decode` (private): Ollama's JSON replies and error messages mapped onto the response types and errors;
//! - `stream` (private): the reader task behind every NDJSON stream (cancellation closes the connection at once).
//!
//! Every public item is re-exported at the crate root (`cb_ollama::ChatRequest`); the modules themselves are private.

mod client;
mod decode;
mod error;
mod ndjson;
mod pull;
mod response;
mod stream;
mod wire;

pub use client::OllamaClient;
pub use error::OllamaError;
pub use ndjson::NdjsonDecoder;
pub use pull::{PullAggregator, PullSummary};
pub use response::{
    ChatDelta, ChatStream, DoneReason, Expiry, ModelInfo, PullProgress, RawMetrics, RunningModel,
    ShowInfo,
};
pub use wire::{
    ChatRequest, EmbedRequest, KeepAlive, LoadOptions, SamplingOptions, Think, WireMessage,
};

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_send_sync<T: Send + Sync>() {}

    #[test]
    fn shared_types_are_send_and_sync() {
        assert_send_sync::<OllamaClient>();
        assert_send_sync::<OllamaError>();
        assert_send_sync::<ChatRequest>();
        assert_send_sync::<EmbedRequest>();
    }

    #[test]
    fn every_clone_shares_one_base_url() {
        let a = OllamaClient::new("http://127.0.0.1:11434").unwrap();
        let b = a.clone();
        a.set_base_url("http://127.0.0.1:11535");
        assert_eq!(b.base_url(), "http://127.0.0.1:11535");
    }
}
