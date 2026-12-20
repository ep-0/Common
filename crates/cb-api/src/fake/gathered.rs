//! Questions that gather notes, in FakeCore: shared words decide instead of a model. What the person left out or put
//! in by hand stays as in the real one.

use cb_types::{CoreEvent, EntryId, EntryKind, EntrySummary};

use super::state::{Fx, State, refused};
use super::text;

/// One note and one question.
pub(super) struct Gathered {
    question: EntryId,
    entry: EntryId,
    bears: usize,
    /// The version of the question it was judged for.
    judged: Option<u32>,
    by_hand: bool,
    left_out: bool,
}

/// Asked about at once, as in the real one.
const AT_ONCE: usize = 10;

impl State {
    pub(super) fn bears_on(&self, question: EntryId) -> Vec<EntrySummary> {
        let mut there: Vec<&Gathered> = self
            .gathered
            .iter()
            .filter(|g| g.question == question && !g.left_out && (g.by_hand || g.bears > 0))
            .collect();
        there.sort_by_key(|g| (!g.by_hand, std::cmp::Reverse(g.bears)));
        let shown = there.into_iter().filter_map(|g| self.entries.get(&g.entry));
        shown.filter(|e| !e.trashed && !e.detail.summary.archived).map(|e| e.detail.summary.clone()).collect()
    }

    /// Looks for notes that share words with the question. Nothing new while no model answers.
    pub(super) fn gather_for(&mut self, question: EntryId, fx: &mut Fx) -> Vec<EntrySummary> {
        let Some(q) = self.entries.get(&question).filter(|_| self.host_up()) else {
            return self.bears_on(question);
        };
        let (version, want) = (q.original_version(), text::content_terms(&q.original()));
        let mut found: Vec<(EntryId, usize)> = Vec::new();
        for (id, e) in &self.entries {
            let s = &e.detail.summary;
            let decided = self
                .gathered
                .iter()
                .any(|g| g.question == question && g.entry == *id && (g.judged == Some(version) || g.by_hand || g.left_out));
            if *id == question || decided || e.trashed || s.archived || s.kind == EntryKind::Question {
                continue;
            }
            let have = text::content_terms(&e.original());
            let shared = want.iter().filter(|w| have.contains(w)).count();
            let known = self.gathered.iter().any(|g| g.question == question && g.entry == *id);
            if shared > 0 || known {
                found.push((*id, shared));
            }
        }
        found.sort_by_key(|(id, shared)| (std::cmp::Reverse(*shared), self.entries[id].seq));
        found.truncate(AT_ONCE);
        for (entry, bears) in &found {
            let g = self.gathered_mut(question, *entry);
            (g.bears, g.judged) = (*bears, Some(version));
        }
        if !found.is_empty() {
            fx.emit(CoreEvent::GatheredChanged(question));
        }
        self.bears_on(question)
    }

    fn gathered_mut(&mut self, question: EntryId, entry: EntryId) -> &mut Gathered {
        let at = self.gathered.iter().position(|g| g.question == question && g.entry == entry);
        let at = at.unwrap_or_else(|| {
            self.gathered.push(Gathered { question, entry, bears: 0, judged: None, by_hand: false, left_out: false });
            self.gathered.len() - 1
        });
        &mut self.gathered[at]
    }

    pub(super) fn leave_out(
        &mut self,
        question: EntryId,
        entry: EntryId,
        out: bool,
        fx: &mut Fx,
    ) -> Result<(), crate::CoreError> {
        (self.entry(question)?, self.entry(entry)?);
        self.gathered_mut(question, entry).left_out = out;
        fx.emit(CoreEvent::GatheredChanged(question));
        Ok(())
    }

    pub(super) fn put_to(&mut self, question: EntryId, entry: EntryId, fx: &mut Fx) -> Result<(), crate::CoreError> {
        (self.entry(question)?, self.entry(entry)?);
        if question == entry {
            return Err(refused("Could not add the note", "That is the question itself."));
        }
        let g = self.gathered_mut(question, entry);
        (g.by_hand, g.left_out) = (true, false);
        fx.emit(CoreEvent::GatheredChanged(question));
        Ok(())
    }
}
