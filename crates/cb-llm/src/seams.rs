//! The two traits cb-core implements for the scheduler and the lifecycle gate (DESIGN §4.7, §6.2, §7.4).

use cb_types::UserQuestion;
use futures::future::BoxFuture;

/// "Ours" tracking, implemented by cb-core over `cb_ollama_host::HostHandle`. A model is "ours" when a request we sent
/// loaded it on the current server instance (§6.2); the set is cleared whenever the instance changes.
pub trait ModelUseSink: Send + Sync {
    /// The current server instance id (`HostHandle::instance()`).
    fn instance(&self) -> u64;
    /// A request we sent loaded `model` on `instance` (`HostHandle::note_loaded_by_us`; ignored when stale).
    fn loaded_by_us(&self, model: &str, instance: u64);
    /// `/api/ps` no longer lists `model` (`HostHandle::note_unloaded`).
    fn unloaded(&self, model: &str);
    /// The lifecycle gate's first question (§7.4): did we load the resident copy of `model`?
    fn is_ours(&self, model: &str) -> bool;
}

/// Asks the user a question and waits for the answer (cb-core emits `CoreEvent::Question`; `CoreApi::answer_question`
/// resolves it). `None` = dismissed or shutting down; `Some((choice, remember))` otherwise, where `choice` is one of
/// the question's choice ids. Used by the lifecycle gate (`allow_evict_foreign`, every role); a ticked "Remember" is
/// written by cb-core as a `SettingsEdit` on `/models/allow_evict_foreign`.
pub trait Asker: Send + Sync {
    /// Resolves with `(choice id, remember)`, or `None` when the question was dismissed.
    fn ask(&self, q: UserQuestion) -> BoxFuture<'static, Option<(String, bool)>>;
}
