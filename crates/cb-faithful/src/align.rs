//! Verbatim alignment and fuzzy name matching.
//!
//! Both compare folded words (case, diacritics, typographic quotes and apostrophes, dashes, ellipses and whitespace
//! do not matter) and report positions in the caller's original text.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::LazyLock;

use unicode_segmentation::UnicodeSegmentation;

use crate::norm::{fold_char, fold_word, fold_words, is_dash, is_inline_space, word_spans};

/// Best-matching substring of `haystack` for `needle` (normalized curly quotes, dashes, whitespace and ellipses).
/// Returns the byte range in `haystack` and the similarity. Callers replace model text with `haystack[range]`.
///
/// The match is a semi-global word alignment: the needle's folded words are aligned against any run of the
/// haystack's folded words, where a missing or extra word costs 1 and a misspelled word (4 letters or more, no
/// digits) costs its normalized Damerau-Levenshtein distance. The similarity is `1 - cost / max(needle words,
/// matched words)`: 1.0 for a match that differs only in typography, case or spacing.
///
/// - The range covers whole words and starts and ends on words the needle has (exactly or misspelled): a needle
///   word missing from the haystack never pulls a neighbouring haystack word into the range. It grows over the
///   punctuation the needle has around its first and last word (an opening quotation mark, a final period or
///   ellipsis).
/// - Equal matches: the leftmost wins.
/// - On long inputs (needle words x haystack words above about a million) stretches of the haystack that provably
///   cannot reach the best similarity are skipped. The result is exact whenever the best match reaches 0.7; below
///   that it is the best match of the most promising stretches (every caller accepts only 0.8 and above).
/// - `None` when either text has no words or nothing aligns at all.
#[must_use]
pub fn align_verbatim(haystack: &str, needle: &str) -> Option<(Range<usize>, f32)> {
    let needle_words = word_spans(needle);
    let hay_words = word_spans(haystack);
    let (Some(first_needle), Some(last_needle)) = (needle_words.first(), needle_words.last())
    else {
        return None;
    };
    if hay_words.is_empty() {
        return None;
    }
    let aligner = Aligner::new(&needle_words, &hay_words);
    let best = aligner.best()?;
    if best.sim <= 0.0 {
        return None;
    }
    let range = grow_start(
        haystack,
        hay_words[best.start].0.start,
        &needle[..first_needle.0.start],
    )
        ..grow_end(
            haystack,
            hay_words[best.end - 1].0.end,
            &needle[last_needle.0.end..],
        );
    Some((range, best.sim))
}

/// Above this many DP cells (needle words x haystack words), [`Aligner::best`] prunes the haystack.
const FULL_DP_CELLS: usize = 1 << 20;
/// The pruned search is exact for matches at least this similar.
const EXACT_FROM: f32 = 0.7;
/// Costs closer than this are equal (sums of f32 word costs).
const COST_EPS: f32 = 1e-4;

/// One alignment: haystack words `start..end` and its similarity.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Found {
    start: usize,
    end: usize,
    sim: f32,
}

impl Found {
    /// The better of two: higher similarity, then the leftmost end.
    fn better(a: Option<Self>, b: Option<Self>) -> Option<Self> {
        match (a, b) {
            (Some(x), Some(y)) => {
                if y.sim > x.sim || (y.sim == x.sim && y.end < x.end) {
                    Some(y)
                } else {
                    Some(x)
                }
            }
            (x, None) => x,
            (None, y) => y,
        }
    }
}

/// One DP cell: the cheapest alignment of the needle's first words ending here.
#[derive(Clone, Copy, Debug, Default)]
struct Cell {
    cost: f32,
    /// First haystack word of the alignment.
    start: usize,
    /// The last haystack word of the alignment matches a needle word (exactly or misspelled).
    tail: bool,
}

impl Cell {
    /// Lower cost wins; on a tie the later start (fewer haystack words), then a matched last word.
    fn min(self, other: Self) -> Self {
        let tie = (other.cost - self.cost).abs() <= COST_EPS;
        if (other.cost < self.cost && !tie)
            || (tie
                && (other.start > self.start
                    || (other.start == self.start && other.tail && !self.tail)))
        {
            other
        } else {
            self
        }
    }
}

/// The interned words of a needle and a haystack, with the misspellings between them.
struct Aligner {
    /// Needle words as ids; ids below `needle_distinct` are needle words.
    n_ids: Vec<u32>,
    h_ids: Vec<u32>,
    needle_distinct: u32,
    /// Per word id, the needle word ids it is a misspelling of, with the cost (empty for most words).
    near: Vec<Vec<(u32, f32)>>,
}

