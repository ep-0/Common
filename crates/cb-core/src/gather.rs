//! Questions that gather notes: the ones that bear on a question, not all that share its subject.

use std::sync::Arc;

use cb_api::CoreError;
use cb_types::{CoreEvent, EntryId, EntrySummary};

use crate::api::{Ce as _, Core};

/// How many notes near in meaning, and how many found by their words, are looked at.
const NEAR: usize = 12;
/// How near they have to be. Lower than for related notes: an objection is seldom said in the words of the question.
const NEAR_ENOUGH: f32 = 0.4;
/// The model is asked about this many at once.
const AT_ONCE: usize = 10;

pub(crate) async fn known(c: &Core, question: EntryId) -> Result<Vec<EntrySummary>, CoreError> {
    c.store.entries().gathered(question).await.ce("Could not read the notes for this question")
}

/// Looks for notes that were not judged yet, asks about them, and gives what is known then. Without the model that is
/// what was known before.
pub(crate) async fn look(c: &Arc<Core>, question: EntryId) -> Result<Vec<EntrySummary>, CoreError> {
    let entries = c.store.entries();
    let Some((version, words)) = entries.wording(question).await.ce("Could not read the question")? else {
        return Ok(Vec::new());
    };
    let mut near: Vec<EntryId> = Vec::new();
    match c.semantic.related(question, NEAR, NEAR_ENOUGH).await {
        Ok(found) => near.extend(found.into_iter().map(|(id, _)| id)),
        Err(error) => tracing::debug!(%error, "no notes near in meaning"),
    }
    match c.semantic.suggest_for_passage(&words, &[question], NEAR).await {
        Ok(found) => {
            // One of each in turn: either may know something the other does not.
            let by_words = found.into_iter().map(|(id, ..)| id);
            let by_meaning = std::mem::take(&mut near);
            let mut by_meaning = by_meaning.into_iter();
            let mut by_words = by_words.peekable();
            loop {
                let before = near.len();
                near.extend(by_meaning.next());
                near.extend(by_words.next());
                if near.len() == before {
                    break;
                }
            }
        }
        Err(error) => tracing::debug!(%error, "no notes found by words"),
    }
    let new = entries.not_judged(question, version, near, AT_ONCE).await.ce("Could not read the notes")?;
    let texts: Vec<String> = new.iter().map(as_shown).collect();
    match c.enricher.what_bears(question, &words, &texts).await {
        Ok(Some(strengths)) if !texts.is_empty() => {
            let judged = new.iter().map(|n| n.id).zip(strengths).collect();
            entries.put_judged(question, version, judged).await.ce("Could not keep the notes for this question")?;
            c.emit(CoreEvent::GatheredChanged(question));
        }
        Ok(_) => {}
        Err(error) => tracing::debug!(%error, "nobody to ask which notes bear on a question"),
    }
    known(c, question).await
}

/// A note as the model sees it, with whose words they are: an answer that somebody gave is worth something.
fn as_shown(n: &EntrySummary) -> String {
    match n.author.as_deref().filter(|a| !n.display_text.contains(a)) {
        Some(author) => format!("{} \u{2014} {author}", n.display_text),
        None => n.display_text.clone(),
    }
}

pub(crate) async fn leave_out(c: &Core, question: EntryId, entry: EntryId, out: bool) -> Result<(), CoreError> {
    c.store.entries().leave_out(question, entry, out).await.ce("Could not leave it out")?;
    c.emit(CoreEvent::GatheredChanged(question));
    Ok(())
}

pub(crate) async fn put_to(c: &Core, question: EntryId, entry: EntryId) -> Result<(), CoreError> {
    c.store.entries().put_to(question, entry).await.ce("Could not add the note")?;
    c.emit(CoreEvent::GatheredChanged(question));
    Ok(())
}
