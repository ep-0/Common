//! Test support (dev-dependency only, DESIGN §4.17): the FakeOllama and FakeScholar HTTP servers, the Ollama request
//! invariant checkers and the fixtures loader.
//!
//! Speaks Ollama JSON through `serde_json::Value` (no dependency on cb-ollama), so every crate's tests can use it.
//! Every test that uses FakeOllama ends with [`assert_no_unapproved_foreign_eviction`] (§13).
//!
//! Owned by the `testkit` unit (§13); `testdata/**` (except `testdata/scholar/optin/**`) belongs to it as well.

mod fixtures;
mod http;
mod invariants;
mod ollama;
mod scholar;
mod wire;

pub use fixtures::fixture;
pub use invariants::{
    assert_no_unapproved_foreign_eviction, assert_ollama_invariants, assert_think_values,
};
pub use ollama::{
    EvictionKind, FakeFootprint, FakeLoaded, FakeModel, FakeOllama, OllamaScript, RecordedRequest,
    ScriptedReply,
};
pub use scholar::{FakeScholar, Fault};