impl Aligner {
    fn new(needle: &[(Range<usize>, String)], hay: &[(Range<usize>, String)]) -> Self {
        let mut interner: HashMap<&str, u32> = HashMap::new();
        let n_ids: Vec<u32> = needle
            .iter()
            .map(|(_, f)| intern(&mut interner, f))
            .collect();
        let needle_distinct = u32::try_from(interner.len()).unwrap_or(u32::MAX);
        let h_ids: Vec<u32> = hay.iter().map(|(_, f)| intern(&mut interner, f)).collect();

        let mut words: Vec<&str> = vec![""; interner.len()];
        for (w, &id) in &interner {
            if let Some(slot) = words.get_mut(id as usize) {
                *slot = w;
            }
        }
        // Needle words that can be misspelled, by length.
        let candidates: Vec<NearWord<'_>> = words
            .iter()
            .take(needle_distinct as usize)
            .enumerate()
            .filter_map(|(id, w)| NearWord::new(u32::try_from(id).ok()?, w))
            .collect();
        let mut near: Vec<Vec<(u32, f32)>> = vec![Vec::new(); words.len()];
        let mut done = vec![false; words.len()];
        for &h in &h_ids {
            let slot = h as usize;
            if done[slot] {
                continue;
            }
            done[slot] = true;
            let Some(hw) = NearWord::new(h, words[slot]) else {
                continue;
            };
            near[slot] = candidates
                .iter()
                .filter(|n| n.id != h)
                .filter_map(|n| {
                    let c = n.cost_to(&hw);
                    (c < 1.0).then_some((n.id, c))
                })
                .collect();
        }
        Self {
            n_ids,
            h_ids,
            needle_distinct,
            near,
        }
    }

    /// Cost of aligning needle word `i` with haystack word `j`.
    fn sub(&self, i: usize, j: usize) -> f32 {
        let (n, h) = (self.n_ids[i], self.h_ids[j]);
        if n == h {
            return 0.0;
        }
        self.near[h as usize]
            .iter()
            .find(|&&(id, _)| id == n)
            .map_or(1.0, |&(_, c)| c)
    }

    /// Haystack word `j` matches some needle word, exactly or misspelled.
    fn useful(&self, j: usize) -> bool {
        let h = self.h_ids[j];
        h < self.needle_distinct || !self.near[h as usize].is_empty()
    }

    /// The best alignment over the whole haystack (see [`align_verbatim`] for the pruning on long inputs).
    fn best(&self) -> Option<Found> {
        let (m, n) = (self.n_ids.len(), self.h_ids.len());
        if m.saturating_mul(n) <= FULL_DP_CELLS {
            return self.dp(0, n);
        }
        // An alignment over haystack words a..a+len with u useful words has a similarity of at most
        // min(u, m) / max(m, len), and one longer than 2m words stays below 0.5.
        let mut pre = vec![0u32; n + 1];
        for j in 0..n {
            pre[j + 1] = pre[j] + u32::from(self.useful(j));
        }
        let hits = |a: usize, b: usize| (pre[b.min(n)] - pre[a.min(n)]) as f32;
        let mf = m as f32;
        // O(1) bound from two windows of m words (the second one filled as early as possible).
        let quick = |a: usize| {
            let w = hits(a, a + m);
            let w2 = hits(a + m, a + 2 * m);
            let long = if w + w2 <= mf {
                (w + w2) / (mf + w2)
            } else {
                mf / (2.0 * mf - w)
            };
            (w / mf).max(long)
        };
        // Exact bound over every length up to 2m.
        let exact = |a: usize| {
            let mut ub = hits(a, a + m) / mf;
            for len in m + 1..=(2 * m).min(n - a) {
                ub = ub.max(hits(a, a + len).min(mf) / len as f32);
            }
            ub
        };
        let starts: Vec<usize> = (0..n).filter(|&j| self.useful(j)).collect();
        // The most promising start sets the bar.
        let first = starts.iter().copied().map(|a| (a, quick(a))).fold(
            None,
            |acc: Option<(usize, f32)>, (a, q)| match acc {
                Some((_, bq)) if bq >= q => acc,
                _ => Some((a, q)),
            },
        );
        let (a1, _) = first?;
        let pilot = self.dp(a1, (a1 + 2 * m).min(n));
        let bar = pilot.map_or(0.0, |f| f.sim).max(EXACT_FROM) - COST_EPS;
        let mut regions: Vec<Range<usize>> = Vec::new();
        for &a in &starts {
            if quick(a) < bar || exact(a) < bar {
                continue;
            }
            let end = (a + 2 * m).min(n);
            match regions.last_mut() {
                Some(last) if a <= last.end => last.end = last.end.max(end),
                _ => regions.push(a..end),
            }
        }
        let mut best = None;
        for r in regions {
            best = Found::better(best, self.dp(r.start, r.end));
        }
        Found::better(best, pilot)
    }

