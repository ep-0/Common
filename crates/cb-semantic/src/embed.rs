//! The embedder seam and the pure helpers around it: long-input chunking, normalization, chunk averaging, the text a
//! resource is embedded as, text hashes and a small in-memory cache of resource vectors (DESIGN Â§8.8).

use std::collections::HashMap;

use cb_llm::{EmbedKind, LlmError, Scheduler};
use cb_types::{Priority, Resource};
use futures::FutureExt as _;
use futures::future::BoxFuture;

use crate::error::SemanticError;

/// Documents longer than this many words are chunked by paragraph (Â§8.8: "about 1,500 words").
pub(crate) const CHUNK_WORDS: usize = 1500;

/// What the index needs from the scheduler's Embed lane. Production uses [`Scheduler`]; the crate's tests script
/// vectors, dimensions and foreign-model deferral through the same seam.
pub(crate) trait Embedder: Send + Sync {
    /// One vector per text, in order (`cb_llm::Scheduler::embed`).
    fn embed(
        &self,
        texts: Vec<String>,
        kind: EmbedKind,
        priority: Priority,
    ) -> BoxFuture<'static, Result<Vec<Vec<f32>>, LlmError>>;
}

impl Embedder for Scheduler {
    fn embed(
        &self,
        texts: Vec<String>,
        kind: EmbedKind,
        priority: Priority,
    ) -> BoxFuture<'static, Result<Vec<Vec<f32>>, LlmError>> {
        let sched = self.clone();
        async move { Scheduler::embed(&sched, texts, kind, priority).await }.boxed()
    }
}

/// Shutdown and cancellation become [`SemanticError::Cancelled`]; every other LLM error is kept as it is.
pub(crate) fn map_llm(e: LlmError) -> SemanticError {
    match e {
        LlmError::Cancelled | LlmError::ShuttingDown => SemanticError::Cancelled,
        other => SemanticError::Llm(other),
    }
}

/// The stored `text_hash` of an embedded text (xxh3, 64 bits).
pub(crate) fn text_hash(text: &str) -> u64 {
    xxhash_rust::xxh3::xxh3_64(text.as_bytes())
}

/// The text a resource is embedded as (Â§8.7): "title. snippet" (no extra full stop after a title that already ends
/// in punctuation); the title alone without a snippet.
pub(crate) fn resource_text(r: &Resource) -> String {
    let title = r.title.trim();
    let snippet = r.snippet.as_deref().map(str::trim).unwrap_or_default();
    match (title.is_empty(), snippet.is_empty()) {
        (_, true) => title.to_owned(),
        (true, false) => snippet.to_owned(),
        (false, false) if title.ends_with(['.', '?', '!', ':', ';']) => format!("{title} {snippet}"),
        (false, false) => format!("{title}. {snippet}"),
    }
}

/// Splits a document of more than `max_words` words into chunks of at most `max_words` words, at paragraph
/// boundaries (blank lines). A single paragraph longer than `max_words` is cut into word runs. Shorter documents are
/// returned whole (one chunk, unchanged), so every text yields at least one chunk.
pub(crate) fn chunk_text(text: &str, max_words: usize) -> Vec<String> {
    let max_words = max_words.max(1);
    if text.split_whitespace().count() <= max_words {
        return vec![text.to_owned()];
    }
    let mut chunks = Vec::new();
    let mut cur = String::new();
    let mut cur_words = 0;
    for para in paragraphs(text) {
        let words: Vec<&str> = para.split_whitespace().collect();
        if words.is_empty() {
            continue;
        }
        if words.len() > max_words {
            flush(&mut chunks, &mut cur, &mut cur_words);
            chunks.extend(words.chunks(max_words).map(|w| w.join(" ")));
            continue;
        }
        if cur_words + words.len() > max_words {
            flush(&mut chunks, &mut cur, &mut cur_words);
        }
        if !cur.is_empty() {
            cur.push_str("\n\n");
        }
        cur.push_str(para.trim());
        cur_words += words.len();
    }
    flush(&mut chunks, &mut cur, &mut cur_words);
    if chunks.is_empty() {
        chunks.push(text.to_owned());
    }
    chunks
}

