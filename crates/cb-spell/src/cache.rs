//! The paragraph cache of [`Speller`](crate::Speller): xxh3-128 of a paragraph's text -> its misspelled ranges.
//!
//! Memory is bounded with two generations: new entries go into `current`; when it is full (by entry count or by
//! approximate bytes) it becomes `previous` and the old `previous` is dropped. A hit in `previous` moves the entry
//! back into `current`, so paragraphs still in use (every paragraph of the open documents is re-checked as edits
//! settle) survive while abandoned edit states age out. The byte budget matters for text the dictionary does not
//! know (a quoted passage in another language flags every word, and each flagged word is kept for `learn`).

use std::collections::HashMap;
use std::mem::{self, size_of};
use std::ops::Range;
use std::sync::Arc;

/// A candidate word that produced at least one misspelled range, kept so that learning a word can tell exactly which
/// cached paragraphs it changes: re-checking these words with the updated dictionary gives fewer ranges.
pub(crate) struct Flagged {
    /// The candidate's text (a word or a hyphenated compound).
    pub(crate) word: Box<str>,
    /// Whether a `.` followed it in the paragraph.
    pub(crate) dot_follows: bool,
    /// How many misspelled ranges it produced.
    pub(crate) count: usize,
}

pub(crate) struct Entry {
    pub(crate) ranges: Arc<[Range<usize>]>,
    /// Shared with `learn`, which re-checks a snapshot of them without holding the cache lock.
    pub(crate) flagged: Arc<[Flagged]>,
}

/// Bytes per entry besides its ranges and flagged words: the key and entry in the table, its control bytes and the
/// two `Arc` headers.
const ENTRY_OVERHEAD: usize = size_of::<(u128, Entry)>() + 48;

impl Entry {
    /// Approximate bytes held by this entry (shared empty results count nothing extra).
    fn weight(&self) -> usize {
        ENTRY_OVERHEAD
            + self.ranges.len() * size_of::<Range<usize>>()
            + self
                .flagged
                .iter()
                .map(|f| size_of::<Flagged>() + f.word.len())
                .sum::<usize>()
    }
}

pub(crate) struct ParagraphCache {
    current: HashMap<u128, Entry>,
    previous: HashMap<u128, Entry>,
    /// Entries per generation; at most twice this many are held.
    capacity: usize,
    /// Approximate bytes per generation (an entry larger than this still fits, alone).
    byte_budget: usize,
    /// Approximate bytes held by `current`.
    current_bytes: usize,
}

impl ParagraphCache {
    pub(crate) fn new(capacity: usize, byte_budget: usize) -> Self {
        Self {
            current: HashMap::new(),
            previous: HashMap::new(),
            capacity: capacity.max(1),
            byte_budget,
            current_bytes: 0,
        }
    }

    pub(crate) fn get(&mut self, key: u128) -> Option<Arc<[Range<usize>]>> {
        if let Some(entry) = self.current.get(&key) {
            return Some(Arc::clone(&entry.ranges));
        }
        let entry = self.previous.remove(&key)?;
        let ranges = Arc::clone(&entry.ranges);
        self.insert(key, entry);
        Some(ranges)
    }

    pub(crate) fn insert(&mut self, key: u128, entry: Entry) {
        let weight = entry.weight();
        if let Some(old) = self.current.remove(&key) {
            self.current_bytes = self.current_bytes.saturating_sub(old.weight());
        } else if !self.current.is_empty()
            && (self.current.len() >= self.capacity
                || self.current_bytes + weight > self.byte_budget)
        {
            self.previous = mem::take(&mut self.current);
            self.current_bytes = 0;
        }
        self.current_bytes += weight;
        self.current.insert(key, entry);
    }

    /// The key and flagged words of every entry with at least one misspelling, in both generations.
    pub(crate) fn flagged_entries(&self) -> Vec<(u128, Arc<[Flagged]>)> {
        self.current
            .iter()
            .chain(&self.previous)
            .filter(|(_, e)| !e.flagged.is_empty())
            .map(|(key, e)| (*key, Arc::clone(&e.flagged)))
            .collect()
    }

