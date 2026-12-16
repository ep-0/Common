//! The lock-free [`RecoveryRegistry`] (§4.16, §6.4, §11).

use std::sync::Arc;

use cb_api::RecoveryRegistry;
use cb_settings::AppDirs;

/// Created by `main()` BEFORE [`start`](crate::start), so the panic hook can be installed first and can flush it.
///
/// The registry keeps the latest unsaved text of each dirty document in memory. Slots live in an
/// `ArcSwap<HashMap<DocId, Arc<Slot>>>` that `update`/`saved`/`moved` replace with `rcu()`; `flush_all_sync` only
/// `load()`s it, so a panic raised while `update` runs can never deadlock the panic hook. `flush_all_sync` writes
/// `<recovery>\<doc>.md` for unjournaled slots with `cb_settings::fsx::Retry::None` (one attempt per file, never sleeps)
/// and stops starting new files after 50 ms.
pub fn new_recovery_registry(dirs: &AppDirs) -> Arc<dyn RecoveryRegistry> {
    todo!("core")
}
