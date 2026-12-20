//! FakeCore's `RecoveryRegistry`: the same lock-free shape as cb-core's (slots in an `ArcSwap` map replaced with
//! `rcu`, flushed with plain loads), but `flush_all_sync` "writes" into an in-memory journal instead of
//! `recovery\<doc>.md`. The journal is what `recovery_items`, `open_doc` and `resolve_recovery` read.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use arc_swap::ArcSwap;
use cb_types::{DocId, RecoveryItem, Timestamp};

use crate::RecoveryRegistry;

/// `flush_all_sync` stops starting new journal files after this long (§4.16).
const FLUSH_BUDGET: Duration = Duration::from_millis(50);

struct Slot {
    path: PathBuf,
    text: Arc<str>,
    revision: u64,
    journaled: bool,
}

#[derive(Default)]
pub(super) struct FakeRecovery {
    slots: ArcSwap<HashMap<DocId, Arc<Slot>>>,
    journal: ArcSwap<HashMap<DocId, RecoveryItem>>,
}

impl FakeRecovery {
    /// Every journaled document, oldest journal first.
    pub(super) fn items(&self) -> Vec<RecoveryItem> {
        let mut items: Vec<RecoveryItem> = self.journal.load().values().cloned().collect();
        items.sort_by_key(|i| (i.journal_time, i.doc));
        items
    }

    pub(super) fn item(&self, doc: DocId) -> Option<RecoveryItem> {
        self.journal.load().get(&doc).cloned()
    }

    /// Puts text that could not be saved in the journal.
    pub(super) fn keep(&self, doc: DocId, path: PathBuf, text: String) {
        let item = RecoveryItem { doc, path, journal_text: text, journal_time: Timestamp::now(), file_time: None };
        self.journal.rcu(|journal| {
            let mut next = HashMap::clone(journal);
            next.insert(doc, item.clone());
            next
        });
    }

    /// Deletes the journal of `doc` (Discard, or a successful save). Returns whether one existed.
    pub(super) fn discard(&self, doc: DocId) -> bool {
        let before = self.journal.rcu(|journal| {
            let mut next = HashMap::clone(journal);
            next.remove(&doc);
            next
        });
        before.contains_key(&doc)
    }

    /// The journal (and the slot) follow a renamed, moved or saved-as document.
    fn move_journal(&self, doc: DocId, to: &PathBuf) {
        self.journal.rcu(|journal| {
            let mut next = HashMap::clone(journal);
            if let Some(item) = next.get_mut(&doc) {
                item.path.clone_from(to);
            }
            next
        });
    }
}

impl RecoveryRegistry for FakeRecovery {
    fn update(&self, doc: DocId, path: PathBuf, text: Arc<str>, revision: u64) {
        self.slots.rcu(|slots| {
            let mut next = HashMap::clone(slots);
            let stale = next.get(&doc).is_some_and(|s| s.revision > revision);
            if !stale {
                next.insert(
                    doc,
                    Arc::new(Slot {
                        path: path.clone(),
                        text: Arc::clone(&text),
                        revision,
                        journaled: false,
                    }),
                );
            }
            next
        });
    }

    fn saved(&self, doc: DocId, revision: u64) {
        self.slots.rcu(|slots| {
            let mut next = HashMap::clone(slots);
            if next.get(&doc).is_some_and(|s| s.revision <= revision) {
                next.remove(&doc);
            }
            next
        });
    }

    fn moved(&self, doc: DocId, to: PathBuf) {
        self.slots.rcu(|slots| {
            let mut next = HashMap::clone(slots);
            if let Some(slot) = next.get(&doc) {
                let moved = Slot {
                    path: to.clone(),
                    text: Arc::clone(&slot.text),
                    revision: slot.revision,
                    journaled: slot.journaled,
                };
                next.insert(doc, Arc::new(moved));
            }
            next
        });
        self.move_journal(doc, &to);
    }

    fn flush_all_sync(&self) -> usize {
        let started = Instant::now();
        let slots = self.slots.load_full();
        let mut written: Vec<(DocId, Arc<Slot>)> = Vec::new();
        for (doc, slot) in slots.iter() {
            if slot.journaled {
                continue;
            }
            if started.elapsed() >= FLUSH_BUDGET {
                break;
            }
            let item = RecoveryItem {
                doc: *doc,
                path: slot.path.clone(),
                journal_text: slot.text.to_string(),
                journal_time: Timestamp::now(),
                file_time: None,
            };
            self.journal.rcu(|journal| {
                let mut next = HashMap::clone(journal);
                next.insert(*doc, item.clone());
                next
            });
            written.push((*doc, Arc::clone(slot)));
        }
        if !written.is_empty() {
            // Mark the flushed slots journaled, unless an update replaced them meanwhile.
            self.slots.rcu(|current| {
                let mut next = HashMap::clone(current);
                for (doc, flushed) in &written {
                    if let Some(slot) = next.get(doc)
                        && Arc::ptr_eq(slot, flushed)
                    {
                        let journaled = Slot {
                            path: slot.path.clone(),
                            text: Arc::clone(&slot.text),
                            revision: slot.revision,
                            journaled: true,
                        };
                        next.insert(*doc, Arc::new(journaled));
                    }
                }
                next
            });
        }
        written.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_follow_revisions_and_moves() {
        let reg = FakeRecovery::default();
        let doc = DocId::new();
        reg.update(doc, PathBuf::from(r"C:\l\a.md"), Arc::from("v2"), 2);
        reg.update(doc, PathBuf::from(r"C:\l\a.md"), Arc::from("v1"), 1);
        assert_eq!(reg.flush_all_sync(), 1);
        assert_eq!(
            reg.item(doc).map(|i| i.journal_text),
            Some("v2".to_owned()),
            "an older revision never wins"
        );
        assert_eq!(
            reg.flush_all_sync(),
            0,
            "journaled slots are not written again"
        );

        reg.moved(doc, PathBuf::from(r"C:\l\b.md"));
        assert_eq!(
            reg.item(doc).map(|i| i.path),
            Some(PathBuf::from(r"C:\l\b.md"))
        );

        reg.update(doc, PathBuf::from(r"C:\l\b.md"), Arc::from("v3"), 3);
        reg.saved(doc, 2);
        assert_eq!(
            reg.flush_all_sync(),
            1,
            "saving an older revision keeps the newer slot"
        );
        reg.saved(doc, 3);
        assert_eq!(reg.flush_all_sync(), 0);

        assert!(reg.discard(doc));
        assert!(!reg.discard(doc));
        assert!(reg.items().is_empty());
    }
}
