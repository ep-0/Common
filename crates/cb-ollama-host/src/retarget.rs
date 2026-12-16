//! Re-targeting the shared [`OllamaClient`] behind a [`Prober`] on the private-port fallback (§7.1).
//!
//! The supervisor sees its prober only as `Arc<dyn Prober>`, whose frozen methods are `version` and `tags`, yet on the
//! private-port fallback it must point the shared client (every clone: the prober itself, cb-llm's scheduler, ...) at
//! the new port. Until the contract gains `Prober::set_base_url` (a recorded contract-change request), the client is
//! associated with its prober here: [`crate::HostDeps::real`] registers the client it was built from, keyed by the
//! prober's allocation. Entries hold the prober weakly and are pruned once it is dropped.
//!
//! A prober that was not registered (a hand-built `HostDeps`) cannot be re-targeted; the supervisor then refuses the
//! fallback (Unreachable with the port message) rather than start a server its clients could not reach.

use std::sync::{Arc, Mutex, PoisonError, Weak};

use cb_ollama::OllamaClient;

use crate::Prober;

type Entry = (Weak<dyn Prober>, OllamaClient);

static FOLLOWERS: Mutex<Vec<Entry>> = Mutex::new(Vec::new());

/// Associates `client` with `prober`: [`set_base_url`] on `prober` then moves `client` (and all its clones).
pub(crate) fn register(prober: &Arc<dyn Prober>, client: OllamaClient) {
    let mut followers = FOLLOWERS.lock().unwrap_or_else(PoisonError::into_inner);
    followers.retain(|(weak, _)| weak.strong_count() > 0);
    followers.push((Arc::downgrade(prober), client));
}

/// Points the client registered for `prober` at `url`. False if none was registered.
pub(crate) fn set_base_url(prober: &Arc<dyn Prober>, url: &str) -> bool {
    let followers = FOLLOWERS.lock().unwrap_or_else(PoisonError::into_inner);
    let target = Arc::as_ptr(prober).cast::<()>();
    let mut found = false;
    for (weak, client) in followers.iter() {
        if weak.strong_count() > 0 && Weak::as_ptr(weak).cast::<()>() == target {
            client.set_base_url(url);
            found = true;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use cb_ollama::{ModelInfo, OllamaError};
    use futures::future::BoxFuture;

    use super::*;

    struct Silent;

    impl Prober for Silent {
        fn version(&self, _timeout: Duration) -> BoxFuture<'static, Result<String, OllamaError>> {
            Box::pin(async { Err(OllamaError::Timeout) })
        }
        fn tags(&self) -> BoxFuture<'static, Result<Vec<ModelInfo>, OllamaError>> {
            Box::pin(async { Err(OllamaError::Timeout) })
        }
    }

    #[test]
    fn registered_clients_follow_and_others_do_not() {
        let client = OllamaClient::new("http://127.0.0.1:11434").unwrap();
        let clone = client.clone();
        let prober: Arc<dyn Prober> = Arc::new(Silent);
        let stranger: Arc<dyn Prober> = Arc::new(Silent);
        register(&prober, client.clone());
        assert!(set_base_url(&prober, "http://127.0.0.1:54321"));
        assert_eq!(client.base_url(), "http://127.0.0.1:54321");
        assert_eq!(clone.base_url(), "http://127.0.0.1:54321");
        assert!(!set_base_url(&stranger, "http://127.0.0.1:1"));
        assert_eq!(clone.base_url(), "http://127.0.0.1:54321");
    }

    #[test]
    fn the_real_client_prober_follows() {
        let client = OllamaClient::new("http://127.0.0.1:11434").unwrap();
        let deps = crate::HostDeps::real(client.clone());
        assert!(set_base_url(&deps.prober, "http://127.0.0.1:50001"));
        assert_eq!(client.base_url(), "http://127.0.0.1:50001");
    }

    #[test]
    fn dropped_probers_are_forgotten() {
        let client = OllamaClient::new("http://127.0.0.1:11434").unwrap();
        let prober: Arc<dyn Prober> = Arc::new(Silent);
        register(&prober, client.clone());
        let weak = Arc::downgrade(&prober);
        drop(prober);
        assert_eq!(weak.strong_count(), 0);
        // A new allocation (possibly at the same address) is not mistaken for the dropped one.
        let other: Arc<dyn Prober> = Arc::new(Silent);
        assert!(!set_base_url(&other, "http://127.0.0.1:2"));
        assert_eq!(client.base_url(), "http://127.0.0.1:11434");
    }
}
