//! The reading list of FakeCore, and its note to come back to.

use std::time::Duration;

use cb_types::{CoreEvent, EarlierNote, EntryId, ReadingItem, ResourceId, Timestamp, same_reading};

use super::state::{Fx, State};

impl State {
    pub(super) fn reading_list(&self) -> Vec<ReadingItem> {
        let mut all = self.reading_list.clone();
        for item in &mut all {
            let there = item.from.as_ref().and_then(|f| self.entries.get(&f.note)).filter(|e| !e.trashed);
            item.from = item.from.take().filter(|_| there.is_some());
        }
        all.sort_by_key(|i| std::cmp::Reverse(i.added_at));
        all
    }

    pub(super) fn put_on_reading_list(&mut self, mut item: ReadingItem, fx: &mut Fx) -> ResourceId {
        if let Some(ix) = self.reading_list.iter().position(|i| same_reading(&i.resource, &item.resource)) {
            let old = self.reading_list.remove(ix);
            item.resource.id = old.resource.id;
            item.from = item.from.or(old.from);
        }
        let id = item.resource.id;
        self.reading_list.push(item);
        fx.emit(CoreEvent::ReadingListChanged);
        id
    }

    pub(super) fn remove_from_reading_list(&mut self, id: ResourceId, fx: &mut Fx) {
        self.reading_list.retain(|i| i.resource.id != id);
        fx.emit(CoreEvent::ReadingListChanged);
    }

    /// As the real one, without its little chance.
    pub(super) fn earlier_note(&mut self, another: bool) -> Option<EarlierNote> {
        let there = |st: &State, id: EntryId| st.entries.get(&id).is_some_and(|e| !e.trashed && !e.detail.summary.archived);
        if !another && let Some((id, hidden)) = self.earlier {
            if hidden {
                return None;
            }
            if there(self, id) {
                return self.as_earlier(id);
            }
        }
        if self.entries.keys().filter(|id| there(self, **id)).count() < 10 {
            return None;
        }
        let before = Timestamp::now() - Duration::from_secs(14 * 86_400);
        let today = self.earlier.map(|(id, _)| id);
        let id = self
            .entries
            .iter()
            .filter(|(id, e)| there(self, **id) && Some(**id) != today && e.detail.summary.created_at < before)
            .min_by_key(|(_, e)| (e.detail.summary.last_seen_at, e.detail.summary.created_at))
            .map(|(id, _)| *id)?;
        if !another {
            self.earlier = Some((id, false));
        }
        self.mark_seen(id);
        self.as_earlier(id)
    }

    fn as_earlier(&self, id: EntryId) -> Option<EarlierNote> {
        let e = self.entries.get(&id)?;
        Some(EarlierNote { id, text: e.original(), created_at: e.detail.summary.created_at })
    }

    pub(super) fn hide_earlier_note(&mut self) {
        if let Some((_, hidden)) = &mut self.earlier {
            *hidden = true;
        }
    }
}
