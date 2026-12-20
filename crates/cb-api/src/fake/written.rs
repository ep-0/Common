//! What was written earlier about a passage: the essays in the library are looked through as the real core does, with every
//! telling word worth the same.

use cb_text::written::{About, one_of_each, telling_words};
use cb_types::{DocId, EarlierPassage};

use super::state::State;

impl State {
    pub(super) fn written_before(&self, doc: Option<DocId>, passage: &str) -> Vec<EarlierPassage> {
        let mut essays = self.library.indexed_docs();
        essays.retain(|(id, meta, _)| Some(*id) != doc && !self.library.in_trash(&meta.path));
        // They are kept in no order, and two may be as good as each other.
        essays.sort_by(|a, b| a.1.title.cmp(&b.1.title));
        let texts: Vec<_> = essays.into_iter().map(|(id, meta, text)| ((id, meta.title), text)).collect();
        let weighted: Vec<(String, f32)> = telling_words(passage).into_iter().map(|w| (w, 1.)).collect();
        let found = one_of_each(About::new(passage, &weighted).look_in(&texts), 3);
        found.into_iter().map(|f| EarlierPassage { doc: f.essay.0, title: f.essay.1, words: f.words }).collect()
    }
}
