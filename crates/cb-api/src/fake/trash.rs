//! The trash of FakeCore: what was deleted, bringing it back, and deleting it for good.

use cb_types::{CoreEvent, DeleteMode, EntryId, TrashItem, TrashKind, TrashRef, sort_trash};

use super::state::{Fx, KeyOwner, State};
use super::text;
use crate::CoreError;

impl State {
    /// A note the person deleted; one that was merged into another is none.
    fn thrown_away(&self, id: EntryId) -> bool {
        self.entries.get(&id).is_some_and(|e| {
            let key = text::casefold(&e.detail.summary.cite_key);
            e.trashed && !matches!(self.keys.get(&key), Some(KeyOwner::Alias(_)))
        })
    }

    pub(super) fn trash(&self) -> Vec<TrashItem> {
        let notes = self.entries.iter().filter(|(id, _)| self.thrown_away(**id)).map(|(id, e)| TrashItem {
            what: TrashRef::Note(*id),
            kind: TrashKind::Note,
            title: e.detail.summary.title.clone(),
            deleted_at: Some(e.detail.summary.updated_at),
            holds: None,
        });
        let dialogues = self.deleted_dialogues().into_iter().map(|t| TrashItem {
            what: TrashRef::Dialogue(t.dialogue.id),
            kind: TrashKind::Dialogue,
            title: t.dialogue.title,
            deleted_at: Some(t.deleted_at),
            holds: None,
        });
        let files = self.library.trashed().into_iter().map(|(path, title, holds, deleted_at)| TrashItem {
            what: TrashRef::File(path),
            kind: if holds.is_some() { TrashKind::Folder } else { TrashKind::Essay },
            title,
            deleted_at,
            holds,
        });
        let lessons = self.trashed_lessons().map(|(id, title, deleted_at)| TrashItem {
            what: TrashRef::Lessons(id),
            kind: TrashKind::Lessons,
            title,
            deleted_at: Some(deleted_at),
            holds: None,
        });
        let mut all: Vec<TrashItem> = notes.chain(dialogues).chain(files).chain(lessons).collect();
        sort_trash(&mut all);
        all
    }

    pub(super) fn restore_from_trash(&mut self, what: TrashRef, fx: &mut Fx) -> Result<(), CoreError> {
        match what {
            TrashRef::Note(id) => self.delete_entry(id, DeleteMode::Restore, fx),
            TrashRef::Dialogue(id) => self.restore_dialogue(id, fx),
            TrashRef::File(path) => {
                let (to, moves) = self.library.put_back(&path, None)?;
                self.path_moved(&path, &to, moves, false, fx);
                Ok(())
            }
            TrashRef::Lessons(id) => self.restore_lessons(id, fx),
        }
    }

    pub(super) fn delete_for_good(&mut self, what: Vec<TrashRef>, fx: &mut Fx) -> u32 {
        let mut gone = 0;
        for w in what {
            let deleted = match w {
                TrashRef::Note(id) => self.thrown_away(id) && self.entries.remove(&id).is_some(),
                TrashRef::Dialogue(id) => {
                    let there = self.dialogues.get(&id).is_some_and(|d| d.deleted_at.is_some());
                    there && self.dialogues.remove(&id).is_some()
                }
                TrashRef::File(path) => self.library.delete_for_good(&path),
                TrashRef::Lessons(id) => self.purge_lessons(id),
            };
            gone += u32::from(deleted);
        }
        if gone > 0 {
            fx.emit(CoreEvent::ListsChanged);
        }
        gone
    }
}