    /// Semi-global alignment of the whole needle against runs of haystack words `lo..hi`; the best one ending on a
    /// matched word (highest similarity, leftmost on ties).
    fn dp(&self, lo: usize, hi: usize) -> Option<Found> {
        let m = self.n_ids.len();
        let width = hi.checked_sub(lo)?;
        // Row by row over the needle: cell j holds the cheapest alignment of the needle's first i words with some
        // haystack run ending before word lo + j.
        let mut prev: Vec<Cell> = (0..=width)
            .map(|j| Cell {
                cost: 0.0,
                start: lo + j,
                tail: false,
            })
            .collect();
        let mut cur: Vec<Cell> = vec![Cell::default(); width + 1];
        for i in 0..m {
            cur[0] = Cell {
                cost: prev[0].cost + 1.0,
                start: lo,
                tail: false,
            };
            for j in 1..=width {
                let s = self.sub(i, lo + j - 1);
                let diag = Cell {
                    cost: prev[j - 1].cost + s,
                    start: prev[j - 1].start,
                    tail: s < 1.0,
                };
                let del = Cell {
                    cost: prev[j].cost + 1.0,
                    ..prev[j]
                };
                let ins = Cell {
                    cost: cur[j - 1].cost + 1.0,
                    start: cur[j - 1].start,
                    tail: false,
                };
                cur[j] = diag.min(del).min(ins);
            }
            std::mem::swap(&mut prev, &mut cur);
        }
        let mut best: Option<Found> = None;
        for (j, cell) in prev.iter().enumerate().skip(1) {
            let end = lo + j;
            if !cell.tail || cell.start >= end {
                continue;
            }
            let sim = similarity(cell.cost, m.max(end - cell.start));
            if best.is_none_or(|b| sim > b.sim) {
                best = Some(Found {
                    start: cell.start,
                    end,
                    sim,
                });
            }
        }
        best
    }
}

/// A small integer per distinct word, so equal words compare as integers.
fn intern<'a>(map: &mut HashMap<&'a str, u32>, word: &'a str) -> u32 {
    let next = u32::try_from(map.len()).unwrap_or(u32::MAX);
    *map.entry(word).or_insert(next)
}

fn similarity(cost: f32, len: usize) -> f32 {
    let len = (len as f32).max(1.0);
    (1.0 - cost / len).clamp(0.0, 1.0)
}

/// A word that may be a misspelling of another: 4 letters or more, no digits.
struct NearWord<'a> {
    id: u32,
    word: &'a str,
    len: usize,
    /// Its characters, sorted (for a cheap lower bound on the edit distance).
    bag: Vec<char>,
}

impl<'a> NearWord<'a> {
    fn new(id: u32, word: &'a str) -> Option<Self> {
        let len = word.chars().count();
        if len < 4 || word.chars().any(char::is_numeric) {
            return None;
        }
        let mut bag: Vec<char> = word.chars().collect();
        bag.sort_unstable();
        Some(Self { id, word, len, bag })
    }

    /// The normalized Damerau-Levenshtein distance when it is at most 0.25 (about one edit per four letters:
    /// "colour" / "color", "livng" / "living"), else 1.
    fn cost_to(&self, other: &NearWord<'_>) -> f32 {
        if self.len.abs_diff(other.len) > 2 {
            return 1.0;
        }
        let longest = self.len.max(other.len);
        let allowed = longest / 4;
        // Each edit loses at most one shared character, so too few shared characters rule the pair out.
        if common_chars(&self.bag, &other.bag) + allowed < longest {
            return 1.0;
        }
        let s = strsim::normalized_damerau_levenshtein(self.word, other.word) as f32;
        if s >= 0.75 { 1.0 - s } else { 1.0 }
    }
}

/// Size of the multiset intersection of two sorted character lists.
fn common_chars(a: &[char], b: &[char]) -> usize {
    let (mut i, mut j, mut n) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                n += 1;
                i += 1;
                j += 1;
            }
        }
    }
    n
}

/// Folded non-space characters of a needle's leading or trailing punctuation.
fn folded_marks(s: &str) -> Vec<char> {
    let mut out = Vec::new();
    for c in s.chars().filter(|c| !c.is_whitespace()) {
        fold_char(c, |d| out.push(d));
    }
    out
}

