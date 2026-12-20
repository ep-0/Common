//! Which essays use a note, kept true as they change: an inserted note counts while its words, or a link to it, are in
//! the essay.

use std::collections::HashSet;
use std::sync::{Mutex, PoisonError};

use cb_store::{CitationRef, StoreError};
use cb_text::md;
use cb_types::{CoreEvent, DocId, EntryDetail, EntryId, InsertFormat, InsertKind, InsertPayload, InsertTarget};

use crate::api::Core;

/// A note whose words went from an essay while the app runs. Undo, or pasting what was cut, brings them back.
pub(crate) struct Gone {
    doc: DocId,
    entry: EntryId,
    kind: InsertKind,
    words: String,
}

pub(crate) type GoneNotes = Mutex<Vec<Gone>>;

/// How much of a note has to be left in the essay. People go on working on the words.
const SAME: f32 = 0.8;

fn reads(text: &str, words: &str) -> bool {
    let words = words.trim();
    !words.is_empty()
        && (text.contains(words) || cb_faithful::align_verbatim(text, words).is_some_and(|(_, same)| same >= SAME))
}

/// Looks through an essay that was just saved. Failing is no reason to say that the essay was not.
pub(crate) async fn look(c: &Core, doc: DocId, text: &str) {
    if let Err(e) = look_through(c, doc, text).await {
        tracing::warn!(%e, "could not tell which notes an essay uses");
    }
}

async fn look_through(c: &Core, doc: DocId, text: &str) -> Result<(), StoreError> {
    let docs = c.store.docs();
    let rows = docs.uses(doc).await?;
    let links: HashSet<EntryId> = md::entry_links(text).into_iter().map(|(id, _)| id).collect();
    let back = came_back(&c.gone_notes, doc, text);
    if rows.is_empty() && links.is_empty() && back.is_empty() {
        return Ok(());
    }
    let keys: HashSet<String> = md::cite_keys(text).into_iter().map(|(key, _)| key.to_lowercase()).collect();
    let mut present = Vec::new();
    let mut changed = HashSet::new();
    for (row, words) in rows {
        let by_mark = row.resource.is_some()
            || links.contains(&row.entry)
            || row.cite_key.as_ref().is_some_and(|k| keys.contains(&k.to_lowercase()));
        let words = match (words, row.kind) {
            (Some(words), _) => Some(words),
            (None, InsertKind::Quote | InsertKind::NoteText) if !by_mark => original(c, row.entry).await?,
            _ => None,
        };
        if by_mark || words.as_ref().is_some_and(|w| reads(text, w)) {
            present.push(row);
        } else {
            changed.insert(row.entry);
            if let Some(words) = words {
                let gone = Gone { doc, entry: row.entry, kind: row.kind, words };
                c.gone_notes.lock().unwrap_or_else(PoisonError::into_inner).push(gone);
            }
        }
    }
    for entry in links {
        if !present.iter().any(|p| p.entry == entry) {
            changed.insert(entry);
            present.push(CitationRef { entry, resource: None, kind: InsertKind::Link, cite_key: None });
        }
    }
    for Gone { entry, kind, words, .. } in back {
        let format = match kind {
            InsertKind::Quote => InsertFormat::BlockQuote,
            _ => InsertFormat::OwnWords { force_original: false },
        };
        let payload = InsertPayload {
            target: InsertTarget::Entry(entry),
            format,
            text: words,
            cite_key: None,
            footnote_definition: None,
            warning: None,
        };
        // The note may have been deleted since.
        if docs.record_citation(doc, payload).await.is_ok() {
            changed.insert(entry);
            present.push(CitationRef { entry, resource: None, kind: format.kind(), cite_key: None });
        }
    }
    if changed.is_empty() {
        return Ok(());
    }
    docs.reconcile_citations(doc, present).await?;
    for entry in changed {
        if let Some(s) = c.store.entries().summary(entry).await? {
            c.emit(CoreEvent::EntryUpdated(s));
        }
    }
    Ok(())
}

/// Takes out the notes whose words are in `doc` again.
fn came_back(gone: &GoneNotes, doc: DocId, text: &str) -> Vec<Gone> {
    let mut gone = gone.lock().unwrap_or_else(PoisonError::into_inner);
    let (back, still): (Vec<Gone>, Vec<Gone>) =
        std::mem::take(&mut *gone).into_iter().partition(|g| g.doc == doc && reads(text, &g.words));
    *gone = still;
    back
}

/// The note as it was written.
async fn original(c: &Core, entry: EntryId) -> Result<Option<String>, StoreError> {
    let detail = c.store.entries().detail(entry).await?;
    Ok(detail.and_then(|d| d.originals.into_iter().max_by_key(|o| o.version)).map(|o| o.text))
}

/// Leaves out the essays in the trash.
pub(crate) async fn without_deleted(c: &Core, mut note: EntryDetail) -> EntryDetail {
    let mut kept = Vec::with_capacity(note.placements.len());
    for p in std::mem::take(&mut note.placements) {
        let deleted = c.doc_meta(p.doc).await.is_ok_and(|m| c.library_of(&m.path).in_trash(&m.path));
        if !deleted {
            kept.push(p);
        }
    }
    note.placements = kept;
    note
}
