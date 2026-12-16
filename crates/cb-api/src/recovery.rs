//! `RecoveryRegistry`: the in-memory copy of every dirty document, flushed synchronously at quit.

use std::path::PathBuf;
use std::sync::Arc;

use cb_types::DocId;

/// Latest unsaved text of each dirty document, kept in memory so it can be flushed synchronously at quit.
///
/// Lock-free for the flusher: slots live in an `ArcSwap<HashMap<DocId, Arc<Slot>>>` that `update`/`saved`/`moved`
/// replace with `rcu()`; `flush_all_sync` only `load()`s it. A panic raised on the main thread while `update()` runs
/// therefore can never deadlock the panic hook (there is no lock to hold), and the hook always reaches `kill.fire()`
/// first (§6.4). Implemented by cb-core (`cb_core::new_recovery_registry`), created by `main()` before the panic hook.
pub trait RecoveryRegistry: Send + Sync {
    /// Called by the editor after each debounced edit.
    fn update(&self, doc: DocId, path: PathBuf, text: Arc<str>, revision: u64);
    /// Clears the slot if the revision matches (a newer edit keeps it).
    fn saved(&self, doc: DocId, revision: u64);
    /// Rename, move, Save As: the slot follows the document.
    fn moved(&self, doc: DocId, to: PathBuf);
    /// Writes `recovery\<doc>.md` for unjournaled slots with `fsx::Retry::None` (one attempt per file, never sleeps)
    /// and stops starting new files after 50 ms; a file that hits a sharing violation is skipped (its 2 s journal
    /// remains). Returns the number of files written.
    fn flush_all_sync(&self) -> usize;
}