    /// Drops the entries with these keys from both generations.
    pub(crate) fn remove(&mut self, keys: &[u128]) {
        for key in keys {
            if let Some(old) = self.current.remove(key) {
                self.current_bytes = self.current_bytes.saturating_sub(old.weight());
            }
            self.previous.remove(key);
        }
    }

    pub(crate) fn clear(&mut self) {
        self.current = HashMap::new();
        self.previous = HashMap::new();
        self.current_bytes = 0;
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.current.len() + self.previous.len()
    }
}

#[cfg(test)]
#[allow(
    clippy::single_range_in_vec_init,
    reason = "entries hold lists of byte ranges, here with one element"
)]
mod tests {
    use super::*;

    fn entry(n: usize) -> Entry {
        Entry {
            ranges: Arc::from(vec![n..n + 1]),
            flagged: Arc::from(Vec::new()),
        }
    }

    /// An entry with `words` flagged words of `len` bytes each.
    fn heavy(words: usize, len: usize) -> Entry {
        let flagged: Vec<Flagged> = (0..words)
            .map(|_| Flagged {
                word: "x".repeat(len).into(),
                dot_follows: false,
                count: 1,
            })
            .collect();
        Entry {
            ranges: Arc::from(vec![0..1; words]),
            flagged: Arc::from(flagged),
        }
    }

    const UNBOUNDED: usize = usize::MAX;

    #[test]
    fn hit_returns_the_same_allocation() {
        let mut cache = ParagraphCache::new(4, UNBOUNDED);
        cache.insert(1, entry(1));
        let a = cache.get(1).unwrap();
        let b = cache.get(1).unwrap();
        assert!(Arc::ptr_eq(&a, &b));
        assert!(cache.get(2).is_none());
    }

    #[test]
    fn generations_bound_memory_and_keep_recent_entries() {
        let mut cache = ParagraphCache::new(2, UNBOUNDED);
        cache.insert(1, entry(1));
        cache.insert(2, entry(2));
        // `current` is full: 1 and 2 move to `previous`.
        cache.insert(3, entry(3));
        assert_eq!(cache.len(), 3);
        // A hit in `previous` promotes 1 into `current` (now 3 and 1).
        assert_eq!(&*cache.get(1).unwrap(), &[1..2]);
        // `current` is full again: {3, 1} become `previous`, the old `previous` ({2}) is dropped.
        cache.insert(4, entry(4));
        assert!(cache.get(2).is_none());
        assert!(cache.get(1).is_some());
        assert!(cache.get(3).is_some());
        assert!(cache.len() <= 4);
    }

    #[test]
    fn the_byte_budget_rotates_generations() {
        let one = heavy(200, 10).weight();
        // Room for three heavy entries per generation, by bytes; far more by count.
        let mut cache = ParagraphCache::new(1_000, 3 * one + one / 2);
        for key in 0..10 {
            cache.insert(key, heavy(200, 10));
        }
        assert!(cache.len() <= 6, "{} entries held", cache.len());
        assert!(cache.get(9).is_some() && cache.get(8).is_some());
        // An entry larger than the whole budget is still cached, alone.
        cache.insert(100, heavy(2_000, 10));
        assert!(cache.get(100).is_some());
    }

    #[test]
    fn reinserting_a_current_key_does_not_rotate() {
        let mut cache = ParagraphCache::new(1, UNBOUNDED);
        cache.insert(1, entry(1));
        cache.insert(1, entry(5));
        assert_eq!(cache.len(), 1);
        assert_eq!(&*cache.get(1).unwrap(), &[5..6]);
    }

    #[test]
    fn remove_and_clear_cover_both_generations() {
        let mut cache = ParagraphCache::new(2, UNBOUNDED);
        cache.insert(1, heavy(1, 4));
        cache.insert(2, heavy(1, 4));
        // 1 and 2 move to `previous`.
        cache.insert(3, entry(3));
        let mut keys: Vec<u128> = cache.flagged_entries().iter().map(|(k, _)| *k).collect();
        keys.sort_unstable();
        assert_eq!(keys, [1, 2], "entries without misspellings are left out");
        cache.remove(&[1, 3]);
        assert!(cache.get(1).is_none() && cache.get(3).is_none());
        assert!(cache.get(2).is_some());
        cache.clear();
        assert_eq!(cache.len(), 0);
    }
}