/// Moves `end` forward over haystack punctuation that matches the needle's trailing punctuation (spaces in the
/// haystack before a matching mark are taken along, as in French "vrai ?").
fn grow_end(haystack: &str, end: usize, trail: &str) -> usize {
    let want = folded_marks(trail);
    let mut k = 0;
    let mut pos = end;
    let mut chars = haystack[end..].char_indices();
    while k < want.len() {
        let Some((off, c)) = chars.next() else {
            break;
        };
        if is_inline_space(c) {
            continue;
        }
        if c.is_alphanumeric() || c.is_whitespace() {
            break;
        }
        let mut folded = Vec::new();
        fold_char(c, |d| folded.push(d));
        if folded.is_empty() {
            continue;
        }
        if want[k..].starts_with(&folded) {
            k += folded.len();
            pos = end + off + c.len_utf8();
        } else {
            break;
        }
    }
    pos
}

/// Moves `start` backward over haystack punctuation that matches the needle's leading punctuation.
fn grow_start(haystack: &str, start: usize, lead: &str) -> usize {
    let want = folded_marks(lead);
    let mut k = want.len();
    let mut pos = start;
    for (i, c) in haystack[..start].char_indices().rev() {
        if k == 0 {
            break;
        }
        if is_inline_space(c) {
            continue;
        }
        if c.is_alphanumeric() || c.is_whitespace() {
            break;
        }
        let mut folded = Vec::new();
        fold_char(c, |d| folded.push(d));
        if folded.is_empty() {
            continue;
        }
        if want[..k].ends_with(&folded) {
            k -= folded.len();
            pos = i;
        } else {
            break;
        }
    }
    pos
}

/// Author-basis check (§8.4): true when `name` matches text in `haystack` with a similarity of at least `min`
/// (Jaro-Winkler over name tokens).
///
/// Tokens are folded words. A haystack token matches a name token when:
/// - they are equal, or the haystack token adds a plural or genitive "s" ("Kants");
/// - one is an initial of the other ("M." = "Marcus"; a one-letter haystack token must be upper case);
/// - or it is a misspelling: same first letter, Jaro-Winkler at least `min`, and a Damerau-Levenshtein distance of 1
///   for name tokens of 5 to 7 letters (the haystack token then capitalized and not the first word of a sentence:
///   "Locks" is not "Locke") or 2 for 8 letters or more ("Dostoyevsky" = "Dostoevsky"). Shorter tokens and numbers
///   must be equal ("huge" is not "Hume", "Senate" is not "Seneca").
///
/// The name matches when a run of haystack tokens matches it token by token (every token, the last one not as an
/// initial: "Marcus Aurelius", "M. Aurelius", but not "Marcus Tullius Tiro" for "Marcus Tullius Cicero"), or when
/// its surname alone (the last token, 3 letters or more) does, capitalized (unless the haystack has no capitals at
/// all), and not as part of someone else's name: the capitalized words right before it (a title such as "Dr." and
/// a sentence-initial function word such as "As" aside) must start with one of the name's other tokens ("Friedrich
/// Wilhelm Nietzsche" for "Friedrich Nietzsche"), or be a single sentence-initial word ("Rereading Montaigne").
/// So "— Nietzsche" matches "Friedrich Nietzsche", while "as Adam Smith said" does not match "John Smith" and
/// "Quintus Tullius Cicero" does not match "Marcus Tullius Cicero".
#[must_use]
pub fn fuzzy_contains(haystack: &str, name: &str, min: f32) -> bool {
    let name_toks = fold_words(name);
    let hay = HayTok::all(haystack);
    let (Some(surname), false) = (name_toks.last(), hay.is_empty()) else {
        return false;
    };
    let k = name_toks.len();
    if k <= hay.len() {
        let whole = hay.windows(k).any(|window| {
            window
                .iter()
                .zip(&name_toks)
                .enumerate()
                .all(|(t, (h, n))| {
                    let m = token_match(n, h, min);
                    m == TokenMatch::Word || (m == TokenMatch::Initial && t + 1 < k)
                })
        });
        if whole {
            return true;
        }
    }
    if k < 2 || surname.chars().count() < 3 {
        return false;
    }
    let cased = haystack.chars().any(char::is_uppercase);
    let given = &name_toks[..k - 1];
    hay.iter().enumerate().any(|(j, h)| {
        token_match(surname, h, min) == TokenMatch::Word
            && (h.capitalized || !cased || !h.folded.chars().any(char::is_alphabetic))
            && !someone_else(&hay[..j], given, min)
    })
}

