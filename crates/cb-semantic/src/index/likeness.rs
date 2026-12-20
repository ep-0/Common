//! How near some paragraphs are in meaning to the passage being written.

use std::collections::HashMap;
use std::sync::PoisonError;

use cb_llm::EmbedKind;
use cb_types::Priority;

use super::SemanticIndex;
use crate::embed::{CHUNK_WORDS, chunk_text, map_llm, normalize, text_hash};
use crate::error::SemanticError;

const INSTRUCT: &str = "Given a passage of an essay, retrieve paragraphs of other essays that are about the same thought";

impl SemanticIndex {
    /// The cosine of each of `texts` with `passage`, in their order. Only what was not asked before is embedded, all of it
    /// at once: this is asked at every pause in typing, mostly about the same paragraphs.
    pub async fn likeness(&self, passage: &str, texts: &[String]) -> Result<Vec<f32>, SemanticError> {
        let (_, dims) = self.require_key()?;
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let hashes: Vec<u64> = texts.iter().map(|t| text_hash(t)).collect();
        let mut known: HashMap<u64, Vec<f32>> = HashMap::new();
        {
            let mut kept = self.inner.resources.lock().unwrap_or_else(PoisonError::into_inner);
            known.extend(hashes.iter().filter_map(|h| Some((*h, kept.get(*h, dims as usize)?))));
        }
        let mut new: Vec<(u64, &String)> = hashes.iter().copied().zip(texts).filter(|(h, _)| !known.contains_key(h)).collect();
        new.sort_by_key(|(h, _)| *h);
        new.dedup_by_key(|(h, _)| *h);
        if !new.is_empty() {
            let batch = new.iter().map(|(_, t)| beginning(t)).collect();
            let vectors = self.embed_all(batch, EmbedKind::Document, dims).await?;
            let mut kept = self.inner.resources.lock().unwrap_or_else(PoisonError::into_inner);
            for ((hash, _), v) in new.into_iter().zip(vectors) {
                kept.put(hash, dims as usize, v.clone());
                known.insert(hash, v);
            }
        }
        let asked = self.embed_all(vec![beginning(passage)], EmbedKind::Query { instruct: INSTRUCT }, dims).await?;
        Ok(hashes.iter().map(|h| crate::table::dot(&asked[0], &known[h])).collect())
    }

    /// One vector of length 1 for each text.
    async fn embed_all(&self, texts: Vec<String>, kind: EmbedKind, dims: u32) -> Result<Vec<Vec<f32>>, SemanticError> {
        let count = texts.len();
        let mut vectors = self.inner.embedder.embed(texts, kind, Priority::UserVisible).await.map_err(map_llm)?;
        if vectors.len() != count {
            return Err(SemanticError::Cancelled);
        }
        for v in &mut vectors {
            if v.len() != dims as usize {
                return Err(SemanticError::DimsMismatch { expected: dims, got: u32::try_from(v.len()).unwrap_or(u32::MAX) });
            }
            normalize(v);
        }
        Ok(vectors)
    }
}

/// As much of a text as the embedder takes in at once.
fn beginning(text: &str) -> String {
    chunk_text(text, CHUNK_WORDS).into_iter().next().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use cb_llm::LlmError;
    use cb_store::Store;
    use cb_types::EmbedProfile;
    use futures::FutureExt as _;
    use futures::future::BoxFuture;

    use super::*;
    use crate::embed::Embedder;

    /// How many times each letter is there, and what was asked for.
    #[derive(Default)]
    struct Letters(Mutex<Vec<usize>>);

    impl Embedder for Letters {
        fn embed(&self, texts: Vec<String>, _: EmbedKind, _: Priority) -> BoxFuture<'static, Result<Vec<Vec<f32>>, LlmError>> {
            self.0.lock().expect("the count").push(texts.len());
            let count = |t: &String| ('a'..='z').map(|l| t.chars().filter(|c| *c == l).count() as f32).collect();
            let vectors = texts.iter().map(count).collect();
            async move { Ok(vectors) }.boxed()
        }
    }

    #[tokio::test]
    async fn paragraphs_are_embedded_once() {
        let (store, _dir) = Store::open_temp().expect("temp store");
        let letters = Arc::new(Letters::default());
        let profile = EmbedProfile { dims: 26, ..EmbedProfile::recommended() };
        let ix = SemanticIndex::load_with(store, letters.clone(), Some(profile)).await.expect("load");
        let texts = ["abc".to_owned(), "xyz".to_owned(), "abc".to_owned()];
        let like = ix.likeness("cab", &texts).await.expect("likeness");
        assert!(like[0] > 0.99 && like[1] < 0.01 && like[2] > 0.99, "{like:?}");
        ix.likeness("cabs", &texts).await.expect("likeness");
        assert_eq!(*letters.0.lock().expect("the count"), [2, 1, 1], "two paragraphs, then only the passage");
    }
}
