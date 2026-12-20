//! What somebody wrote earlier about the passage they are in: paragraphs of their other essays.

use std::time::Duration;

use cb_api::CoreError;
use cb_text::written::{About, Found, one_of_each, sort, telling_words};
use cb_types::{DocId, DocMeta, EarlierPassage};

use crate::api::{Ce as _, Core};

/// Passages shown.
const MOST: usize = 3;
/// Telling words asked for, and essays looked through.
const WORDS: usize = 12;
const ESSAYS: usize = 10;
/// As many as may be in the trash are fetched besides.
const FETCHED: u32 = 40;
/// Paragraphs compared by their meaning.
const COMPARED: usize = 12;
/// Below this two paragraphs share words and no thought.
const UNLIKE: f32 = 0.4;
/// What sharing the words adds to the likeness in meaning, for the one that shares most.
const FOR_WORDS: f32 = 0.15;
/// The words alone decide when the embedder takes longer: somebody is waiting.
const PATIENCE: Duration = Duration::from_secs(4);
const FAILED: &str = "Could not look through your essays";

pub(crate) async fn before(c: &Core, doc: Option<DocId>, passage: &str) -> Result<Vec<EarlierPassage>, CoreError> {
    let words = telling_words(passage);
    if words.len() < 2 {
        return Ok(Vec::new());
    }
    let mut weighted = c.store.search().telling(words).await.ce(FAILED)?;
    weighted.retain(|(_, weight)| *weight > 0.);
    if weighted.len() < 2 {
        return Ok(Vec::new());
    }
    let about = About::new(passage, &weighted);
    weighted.sort_by(|a, b| b.1.total_cmp(&a.1));
    let asked = weighted.into_iter().take(WORDS).map(|(word, _)| word).collect();
    let essays = c.store.search().essays_with(asked, doc, FETCHED).await.ce(FAILED)?;
    let there = |m: &DocMeta| !c.library_of(&m.path).in_trash(&m.path) && m.path.is_file();
    let essays: Vec<DocMeta> = essays.into_iter().filter(there).take(ESSAYS).collect();
    let mut texts = c.store.docs().last_texts(essays.iter().map(|m| m.id).collect()).await.ce(FAILED)?;
    let texts: Vec<(DocId, String)> = essays.iter().filter_map(|m| Some((m.id, texts.remove(&m.id)?))).collect();

    let mut found = about.look_in(&texts);
    found.truncate(COMPARED);
    by_meaning(c, passage, &mut found).await;
    let named = |f: Found<DocId>| {
        let m = essays.iter().find(|m| m.id == f.essay)?;
        let title = crate::essays::title_at(&m.path, Some(&m.title));
        Some(EarlierPassage { doc: f.essay, title, words: f.words })
    };
    Ok(one_of_each(found, MOST).into_iter().filter_map(named).collect())
}

/// Puts them in order by what they mean, if there is an embedder, and leaves out what only has the same words.
async fn by_meaning(c: &Core, passage: &str, found: &mut Vec<Found<DocId>>) {
    if found.is_empty() || !c.semantic.enabled() {
        return;
    }
    let texts: Vec<String> = found.iter().map(|f| f.words.clone()).collect();
    match tokio::time::timeout(PATIENCE, c.semantic.likeness(passage, &texts)).await {
        Ok(Ok(like)) => {
            let most = found[0].likeness.max(f32::EPSILON);
            for (f, like) in found.iter_mut().zip(&like) {
                f.likeness = like + FOR_WORDS * f.likeness / most;
            }
            let mut like = like.into_iter();
            found.retain(|_| like.next().is_some_and(|l| l >= UNLIKE));
            sort(found);
        }
        Ok(Err(e)) => tracing::debug!(error = %e, "earlier passages are chosen by their words only"),
        Err(_) => tracing::debug!("the embedder is slow: earlier passages are chosen by their words only"),
    }
}