fn flush(chunks: &mut Vec<String>, cur: &mut String, cur_words: &mut usize) {
    if !cur.is_empty() {
        chunks.push(std::mem::take(cur));
    }
    *cur_words = 0;
}

/// The paragraphs of `text`: runs of lines separated by blank (whitespace-only) lines.
fn paragraphs(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            if !cur.is_empty() {
                cur.push('\n');
            }
            cur.push_str(line);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// L2-normalizes `v` in place. A zero or non-finite vector is left as it is.
pub(crate) fn normalize(v: &mut [f32]) {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm.is_finite() && norm > 0.0 {
        for x in v.iter_mut() {
            *x /= norm;
        }
    }
}

/// The re-normalized mean of the (normalized) chunk vectors of one text. All vectors have the same length.
pub(crate) fn mean_normalized(chunks: &[Vec<f32>]) -> Vec<f32> {
    let Some(first) = chunks.first() else {
        return Vec::new();
    };
    let mut acc = vec![0.0_f32; first.len()];
    for c in chunks {
        let mut c = c.clone();
        normalize(&mut c);
        for (a, x) in acc.iter_mut().zip(&c) {
            *a += x;
        }
    }
    normalize(&mut acc);
    acc
}

/// Most resource vectors kept in memory (about 8 MB at 512 dimensions).
pub(crate) const RESOURCE_CACHE_CAP: usize = 4096;

/// Resource vectors of the active key, by the hash of the embedded text (so the same paper found again under a new
/// `ResourceId` is not re-embedded). Least recently used entries leave first.
#[derive(Debug, Default)]
pub(crate) struct ResourceCache {
    dims: usize,
    tick: u64,
    map: HashMap<u64, (Vec<f32>, u64)>,
}

impl ResourceCache {
    /// The cached vector of `hash` for `dims`, if any.
    pub(crate) fn get(&mut self, hash: u64, dims: usize) -> Option<Vec<f32>> {
        if self.dims != dims {
            return None;
        }
        self.tick += 1;
        let tick = self.tick;
        self.map.get_mut(&hash).map(|(v, used)| {
            *used = tick;
            v.clone()
        })
    }

    /// Caches `v` for `hash` under `dims` (a different `dims` empties the cache first).
    pub(crate) fn put(&mut self, hash: u64, dims: usize, v: Vec<f32>) {
        if self.dims != dims {
            self.map.clear();
            self.dims = dims;
        }
        if !self.map.contains_key(&hash)
            && self.map.len() >= RESOURCE_CACHE_CAP
            && let Some(oldest) = self
                .map
                .iter()
                .min_by_key(|(_, (_, used))| *used)
                .map(|(h, _)| *h)
        {
            self.map.remove(&oldest);
        }
        self.tick += 1;
        self.map.insert(hash, (v, self.tick));
    }

    /// Forgets everything (the active key changed).
    pub(crate) fn clear(&mut self) {
        self.map.clear();
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.map.len()
    }
}

#[cfg(test)]
mod tests {
    use cb_types::{ResourceId, ResourceKind};

    use super::*;

    fn resource(title: &str, snippet: Option<&str>) -> Resource {
        Resource {
            id: ResourceId::new(),
            kind: ResourceKind::Paper,
            title: title.to_owned(),
            authors: Vec::new(),
            year: None,
            venue: None,
            doi: None,
            url: "https://example.org".to_owned(),
            oa_url: None,
            snippet: snippet.map(str::to_owned),
            citations: None,
            hits: Vec::new(),
        }
    }

    #[test]
    fn resource_text_is_title_dot_snippet() {
        assert_eq!(
            resource_text(&resource("Stoicism", Some("A school."))),
            "Stoicism. A school."
        );
        assert_eq!(
            resource_text(&resource("What is virtue?", Some(" An essay. "))),
            "What is virtue? An essay."
        );
        assert_eq!(resource_text(&resource(" Seneca ", None)), "Seneca");
        assert_eq!(resource_text(&resource("Seneca", Some("  "))), "Seneca");
        assert_eq!(resource_text(&resource("", Some("Only"))), "Only");
    }

    #[test]
    fn short_texts_are_one_chunk() {
        assert_eq!(chunk_text("a b c", 3), vec!["a b c".to_owned()]);
        assert_eq!(chunk_text("", 3), vec![String::new()]);
    }

    #[test]
    fn long_texts_are_chunked_by_paragraph() {
        let text = "one two three\n\nfour five\nsix\n\n\nseven eight nine ten eleven\n\ntwelve";
        let chunks = chunk_text(text, 4);
        assert_eq!(
            chunks,
            vec![
                "one two three".to_owned(),
                "four five\nsix".to_owned(),
                "seven eight nine ten".to_owned(),
                "eleven".to_owned(),
                "twelve".to_owned(),
            ]
        );
        for c in &chunks {
            assert!(c.split_whitespace().count() <= 4);
        }
        // Small paragraphs are packed together up to the limit.
        let packed = chunk_text("a b\n\nc d\n\ne f\n\ng", 4);
        assert_eq!(packed, vec!["a b\n\nc d".to_owned(), "e f\n\ng".to_owned()]);
    }

    #[test]
    fn chunking_keeps_every_word() {
        let text: String = (0..3200)
            .map(|i| {
                if i % 97 == 0 {
                    format!("w{i}\n\n")
                } else {
                    format!("w{i} ")
                }
            })
            .collect();
        let chunks = chunk_text(&text, CHUNK_WORDS);
        assert!(chunks.len() >= 3);
        let words: Vec<&str> = chunks.iter().flat_map(|c| c.split_whitespace()).collect();
        assert_eq!(words.len(), 3200);
        assert!(
            chunks
                .iter()
                .all(|c| c.split_whitespace().count() <= CHUNK_WORDS)
        );
    }

    #[test]
    fn normalize_and_mean() {
        let mut v = vec![3.0, 4.0];
        normalize(&mut v);
        assert!((v[0] - 0.6).abs() < 1e-6 && (v[1] - 0.8).abs() < 1e-6);
        let mut z = vec![0.0, 0.0];
        normalize(&mut z);
        assert_eq!(z, vec![0.0, 0.0]);
        let m = mean_normalized(&[vec![2.0, 0.0], vec![0.0, 5.0]]);
        let s = std::f32::consts::FRAC_1_SQRT_2;
        assert!((m[0] - s).abs() < 1e-6 && (m[1] - s).abs() < 1e-6);
        assert!(mean_normalized(&[]).is_empty());
    }

    #[test]
    fn cancellation_maps_to_cancelled() {
        assert!(matches!(
            map_llm(LlmError::ShuttingDown),
            SemanticError::Cancelled
        ));
        assert!(matches!(
            map_llm(LlmError::Cancelled),
            SemanticError::Cancelled
        ));
        assert!(matches!(
            map_llm(LlmError::Unavailable("x".into())),
            SemanticError::Llm(LlmError::Unavailable(_))
        ));
    }

    #[test]
    fn resource_cache_is_bounded_and_keyed_by_dims() {
        let mut c = ResourceCache::default();
        c.put(1, 2, vec![1.0, 0.0]);
        assert_eq!(c.get(1, 2), Some(vec![1.0, 0.0]));
        assert_eq!(c.get(1, 3), None);
        for h in 2..=u64::try_from(RESOURCE_CACHE_CAP).unwrap() + 10 {
            c.put(h, 2, vec![0.0, 1.0]);
        }
        assert_eq!(c.len(), RESOURCE_CACHE_CAP);
        // A different dims empties the cache.
        c.put(99_999, 3, vec![1.0, 0.0, 0.0]);
        assert_eq!(c.len(), 1);
        assert_eq!(c.get(2, 2), None);
        c.clear();
        assert_eq!(c.len(), 0);
    }

    #[test]
    fn recently_used_resources_survive_eviction() {
        let mut c = ResourceCache::default();
        for h in 0..u64::try_from(RESOURCE_CACHE_CAP).unwrap() {
            c.put(h, 1, vec![1.0]);
        }
        // Touch the oldest, then overflow by one: the second oldest leaves.
        assert!(c.get(0, 1).is_some());
        c.put(u64::MAX, 1, vec![1.0]);
        assert!(c.get(0, 1).is_some());
        assert!(c.get(1, 1).is_none());
    }
}