/// True when the capitalized words right before a surname (`before` ends with the word before it) make it part of a
/// different person's name.
fn someone_else(before: &[HayTok], given: &[String], min: f32) -> bool {
    let mut run: Vec<&HayTok> = before
        .iter()
        .rev()
        .take_while(|t| t.joined_to_next && t.capitalized)
        .collect();
    run.reverse();
    // A sentence-initial function word ("As Kant said") and titles ("Dr.", "Emperor") are not given names.
    if run
        .first()
        .is_some_and(|t| t.initial && STOPWORDS.contains(&t.folded))
    {
        run.remove(0);
    }
    run.retain(|t| !TITLES.contains(&t.folded.as_str()));
    let Some(first) = run.first() else {
        return false;
    };
    let matched = |t: &HayTok| {
        given
            .iter()
            .any(|g| token_match(g, t, min) != TokenMatch::None)
    };
    if matched(first) {
        // A given name first: the words after it are middle names ("Friedrich Wilhelm Nietzsche").
        return false;
    }
    // A single sentence-initial word is ambiguous ("Rereading Montaigne", "Yesterday Kant"); anything else is
    // another given name ("as Adam Smith said", "Quintus Tullius Cicero").
    !(run.len() == 1 && first.initial)
}

/// Titles that may precede a name.
const TITLES: [&str; 17] = [
    "dr",
    "mr",
    "mrs",
    "ms",
    "prof",
    "professor",
    "saint",
    "st",
    "sir",
    "lord",
    "lady",
    "emperor",
    "king",
    "queen",
    "pope",
    "rabbi",
    "father",
];

/// Folded stopwords of every supported language.
static STOPWORDS: LazyLock<HashSet<String>> = LazyLock::new(|| {
    ["en", "de", "fr", "es", "it", "pt", "nl"]
        .iter()
        .flat_map(|lang| cb_text::tokens::stopwords(lang).iter())
        .map(|w| fold_word(w))
        .collect()
});

/// How a haystack token matches a name token.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TokenMatch {
    None,
    /// As an initial ("M." for "Marcus", "C" for "Clive").
    Initial,
    /// As the same word (equal, plural or genitive, or misspelled).
    Word,
}

/// Matches one folded name token against one haystack token (see [`fuzzy_contains`]).
fn token_match(n: &str, h: &HayTok, min: f32) -> TokenMatch {
    let hw = h.folded.as_str();
    if n == hw {
        return TokenMatch::Word;
    }
    let (ln, lh) = (n.chars().count(), hw.chars().count());
    if ln == 0 || lh == 0 {
        return TokenMatch::None;
    }
    if ln >= 3 && n.chars().all(char::is_alphabetic) && hw.strip_prefix(n) == Some("s") {
        return TokenMatch::Word;
    }
    // An initial: "m" for "marcus", "c.s" for "c"; a one-letter haystack token only in upper case.
    let initial_of = |short: &str, long: &str| {
        let mut chars = short.chars();
        matches!((chars.next(), chars.next()), (Some(c), None) if c.is_alphabetic())
            && long.starts_with(short)
    };
    if initial_of(n, hw) || (h.capitalized && initial_of(hw, n)) {
        return TokenMatch::Initial;
    }
    let letters = |s: &str| s.chars().all(char::is_alphabetic);
    if ln < 5 || !letters(n) || !letters(hw) || n.chars().next() != hw.chars().next() {
        return TokenMatch::None;
    }
    let allowed = if ln >= 8 {
        2
    } else {
        if !h.capitalized || h.initial {
            return TokenMatch::None;
        }
        1
    };
    if ln.abs_diff(lh) > allowed
        || strsim::damerau_levenshtein(n, hw) > allowed
        || (strsim::jaro_winkler(n, hw) as f32) < min
    {
        return TokenMatch::None;
    }
    TokenMatch::Word
}

/// One haystack word for [`fuzzy_contains`].
struct HayTok {
    folded: String,
    capitalized: bool,
    /// First word of a sentence or line.
    initial: bool,
    /// Only spaces, or a single hyphen, between this word and the next.
    joined_to_next: bool,
}

