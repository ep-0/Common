//! Collections and folios: create, rename, remove, add, remove member, reorder; lookup by id or by name
//! (case-insensitive, for `in:<name>`).

use cb_types::{
    AsideNote, CollectionId, CollectionKind, CollectionRef, CollectionView, CoreEvent, DocId,
    EntryId, Folio,
};

use super::state::{FakeCollection, FakeEntry, Fx, State, not_found, refused};
use super::text;
use crate::CoreError;

impl State {
    pub(super) fn collections_view(&self) -> Vec<CollectionView> {
        self.collections
            .iter()
            .map(|c| {
                let count = self
                    .entries
                    .values()
                    .filter(|e| !e.trashed && self.collection_contains(c, e))
                    .count();
                CollectionView {
                    id: c.id,
                    name: c.name.clone(),
                    kind: c.kind.clone(),
                    count: u32::try_from(count).unwrap_or(u32::MAX),
                }
            })
            .collect()
    }

    pub(super) fn collection_by_ref(&self, r: &CollectionRef) -> Option<&FakeCollection> {
        match r {
            CollectionRef::Id(id) => self.collections.iter().find(|c| c.id == *id),
            CollectionRef::Name(name) => {
                let want = text::casefold(name.trim());
                self.collections
                    .iter()
                    .find(|c| text::casefold(&c.name) == want)
            }
        }
    }

    /// Manual collections and folios hold their members; a smart collection matches its query's words.
    pub(super) fn collection_contains(&self, c: &FakeCollection, e: &FakeEntry) -> bool {
        match &c.kind {
            CollectionKind::Smart { query } => {
                let hay = e.haystack();
                let terms = text::terms(query);
                !terms.is_empty() && terms.iter().all(|t| hay.contains(t.as_str()))
            }
            CollectionKind::Manual | CollectionKind::Folio { .. } => {
                c.members.contains(&e.detail.summary.id)
            }
        }
    }

    fn check_name(&self, name: &str, except: Option<CollectionId>) -> Result<String, CoreError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(refused("Not saved", "A collection needs a name."));
        }
        let want = text::casefold(name);
        if self
            .collections
            .iter()
            .any(|c| Some(c.id) != except && text::casefold(&c.name) == want)
        {
            return Err(refused(
                "Not saved",
                format!("There is already a collection named \"{name}\"."),
            ));
        }
        Ok(name.to_owned())
    }

    fn collection_mut(&mut self, c: CollectionId) -> Result<&mut FakeCollection, CoreError> {
        self.collections
            .iter_mut()
            .find(|x| x.id == c)
            .ok_or_else(|| not_found("collection"))
    }

    pub(super) fn create_collection(
        &mut self,
        name: &str,
        kind: CollectionKind,
    ) -> Result<CollectionView, CoreError> {
        // An essay has one, whatever it is called.
        let id = if let CollectionKind::Folio { doc } = kind {
            self.folio_for_doc(doc, name)
        } else {
            let name = self.check_name(name, None)?;
            let id = CollectionId::new();
            self.collections.push(FakeCollection {
                id,
                name,
                kind,
                members: Vec::new(),
            });
            id
        };
        self.collections_view()
            .into_iter()
            .find(|v| v.id == id)
            .ok_or_else(|| not_found("collection"))
    }

    pub(super) fn rename_collection(
        &mut self,
        c: CollectionId,
        name: &str,
    ) -> Result<(), CoreError> {
        let name = self.check_name(name, Some(c))?;
        self.collection_mut(c)?.name = name;
        Ok(())
    }

    /// Folios cannot be removed while their document exists (§4.4 `Collections::remove`).
    pub(super) fn remove_collection(&mut self, c: CollectionId) -> Result<(), CoreError> {
        let kind = self.collection_mut(c)?.kind.clone();
        if let CollectionKind::Folio { doc } = kind
            && self.library.meta(doc).is_some()
        {
            return Err(refused(
                "Not removed",
                "A folio stays while its document exists.",
            ));
        }
        self.collections.retain(|x| x.id != c);
        Ok(())
    }

    /// Appends `e`; adding to a folio is a user action, so the entry leaves the Inbox.
    pub(super) fn add_to_collection(
        &mut self,
        c: CollectionId,
        e: EntryId,
        fx: &mut Fx,
    ) -> Result<(), CoreError> {
        self.entry(e)?;
        let coll = self.collection_mut(c)?;
        if matches!(coll.kind, CollectionKind::Smart { .. }) {
            return Err(refused(
                "Not added",
                "A smart collection fills itself from its query.",
            ));
        }
        if !coll.members.contains(&e) {
            coll.members.push(e);
        }
        let entry = self.entry_mut(e)?;
        entry.touch(true);
        fx.emit(CoreEvent::EntryUpdated(entry.detail.summary.clone()));
        Ok(())
    }

    pub(super) fn remove_from_collection(
        &mut self,
        c: CollectionId,
        e: EntryId,
        fx: &mut Fx,
    ) -> Result<(), CoreError> {
        self.collection_mut(c)?.members.retain(|m| *m != e);
        fx.emit(CoreEvent::EntryUpdated(self.entry(e)?.detail.summary.clone()));
        Ok(())
    }

    /// The notes set aside for an essay, without those in the trash.
    pub(super) fn folio(&self, doc: DocId) -> Folio {
        let Some(c) = self.collections.iter().find(|c| c.kind == CollectionKind::Folio { doc }) else {
            return Folio::default();
        };
        let live = c.members.iter().filter_map(|id| self.entries.get(id)).filter(|e| !e.trashed);
        let notes = live.map(|e| AsideNote {
            entry: e.detail.summary.clone(),
            in_text: e.detail.placements.iter().any(|p| p.doc == doc),
        });
        Folio { id: Some(c.id), notes: notes.collect() }
    }

    /// Moves `e` directly after `after` (`None` = first).
    pub(super) fn reorder_collection(
        &mut self,
        c: CollectionId,
        e: EntryId,
        after: Option<EntryId>,
    ) -> Result<(), CoreError> {
        let coll = self.collection_mut(c)?;
        if !coll.members.contains(&e) {
            return Err(refused("Not moved", "That note isn't in this collection."));
        }
        if after == Some(e) {
            return Ok(());
        }
        if let Some(a) = after
            && !coll.members.contains(&a)
        {
            return Err(refused(
                "Not moved",
                "The note to place it after isn't in this collection.",
            ));
        }
        coll.members.retain(|m| *m != e);
        let at = match after {
            None => 0,
            Some(a) => coll
                .members
                .iter()
                .position(|m| *m == a)
                .map_or(coll.members.len(), |p| p + 1),
        };
        coll.members.insert(at, e);
        Ok(())
    }

    /// The document's folio, created with the first note that is set aside.
    pub(super) fn folio_for_doc(&mut self, doc: DocId, title: &str) -> CollectionId {
        if let Some(c) = self
            .collections
            .iter()
            .find(|c| c.kind == CollectionKind::Folio { doc })
        {
            return c.id;
        }
        let mut name = title.trim().to_owned();
        if name.is_empty() {
            name = "Folio".to_owned();
        }
        let base = name.clone();
        let mut n = 2;
        while self
            .collections
            .iter()
            .any(|c| text::casefold(&c.name) == text::casefold(&name))
        {
            name = format!("{base} ({n})");
            n += 1;
        }
        let id = CollectionId::new();
        self.collections.push(FakeCollection {
            id,
            name,
            kind: CollectionKind::Folio { doc },
            members: Vec::new(),
        });
        id
    }
}
