//! [`HostError`] (named in DESIGN §4.1, defined here).

/// Why the host has no usable server. cb-core maps it to `CoreError`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HostError {
    /// No `ollama.exe` was found (local install folder, the Uninstall registry key, PATH).
    #[error("Ollama is not installed")]
    NotInstalled,
    /// Our own `ollama.exe serve` could not be started (also: [`crate::ProcessWrapSpawner`] refusing any other file name,
    /// carried inside the `io::Error` it returns).
    #[error("could not start Ollama: {0}")]
    SpawnFailed(String),
    /// Nothing answers (the message names the host or the port conflict).
    #[error("Ollama is not answering: {0}")]
    Unreachable(String),
    /// `begin_shutdown` was called: terminal for this process.
    #[error("the Ollama host is shutting down")]
    Stopping,
}