impl HayTok {
    fn all(text: &str) -> Vec<Self> {
        let words: Vec<(usize, &str)> = text.unicode_word_indices().collect();
        let mut out = Vec::with_capacity(words.len());
        let mut prev_end = 0;
        for (k, &(start, w)) in words.iter().enumerate() {
            let gap = &text[prev_end..start];
            let initial = k == 0
                || gap
                    .chars()
                    .any(|c| matches!(c, '.' | '!' | '?' | ':' | '\n' | '\u{2026}'));
            let next_gap = words
                .get(k + 1)
                .map_or("", |&(next, _)| &text[start + w.len()..next]);
            let mut gap_chars = next_gap.chars();
            let single_hyphen =
                matches!((gap_chars.next(), gap_chars.next()), (Some(c), None) if is_dash(c));
            out.push(Self {
                folded: fold_word(w),
                capitalized: w.chars().next().is_some_and(char::is_uppercase),
                initial,
                joined_to_next: single_hyphen
                    || (!next_gap.is_empty() && next_gap.chars().all(is_inline_space)),
            });
            prev_end = start + w.len();
        }
        out.retain(|t| !t.folded.is_empty());
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn aligned<'a>(hay: &'a str, needle: &str) -> (&'a str, f32) {
        let (r, s) = align_verbatim(hay, needle).expect("aligns");
        (&hay[r], s)
    }

    #[test]
    fn exact_up_to_typography() {
        let hay = "He wrote: “We suffer more often in imagination than in reality.” — Seneca";
        let (text, sim) = aligned(
            hay,
            "\"We suffer more often in imagination than in reality.\"",
        );
        assert_eq!(
            text,
            "“We suffer more often in imagination than in reality.”"
        );
        assert!((sim - 1.0).abs() < 1e-6);

        let (text, sim) = aligned(hay, "we   suffer more often in IMAGINATION than in reality");
        assert_eq!(text, "We suffer more often in imagination than in reality");
        assert!((sim - 1.0).abs() < 1e-6);
    }

    #[test]
    fn whitespace_dashes_and_ellipses() {
        let hay = "Wait…\nthe end—and then   nothing";
        let (text, sim) = aligned(hay, "wait... the end - and then nothing");
        assert_eq!(text, hay);
        assert!((sim - 1.0).abs() < 1e-6);
        let (text, _) = aligned("So it goes… and on.", "it goes...");
        assert_eq!(text, "it goes…");
        let (text, _) = aligned("C'est vrai ? Oui.", "C’est vrai?");
        assert_eq!(text, "C'est vrai ?");
    }

    #[test]
    fn apostrophes_and_curly_quotes() {
        let hay = "I don’t know what I’d do.";
        let (text, sim) = aligned(hay, "I don't know what I'd do");
        assert_eq!(text, "I don’t know what I’d do");
        assert!((sim - 1.0).abs() < 1e-6);
    }

    #[test]
    fn small_edits_keep_a_high_similarity() {
        let hay = "Notes. The unexamined life is not worth living, said Socrates at his trial.";
        let (text, sim) = aligned(hay, "The unexamined life is not worth livng");
        assert_eq!(text, "The unexamined life is not worth living");
        assert!(sim > 0.95 && sim < 1.0, "{sim}");
        let (text, sim) = aligned(hay, "the unexamined life is truly not worth living");
        assert_eq!(text, "The unexamined life is not worth living");
        assert!((0.85..0.95).contains(&sim), "{sim}");
        let (_, sim) = aligned(hay, "the examined life is worth nothing");
        assert!(sim < 0.8, "{sim}");
    }

    #[test]
    fn unmatched_needle_words_never_pull_in_haystack_words() {
        // The needle's attribution is not in the haystack: the range starts at "We", not at "this: “".
        let hay =
            "Today I read this: “We suffer more often in imagination than in reality.” — Seneca";
        let (text, sim) = aligned(
            hay,
            "Seneca: We suffer more often in imagination than in reality.",
        );
        assert_eq!(text, "We suffer more often in imagination than in reality.");
        assert!((sim - 0.9).abs() < 1e-6, "{sim}");
        // Two missing leading words, and a missing trailing word.
        let (text, _) = aligned(
            hay,
            "Seneca wrote: we suffer more often in imagination than in reality, friends",
        );
        assert_eq!(text, "We suffer more often in imagination than in reality");
        // A changed word inside the match stays inside.
        let (text, _) = aligned(hay, "we suffer more often in fantasy than in reality");
        assert_eq!(text, "We suffer more often in imagination than in reality");
    }

    #[test]
    fn leftmost_of_equal_matches_and_unrelated_text() {
        let hay = "to be or not to be";
        let (r, sim) = align_verbatim(hay, "to be").expect("aligns");
        assert_eq!(r, 0..5);
        assert!((sim - 1.0).abs() < 1e-6);
        assert_eq!(align_verbatim("alpha beta", "gamma delta"), None);
        assert_eq!(align_verbatim("", "x"), None);
        assert_eq!(align_verbatim("x", ""), None);
        assert_eq!(align_verbatim("text", " … "), None);
    }

