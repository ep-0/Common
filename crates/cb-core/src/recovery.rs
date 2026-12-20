//! The lock-free [`RecoveryRegistry`] (§4.16, §6.4, §11).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use arc_swap::ArcSwap;
use cb_api::RecoveryRegistry;
use cb_docs::RecoveryJournal;
use cb_settings::AppDirs;
use cb_settings::fsx::Retry;
use cb_types::DocId;

/// Time budget of [`RecoveryRegistry::flush_all_sync`]: no new file is started after it.
const FLUSH_BUDGET: Duration = Duration::from_millis(50);

/// The latest unsaved text of one dirty document.
struct Slot {
    path: PathBuf,
    text: Arc<str>,
    revision: u64,
}

/// `ArcSwap`-based registry: writers `rcu()`, the flusher only `load()`s.
struct Registry {
    dir: PathBuf,
    slots: ArcSwap<HashMap<DocId, Arc<Slot>>>,
}

impl RecoveryRegistry for Registry {
    fn update(&self, doc: DocId, path: PathBuf, text: Arc<str>, revision: u64) {
        let slot = Arc::new(Slot {
            path,
            text,
            revision,
        });
        self.slots.rcu(|m| {
            let mut m = HashMap::clone(m);
            m.insert(doc, Arc::clone(&slot));
            m
        });
    }

    fn saved(&self, doc: DocId, revision: u64) {
        self.slots.rcu(|m| {
            let mut m = HashMap::clone(m);
            if m.get(&doc).is_some_and(|s| s.revision <= revision) {
                m.remove(&doc);
            }
            m
        });
    }

    fn moved(&self, doc: DocId, to: PathBuf) {
        self.slots.rcu(|m| {
            let mut m = HashMap::clone(m);
            if let Some(s) = m.get(&doc) {
                let s = Arc::new(Slot {
                    path: to.clone(),
                    text: Arc::clone(&s.text),
                    revision: s.revision,
                });
                m.insert(doc, s);
            }
            m
        });
    }

    fn flush_all_sync(&self) -> usize {
        let started = Instant::now();
        let slots = self.slots.load();
        let mut written = 0;
        for (doc, slot) in slots.iter() {
            if started.elapsed() > FLUSH_BUDGET {
                break;
            }
            // As the recovery journal has it, which is who reads it when the app starts again.
            let journal = RecoveryJournal::open(self.dir.clone());
            if journal.is_ok_and(|j| j.write_with(*doc, &slot.path, &slot.text, Retry::None).is_ok()) {
                written += 1;
            }
        }
        written
    }
}

/// Created by `main()` BEFORE [`start`](crate::start), so the panic hook can be installed first and can flush it.
///
/// The registry keeps the latest unsaved text of each dirty document in memory. Slots live in an
/// `ArcSwap<HashMap<DocId, Arc<Slot>>>` that `update`/`saved`/`moved` replace with `rcu()`; `flush_all_sync` only
/// `load()`s it, so a panic raised while `update` runs can never deadlock the panic hook. `flush_all_sync` writes
/// `<recovery>\<doc>.md` for unjournaled slots with `cb_settings::fsx::Retry::None` (one attempt per file, never sleeps)
/// and stops starting new files after 50 ms.
pub fn new_recovery_registry(dirs: &AppDirs) -> Arc<dyn RecoveryRegistry> {
    // TODO(prototype): skip slots the 2 s recovery journal already holds.
    Arc::new(Registry {
        dir: dirs.recovery.clone(),
        slots: ArcSwap::from_pointee(HashMap::new()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_saved_and_flush() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let reg = Registry {
            dir: tmp.path().to_path_buf(),
            slots: ArcSwap::from_pointee(HashMap::new()),
        };
        let d = DocId::new();
        reg.update(d, PathBuf::from("a.md"), Arc::from("hello"), 2);
        reg.saved(d, 1); // older revision keeps the slot
        assert_eq!(reg.flush_all_sync(), 1);
        let journal = RecoveryJournal::open(tmp.path().to_path_buf()).expect("journal");
        assert_eq!(journal.read(d).expect("read").as_deref(), Some("hello"));
        reg.saved(d, 2);
        assert_eq!(reg.flush_all_sync(), 0);
    }
}
