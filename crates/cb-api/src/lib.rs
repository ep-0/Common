//! The runtime-neutral UI contract (DESIGN §4.16): [`CoreApi`], [`Pending`], [`StreamHandle`], [`RecoveryRegistry`]
//! and the panic [`guard`].
//!
//! Every future and stream in this crate completes on any executor (gpui's foreground and background executors,
//! `futures::executor`, tokio), because they are backed by `futures::channel::oneshot` and `async_channel`. This
//! crate has no tokio and no gpui dependency (§3.2).
//!
//! Feature `fake` adds the in-memory FakeCore ([`fake`]); feature `conformance` adds the protocol suite run against
//! both FakeCore and the real cb-core ([`conformance`]).

use std::fmt;

mod api;
pub mod guard;
mod pending;
mod recovery;
mod stream;

#[cfg(feature = "conformance")]
pub mod conformance;
#[cfg(feature = "fake")]
pub mod fake;

pub use api::CoreApi;
pub use pending::{Pending, Resolver};
pub use recovery::RecoveryRegistry;
pub use stream::StreamHandle;

/// An error the UI shows to the user. cb-core maps every backend `thiserror` enum to one of these (§11), written for
/// the user (for example "Ollama isn't running. Start it, or keep writing; enrichment will wait.").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoreError {
    /// Short headline ("Not saved").
    pub title: String,
    /// One or two sentences of explanation; may be empty.
    pub detail: String,
    /// Whether a Retry action makes sense (the UI shows one only when true).
    pub retryable: bool,
}

impl CoreError {
    /// Title of the error a [`Pending`] resolves with when its [`Resolver`] was dropped unresolved.
    pub const CORE_STOPPED_TITLE: &'static str = "Core stopped";
    /// Title of the error a task resolves with after a caught panic (`guard::guarded`).
    pub const INTERNAL_TITLE: &'static str = "Internal error";
    /// Title of the non-retryable error for a send-like dialogue call while a reply is streaming (§2.3).
    pub const BUSY_TITLE: &'static str = "Busy";
    /// Title of the error for saving an essay whose file another program changed. The file is as that program left it.
    pub const CHANGED_ELSEWHERE_TITLE: &'static str = "This essay was changed in another program";

    /// Title of the error for a folder whose name is taken. Nothing has changed.
    pub const NAME_TAKEN_TITLE: &'static str = "That name is taken";

    /// Builds an error from its parts.
    #[must_use]
    pub fn new(title: impl Into<String>, detail: impl Into<String>, retryable: bool) -> Self {
        Self {
            title: title.into(),
            detail: detail.into(),
            retryable,
        }
    }

    /// The error a [`Pending`] resolves with when the core side went away without answering (sender dropped).
    #[must_use]
    pub fn core_stopped() -> Self {
        Self::new(
            Self::CORE_STOPPED_TITLE,
            concat!(cb_types::app_name!(), "'s background service stopped before it answered. Your text is safe."),
            false,
        )
    }

    /// The error a task resolves with when it panicked (`detail` is the panic message, never note text).
    #[must_use]
    pub fn internal(detail: impl Into<String>) -> Self {
        Self::new(Self::INTERNAL_TITLE, detail, false)
    }

    /// The non-retryable error for `send_turn`, `regenerate`, `edit_and_resend` and `continue_reply` while a reply
    /// is streaming in the same dialogue (`DialogueError::Busy`). FakeCore and cb-core both use it, so the
    /// conformance suite can recognise it with [`CoreError::is_busy`].
    #[must_use]
    pub fn busy() -> Self {
        Self::new(
            Self::BUSY_TITLE,
            "A reply is still being written. Stop it first, or wait for it to finish.",
            false,
        )
    }

    /// The error for saving an essay whose file another program changed. Both texts are kept as versions, and the one
    /// that was to be saved waits in the recovery journal, until the person chooses (`SaveReason::KeepMine`,
    /// `CoreApi::took_text`).
    #[must_use]
    pub fn changed_elsewhere() -> Self {
        Self::new(Self::CHANGED_ELSEWHERE_TITLE, "What you wrote is kept. Open the essay to choose between the two.", false)
    }

    /// The error for a folder that would get the name of another one. `place` is the folder that has it, `None` at the top
    /// level.
    #[must_use]
    pub fn name_taken(folder: &str, place: Option<&str>) -> Self {
        let detail = match place {
            Some(place) => format!("\u{201c}{place}\u{201d} already has a folder called \u{201c}{folder}\u{201d}."),
            None => format!("There is already a folder called \u{201c}{folder}\u{201d} here."),
        };
        Self::new(Self::NAME_TAKEN_TITLE, detail, false)
    }

    /// True for an error built by [`CoreError::name_taken`].
    #[must_use]
    pub fn is_name_taken(&self) -> bool {
        self.title == Self::NAME_TAKEN_TITLE
    }

    /// True for an error built by [`CoreError::changed_elsewhere`].
    #[must_use]
    pub fn is_changed_elsewhere(&self) -> bool {
        self.title == Self::CHANGED_ELSEWHERE_TITLE
    }

    /// True for an error built by [`CoreError::busy`].
    #[must_use]
    pub fn is_busy(&self) -> bool {
        self.title == Self::BUSY_TITLE
    }
}

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.detail.is_empty() {
            f.write_str(&self.title)
        } else {
            write!(f, "{}: {}", self.title, self.detail)
        }
    }
}

impl std::error::Error for CoreError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constructors_and_display() {
        let e = CoreError::new("Not saved", "essay.md is in use", true);
        assert!(e.retryable);
        assert_eq!(e.to_string(), "Not saved: essay.md is in use");
        assert_eq!(CoreError::new("Offline", "", false).to_string(), "Offline");

        assert_eq!(
            CoreError::core_stopped().title,
            CoreError::CORE_STOPPED_TITLE
        );
        assert!(!CoreError::core_stopped().retryable);
        assert_eq!(CoreError::internal("boom").detail, "boom");

        let busy = CoreError::busy();
        assert!(busy.is_busy());
        assert!(!busy.retryable);
        assert!(!CoreError::internal("x").is_busy());
    }

    #[test]
    fn core_error_is_a_std_error_and_thread_safe() {
        fn assert_error<E: std::error::Error + Send + Sync + Clone + 'static>() {}
        assert_error::<CoreError>();
    }
}