    #[test]
    fn ranges_are_char_boundaries_in_unicode_text() {
        let hay = "Ça ne fait rien — «L’enfer, c’est les autres», écrit Sartre.";
        let (text, sim) = aligned(hay, "\"L'enfer, c'est les autres\"");
        assert_eq!(text, "«L’enfer, c’est les autres»");
        assert!((sim - 1.0).abs() < 1e-6);
        assert_eq!(crate::norm::fold(text), "\"l'enfer, c'est les autres\"");
    }

    #[test]
    fn a_long_haystack_is_fast_enough() {
        let filler = "lorem ipsum dolor sit amet consectetur adipiscing elit ".repeat(1500);
        let hay = format!("{filler} the needle sentence sits right here {filler}");
        let start = std::time::Instant::now();
        let (text, sim) = aligned(&hay, "The needle sentence sits right here.");
        assert_eq!(text, "the needle sentence sits right here");
        assert!((sim - 1.0).abs() < 1e-6);
        assert!(start.elapsed().as_secs() < 5);
    }

    /// Deterministic pseudo-random words from a small vocabulary with a few misspellings.
    fn text_from(seed: &mut u64, words: usize, vocab: &[&str]) -> String {
        let mut out = Vec::with_capacity(words);
        for _ in 0..words {
            *seed ^= *seed << 13;
            *seed ^= *seed >> 7;
            *seed ^= *seed << 17;
            out.push(vocab[(*seed % vocab.len() as u64) as usize]);
        }
        out.join(" ")
    }

    #[test]
    fn pruned_search_agrees_with_the_full_alignment() {
        // The haystack shares a few words (and misspellings) with the needle, so most of it is pruned.
        const HAY: [&str; 30] = [
            "the", "a", "of", "and", "to", "in", "readng", "stone", "river", "bridge", "window",
            "kettle", "ladder", "orange", "violet", "pencil", "candle", "marble", "copper",
            "silver", "harbor", "meadow", "forest", "valley", "garden", "gardens", "basket",
            "lantern", "carpet", "mirror",
        ];
        const NEEDLE: [&str; 16] = [
            "the",
            "of",
            "habit",
            "habits",
            "reading",
            "memory",
            "slowly",
            "notes",
            "writing",
            "thinking",
            "practice",
            "attention",
            "is",
            "not",
            "never",
            "garden",
        ];
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        for round in 0..12 {
            let mut hay = text_from(&mut seed, 6000, &HAY);
            let needle = text_from(&mut seed, 200, &NEEDLE);
            if round % 2 == 0 {
                // Plant the needle (lightly edited) somewhere in the haystack.
                let edited = needle
                    .replacen("reading", "readng", 2)
                    .replacen(" the ", " ", 1)
                    .replacen(" memory ", " basket memory ", 1);
                let cut = hay.len() / (round + 2);
                let cut = hay[..cut].rfind(' ').unwrap_or(0);
                hay = format!("{} {edited} {}", &hay[..cut], &hay[cut..]);
                if round % 4 == 0 {
                    // A verbatim copy further on is the better match.
                    hay = format!("{hay} river {needle} stone");
                }
            }
            let needle_words = word_spans(&needle);
            let hay_words = word_spans(&hay);
            let aligner = Aligner::new(&needle_words, &hay_words);
            assert!(needle_words.len() * hay_words.len() > FULL_DP_CELLS);
            let full = aligner.dp(0, hay_words.len());
            let pruned = aligner.best();
            match (full, pruned) {
                (Some(f), Some(p)) if f.sim >= EXACT_FROM => {
                    assert_eq!(f, p, "round {round}");
                }
                (Some(f), Some(p)) => {
                    assert!(p.sim <= f.sim + 1e-6, "round {round}: {f:?} {p:?}");
                }
                (None, _) => {}
                (f, p) => panic!("round {round}: {f:?} {p:?}"),
            }
            if round % 2 == 0 {
                assert!(
                    full.is_some_and(|f| f.sim >= EXACT_FROM),
                    "round {round}: {full:?}"
                );
            }
            if round % 4 == 0 {
                assert!(
                    pruned.is_some_and(|p| (p.sim - 1.0).abs() < 1e-6),
                    "round {round}: {pruned:?}"
                );
            }
        }
    }

    #[test]
    fn misspelling_costs_need_shared_letters() {
        let a = NearWord::new(0, "living").expect("word");
        let b = NearWord::new(1, "livng").expect("word");
        let c = NearWord::new(2, "gnivil").expect("word");
        assert!(a.cost_to(&b) < 0.25 && a.cost_to(&b) > 0.0);
        assert!((a.cost_to(&c) - 1.0).abs() < 1e-6);
        assert!(NearWord::new(3, "abc").is_none() && NearWord::new(3, "ab12").is_none());
        assert_eq!(common_chars(&['a', 'b', 'b', 'c'], &['b', 'b', 'd']), 2);
    }

    #[test]
    fn fuzzy_names() {
        assert!(fuzzy_contains(
            "We suffer more in imagination. — Seneca",
            "Seneca",
            0.85
        ));
        assert!(fuzzy_contains(
            "As Marcus Aurelius wrote",
            "Marcus Aurelius",
            0.85
        ));
        assert!(fuzzy_contains(
            "As M. Aurelius wrote",
            "Marcus Aurelius",
            0.85
        ));
        assert!(fuzzy_contains(
            "— Nietzsche, Twilight",
            "Friedrich Nietzsche",
            0.85
        ));
        assert!(fuzzy_contains("Nietzches point", "Nietzsche", 0.85));
        assert!(fuzzy_contains(
            "Dostoyevsky said",
            "Fyodor Dostoevsky",
            0.85
        ));
        assert!(fuzzy_contains("Jean-Paul Sartre", "Sartre", 0.85));
        assert!(fuzzy_contains("C.S. Lewis", "C. S. Lewis", 0.85));
        assert!(fuzzy_contains("Kant’s view", "Immanuel Kant", 0.85));
        assert!(!fuzzy_contains("Platonic love", "Plato", 0.85));
        assert!(!fuzzy_contains("as Adam Smith said", "John Smith", 0.85));
        assert!(!fuzzy_contains("nothing here", "Seneca", 0.85));
        assert!(!fuzzy_contains("", "Seneca", 0.85));
        assert!(!fuzzy_contains("Seneca", "", 0.85));
        assert!(!fuzzy_contains("Senate hearing", "Seneca", 0.95));
    }

    #[test]
    fn fuzzy_names_accept_variants() {
        assert!(fuzzy_contains("Wie Platon sagt", "Plato", 0.85));
        assert!(fuzzy_contains(
            "Wie Kants Kritik zeigt",
            "Immanuel Kant",
            0.85
        ));
        assert!(fuzzy_contains(
            "I reread Marcus Aurelious today",
            "Marcus Aurelius",
            0.85
        ));
        assert!(fuzzy_contains(
            "Friedrich Wilhelm Nietzsche",
            "Friedrich Nietzsche",
            0.85
        ));
        assert!(fuzzy_contains(
            "As Tullius Cicero wrote",
            "Marcus Tullius Cicero",
            0.85
        ));
        assert!(fuzzy_contains(
            "Rereading Montaigne on friendship.",
            "Michel de Montaigne",
            0.85
        ));
        assert!(fuzzy_contains(
            "Professor Kant lectured.",
            "Immanuel Kant",
            0.85
        ));
        assert!(fuzzy_contains(
            "Clive Staples Lewis wrote it",
            "C. S. Lewis",
            0.85
        ));
        assert!(fuzzy_contains(
            "we suffer more in imagination - seneca",
            "Seneca",
            0.85
        ));
        assert!(fuzzy_contains("as kant said", "Immanuel Kant", 0.85));
        assert!(fuzzy_contains("Seneca, Letters, 13", "13", 0.85));
        assert!(fuzzy_contains("Meditations, Book 4", "Book 4", 0.85));
        assert!(!fuzzy_contains("Meditations, Book 14", "Book 4", 0.85));
    }

    #[test]
    fn fuzzy_names_reject_other_words_and_other_people() {
        let wrong = [
            ("This is a huge idea.", "David Hume"),
            ("Huge idea, this.", "David Hume"),
            ("I drink milk every morning.", "John Stuart Mill"),
            ("The mill was closed.", "John Stuart Mill"),
            ("The Senate voted against it.", "Seneca"),
            (
                "Marcus Tullius Tiro kept the letters.",
                "Marcus Tullius Cicero",
            ),
            (
                "Quintus Tullius Cicero wrote to his brother.",
                "Marcus Tullius Cicero",
            ),
            ("I went home early.", "David Hume"),
            ("We rented a cart for the move.", "Immanuel Kant"),
            ("Locks are cheap.", "John Locke"),
            ("Yesterday Adam Smith said so.", "John Smith"),
            ("as Adam Smith said", "John Smith"),
            ("I ate bacon with Francis.", "Francis Bacon"),
        ];
        for (hay, name) in wrong {
            assert!(!fuzzy_contains(hay, name, 0.85), "{name:?} in {hay:?}");
        }
    }
}
