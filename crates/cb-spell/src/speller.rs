//! [`Speller`]: a loaded dictionary, the user's words and the paragraph cache.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

use spellbook::Dictionary;
use xxhash_rust::xxh3::xxh3_128;

use crate::cache::{Entry, Flagged, ParagraphCache};
use crate::error::SpellError;
use crate::{decode, user_dict, words};

/// The most suggestions [`Speller::suggest`] returns.
pub const MAX_SUGGESTIONS: usize = 6;

/// The language of the dictionary embedded in this crate ([`Speller::load_bundled`]); `SpellConfig::language` names it
/// when `dictionary` is None.
pub const BUNDLED_LANGUAGE: &str = "en_US";

/// The embedded en_US dictionary (SCOWL size 60 via wooorm/dictionaries; source and license in assets/dict/README.md).
const BUNDLED_AFF: &str = include_str!("../../../assets/dict/en_US.aff");
const BUNDLED_DIC: &str = include_str!("../../../assets/dict/en_US.dic");

/// Words of philosophy en_US lacks ("qualia", "supervenience", "Dasein"), in the same form. `#` starts a comment.
const PHILOSOPHY: &str = include_str!("../../../assets/dict/philosophy.dic");

/// Paragraph-cache entries per generation (at most twice this many are held). A 50k-word essay has a few thousand
/// paragraphs at most, so several open documents plus their recent edit states fit.
const CACHE_GENERATION: usize = 16_384;

/// Approximate paragraph-cache bytes per generation (at most twice this is held). English prose costs about 100 bytes
/// per paragraph, so the entry count is the usual limit; this one bounds text the dictionary does not know, where
/// every word of every edit state is flagged and kept.
const CACHE_GENERATION_BYTES: usize = 8 << 20;

/// Words longer than this many bytes get no suggestions (Hunspell's limit too). Several suggestion passes grow with
/// the square of the word's length.
const MAX_SUGGEST_LEN: usize = 100;

/// Words longer than this many bytes skip the n-gram pass, which compares the word with every dictionary entry and
/// is the slowest part of a suggestion run. Single-edit corrections are still found for them.
const NGRAM_MAX_LEN: usize = 40;

/// A spell checker: a `spellbook::Dictionary`, the user's words and a paragraph-hash cache (xxh3 of the paragraph text
/// -> misspelled ranges).
///
/// `Speller` is `Send + Sync` (asserted below): every method takes `&self`, so one instance can be shared through an
/// `Arc` by background tasks; [`Speller::learn`] updates the user words and the cache through interior mutability.
///
/// Locking: a check holds a read lock on the dictionary while it works, and a check that misses the cache stores its
/// result before releasing that lock. `learn` takes the write lock only to add the word and to take a snapshot of the
/// cached misspellings: every result computed with the old dictionary was stored before it got the lock, so it is in
/// the snapshot, and every later result uses the new dictionary. It then re-checks the snapshot holding no lock and
/// drops the entries that changed. A check running while `learn` does may still return a result from before it; a
/// check that starts after `learn` returns never does. `suggest` and the re-check work on an `Arc` snapshot of the
/// dictionary, so they never hold up a check or a `learn`. Lock order is always dictionary, then cache.
pub struct Speller {
    state: RwLock<State>,
    cache: Mutex<ParagraphCache>,
    /// Serializes `learn` (two learns of the same word append it once) and remembers a user dictionary that could
    /// not be read at load.
    learn: Mutex<LearnState>,
    user_dict: PathBuf,
    /// Whether adding a word can turn an accepted word into a misspelling: with CHECKCOMPOUNDREP a compound is
    /// rejected when a REP variant of it is a word. The cache keeps only misspellings, so `learn` then clears it.
    learn_clears_cache: bool,
    /// Shared result for paragraphs without misspellings (no allocation per clean paragraph).
    empty: Arc<[Range<usize>]>,
    no_flagged: Arc<[Flagged]>,
}

struct State {
    /// Behind an `Arc` so that `suggest` and `learn`'s re-check can work on a snapshot without holding the lock.
    /// `learn` copies the dictionary only when a suggestion run still holds the old one.
    dict: Arc<Dictionary>,
    /// The words of the user dictionary, as stored in the file.
    user_words: HashSet<String>,
}

struct LearnState {
    /// The user dictionary exists but could not be read at load: the session runs without the user's words until
    /// `learn` reads it.
    user_words_unread: bool,
}

// Frozen: the editor shares one Speller across background tasks.
const _: () = {
    const fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Speller>();
};

impl Speller {
    /// Builds a speller from Hunspell `.aff` and `.dic` contents, then reads the user dictionary at `user_dict` if it
    /// exists (a missing file is an empty user dictionary; [`Speller::learn`] creates it).
    ///
    /// A user dictionary that exists but cannot be read (after a short retry while another process holds it) does not
    /// cost the session its spell check: the speller starts without the user's words, and the next
    /// [`Speller::learn`] reads the file again first and fails with the read error if it still cannot.
    pub fn load(aff: &str, dic: &str, user_dict: PathBuf) -> Result<Self, SpellError> {
        let aff = strip_bom(aff);
        let mut dict = Dictionary::new(aff, strip_bom(dic))
            .map_err(|e| SpellError::Dictionary(e.to_string()))?;
        let (words, user_words_unread) = match user_dict::read(&user_dict) {
            Ok(words) => (words, false),
            Err(_) => (Vec::new(), true),
        };
        let mut user_words = HashSet::with_capacity(words.len());
        for word in words {
            // Words read from the file are already validated, so adding cannot fail; a word that somehow does is
            // skipped rather than disabling spell checking.
            if add_word(&mut dict, &word).is_ok() {
                user_words.insert(word);
            }
        }
        Ok(Self {
            state: RwLock::new(State {
                dict: Arc::new(dict),
                user_words,
            }),
            cache: Mutex::new(ParagraphCache::new(
                CACHE_GENERATION,
                CACHE_GENERATION_BYTES,
            )),
            learn: Mutex::new(LearnState { user_words_unread }),
            user_dict,
            learn_clears_cache: sets_option(aff, "CHECKCOMPOUNDREP"),
            empty: Arc::from(Vec::new()),
            no_flagged: Arc::from(Vec::new()),
        })
    }

    /// Reads the .aff/.dic files itself (the UI crates may not touch std::fs), then the user dictionary if it exists.
    ///
    /// The encoding comes from the `.aff` `SET` line: UTF-8, ISO 8859-1 and ISO 8859-15 are supported.
    pub fn load_paths(aff: &Path, dic: &Path, user_dict: PathBuf) -> Result<Self, SpellError> {
        let (aff, dic) = decode::dictionary_pair(read_file(aff)?, read_file(dic)?)?;
        Self::load(&aff, &dic, user_dict)
    }

    /// The en_US dictionary embedded with include_str! from assets/dict (no runtime asset folder), with the words of
    /// philosophy it lacks.
    pub fn load_bundled(user_dict: PathBuf) -> Result<Self, SpellError> {
        let mut dic = String::with_capacity(BUNDLED_DIC.len() + PHILOSOPHY.len() + 1);
        dic.push_str(BUNDLED_DIC.trim_end());
        for word in philosophy() {
            dic.push('\n');
            dic.push_str(word);
        }
        Self::load(BUNDLED_AFF, &dic, user_dict)
    }

    /// Checks one paragraph; cached by hash, so unchanged paragraphs cost one hash lookup. Skips code spans,
    /// URLs, `[@keys]`, `#tags` and words with digits. Ranges are byte ranges within `paragraph`.
    ///
    /// The ranges are sorted, disjoint and on character boundaries. A hyphenated compound the dictionary rejects is
    /// flagged part by part ("well-knwon" flags "knwon"). See the `words` module for every skip rule.
    ///
    /// Precondition: `paragraph` is a prose block. A Markdown block that is not prose and may contain blank lines (a
    /// fenced code block, an HTML block such as a comment, YAML front matter) must be skipped by the caller, not split
    /// at its blank lines and passed piece by piece: a middle piece holds no fence or comment marker and is checked as
    /// prose. Whole blocks are skipped here, and so are the first and last pieces of a split fenced block or comment.
    /// `cb_text::md::paragraphs` does not know about fences, so the editor must not pass its ranges unfiltered.
    #[must_use]
    pub fn check_paragraph(&self, paragraph: &str) -> Arc<[Range<usize>]> {
        let key = xxh3_128(paragraph.as_bytes());
        if let Some(ranges) = lock(&self.cache).get(key) {
            return ranges;
        }
        let state = read(&self.state);
        let (ranges, flagged) = check_text(&state.dict, paragraph);
        let ranges: Arc<[Range<usize>]> = if ranges.is_empty() {
            Arc::clone(&self.empty)
        } else {
            Arc::from(ranges)
        };
        let flagged = if flagged.is_empty() {
            Arc::clone(&self.no_flagged)
        } else {
            Arc::from(flagged)
        };
        lock(&self.cache).insert(
            key,
            Entry {
                ranges: Arc::clone(&ranges),
                flagged,
            },
        );
        // Released only after the insert: see the locking note on `Speller`.
        drop(state);
        ranges
    }

    /// Whether the dictionary, or the person's own words, has this word as it is written. One lookup: none of the
    /// rules by which a paragraph's words are passed over (names, numbers, words in capitals).
    #[must_use]
    pub fn knows(&self, word: &str) -> bool {
        !word.is_empty() && accepts(&read(&self.state).dict, word)
    }

    /// Spelling suggestions for `word`, best first; at most [`MAX_SUGGESTIONS`]. A word longer than 100 bytes gets
    /// none.
    ///
    /// For a word written with a capital first letter and no other capitals, the corrections of its lower-case form
    /// come first, capitalized ("Teh" -> "The"), interleaved with the dictionary's ranking for the word as written
    /// (which finds names such as "Seneca"). When `word` is written with a typographic apostrophe (’) the
    /// suggestions use it too, so accepting one keeps the text's style.
    ///
    /// Cost: a suggestion run compares the word with the dictionary's whole word list: with the bundled dictionary
    /// about 10 to 40 ms for a common word and up to about 150 ms for a 40-byte one in an optimized build (twice that
    /// for a capitalized word, which runs twice), longer unoptimized. Never call it on the UI thread: compute
    /// suggestions on a background executor, for example when a misspelling is decorated, not while a context menu
    /// is being built. It works on a snapshot of the dictionary, so it never holds up checks or [`Speller::learn`].
    #[must_use]
    pub fn suggest(&self, word: &str) -> Vec<String> {
        let word = words::without_ignorables(word.trim());
        if word.is_empty() || word.len() > MAX_SUGGEST_LEN {
            return Vec::new();
        }
        let dict = Arc::clone(&read(&self.state).dict);
        let mut found = suggest_raw(&dict, &word);
        if let Some(lower) = lower_initial(&word) {
            // spellbook ranks capitalized dictionary entries first for "Teh" ("Eh", "Th", "Te", ...), so the usual
            // correction of a sentence-initial typo would fall past the cut.
            let from_lower: Vec<String> = suggest_raw(&dict, &lower)
                .into_iter()
                .filter_map(|s| capitalized(&dict, s))
                .collect();
            found = interleave(from_lower, found);
        }
        let curly = word.contains('’') && !word.contains('\'');
        let mut seen = HashSet::new();
        found
            .into_iter()
            .map(|s| if curly { s.replace('\'', "’") } else { s })
            .filter(|s| *s != *word && seen.insert(s.clone()))
            .take(MAX_SUGGESTIONS)
            .collect()
    }

    /// Appends `word` to the user dictionary file and invalidates cached paragraphs containing it.
    ///
    /// `word` is trimmed and must then be a single word (no whitespace, control characters, `/` or `\`), otherwise
    /// this fails with [`io::ErrorKind::InvalidInput`]. Learning a word that is already in the user dictionary does
    /// nothing. The file is written first: when writing fails nothing changes in memory either. When the user
    /// dictionary could not be read at load, it is read first (its words are added too); if that still fails, the
    /// read error is returned and nothing is written.
    pub fn learn(&self, word: &str) -> io::Result<()> {
        let word = user_dict::normalize(word)?;
        let mut learn = lock(&self.learn);
        let mut added = Vec::new();
        if learn.user_words_unread {
            added = user_dict::read(&self.user_dict)?;
            learn.user_words_unread = false;
        }
        let known = added.contains(&word) || read(&self.state).user_words.contains(&word);
        let appended = if known {
            Ok(())
        } else {
            user_dict::append(&self.user_dict, &word)
        };
        let learned = !known && appended.is_ok();
        if learned {
            added.push(word.clone());
        }
        let refused = self.add_words(added);
        if learned && refused.contains(&word) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{word:?} cannot be added to the dictionary"),
            ));
        }
        appended
    }

    /// Adds user words (already in the file) to the dictionary and drops the cached paragraphs they change; returns
    /// the words the dictionary refused. Called with the learn lock held.
    fn add_words(&self, words: Vec<String>) -> Vec<String> {
        if words.is_empty() {
            return Vec::new();
        }
        // When a suggestion run holds the current dictionary, it is copied before the write lock is taken, so checks
        // do not wait for the copy (only `learn`, which is serialized, changes the dictionary).
        let current = Arc::clone(&read(&self.state).dict);
        let copy = (Arc::strong_count(&current) > 2).then(|| Dictionary::clone(&current));
        drop(current);
        let mut refused = Vec::new();
        let snapshot = {
            let mut guard = write(&self.state);
            let State { dict, user_words } = &mut *guard;
            if let Some(copy) = copy {
                *dict = Arc::new(copy);
            }
            // Copies only if a suggestion run started in between.
            let dict = Arc::make_mut(dict);
            for word in words {
                if add_word(dict, &word).is_ok() {
                    user_words.insert(word);
                } else {
                    refused.push(word);
                }
            }
            let mut cache = lock(&self.cache);
            if self.learn_clears_cache {
                cache.clear();
                return refused;
            }
            cache.flagged_entries()
        };
        // Adding words only ever removes misspellings here (no CHECKCOMPOUNDREP), so a cached paragraph is stale
        // exactly when one of its flagged words now yields fewer ranges.
        let dict = Arc::clone(&read(&self.state).dict);
        let check = |w: &str| accepts(&dict, w);
        let mut scratch = Vec::new();
        // The cached edit states of one paragraph share most of their flagged words, so each distinct word is
        // re-checked once: its misspelled-part count with the updated dictionary.
        let mut recounted: HashMap<(&str, bool), usize> = HashMap::new();
        let mut stale = Vec::new();
        for (key, flagged) in &snapshot {
            let changed = flagged.iter().any(|f| {
                let count = *recounted
                    .entry((&*f.word, f.dot_follows))
                    .or_insert_with(|| {
                        scratch.clear();
                        words::misspelled_parts(&f.word, f.dot_follows, &check, &mut scratch)
                    });
                count != f.count
            });
            if changed {
                stale.push(*key);
            }
        }
        if !stale.is_empty() {
            lock(&self.cache).remove(&stale);
        }
        refused
    }
}

/// The lines of [`PHILOSOPHY`] that hold a word, with its affix flags.
fn philosophy() -> impl Iterator<Item = &'static str> {
    PHILOSOPHY.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#'))
}

/// Checks `paragraph` without the cache: its misspelled ranges and the candidates that produced them.
fn check_text(dict: &Dictionary, paragraph: &str) -> (Vec<Range<usize>>, Vec<Flagged>) {
    let mut ranges = Vec::new();
    let mut flagged = Vec::new();
    let mut parts = Vec::new();
    let check = |w: &str| accepts(dict, w);
    words::for_each_candidate(paragraph, |candidate| {
        let word = &paragraph[candidate.range.clone()];
        parts.clear();
        let count = words::misspelled_parts(word, candidate.dot_follows, &check, &mut parts);
        if count > 0 {
            let base = candidate.range.start;
            ranges.extend(parts.iter().map(|r| base + r.start..base + r.end));
            flagged.push(Flagged {
                word: word.into(),
                dot_follows: candidate.dot_follows,
                count,
            });
        }
    });
    (ranges, flagged)
}

/// One dictionary lookup, ignoring invisible characters; a typographic apostrophe is also tried as `'` for
/// dictionaries without an `ICONV ’ '` rule.
fn accepts(dict: &Dictionary, word: &str) -> bool {
    let word = words::without_ignorables(word);
    dict.check(&word) || (word.contains('’') && dict.check(&word.replace('’', "'")))
}

/// Adds a user word as a flagless stem (Hunspell casing rules then apply: "hapax" also accepts "Hapax" and "HAPAX").
/// A word with a typographic apostrophe is also added with `'`, which is what an `ICONV ’ '` rule looks up. Its
/// possessive comes with it: a learned "Zorbas" also accepts "Zorbas's".
fn add_word(dict: &mut Dictionary, word: &str) -> Result<(), spellbook::ParseFlagError> {
    dict.add(word)?;
    if !word.contains(['\'', '’']) {
        dict.add(&format!("{word}'s"))?;
    }
    if word.contains('’') {
        dict.add(&word.replace('’', "'"))?;
    }
    Ok(())
}

/// spellbook's suggestions for `word`, without the n-gram pass for long words.
fn suggest_raw(dict: &Dictionary, word: &str) -> Vec<String> {
    let mut out = Vec::new();
    dict.suggester()
        .with_ngram_suggestions(word.len() <= NGRAM_MAX_LEN)
        .suggest(word, &mut out);
    out
}

/// The lower-case form of a word written with a capital first letter, other letters in lower case and at least two
/// letters ("Teh" -> "teh"); `None` for any other word.
fn lower_initial(word: &str) -> Option<String> {
    let mut chars = word.chars();
    let first = chars.next()?;
    let rest = chars.as_str();
    if !first.is_uppercase()
        || rest.chars().any(char::is_uppercase)
        || !rest.chars().any(char::is_lowercase)
    {
        return None;
    }
    Some(first.to_lowercase().chain(rest.chars()).collect())
}

/// A suggestion for the lower-case form, capitalized as a sentence-initial word is; kept as is when the capitalized
/// form is not accepted (KEEPCASE words), dropped when neither is.
fn capitalized(dict: &Dictionary, suggestion: String) -> Option<String> {
    let mut chars = suggestion.chars();
    let first = chars.next()?;
    let title: String = first.to_uppercase().chain(chars).collect();
    if title.contains(' ') || accepts(dict, &title) {
        Some(title)
    } else if accepts(dict, &suggestion) {
        Some(suggestion)
    } else {
        None
    }
}

/// `a[0], b[0], a[1], b[1], ...`, then the rest of the longer list.
fn interleave(a: Vec<String>, b: Vec<String>) -> Vec<String> {
    let mut out = Vec::with_capacity(a.len() + b.len());
    let (mut a, mut b) = (a.into_iter(), b.into_iter());
    loop {
        match (a.next(), b.next()) {
            (None, None) => return out,
            (x, y) => out.extend(x.into_iter().chain(y)),
        }
    }
}

/// Whether the `.aff` text sets the option `name` (a line starting with it).
fn sets_option(aff: &str, name: &str) -> bool {
    aff.lines()
        .any(|line| line.split_whitespace().next() == Some(name))
}

fn strip_bom(text: &str) -> &str {
    text.strip_prefix('\u{FEFF}').unwrap_or(text)
}

fn read_file(path: &Path) -> Result<Vec<u8>, SpellError> {
    fs::read(path).map_err(|e| SpellError::Io(format!("{}: {e}", path.display())))
}

// A panic while a lock is held cannot leave these structures half-updated in a way that matters (the cache is only
// an optimization and the dictionary is only appended to), so a poisoned lock is used as is.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn read<T>(l: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    l.read().unwrap_or_else(PoisonError::into_inner)
}

fn write<T>(l: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    l.write().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lower_initial_only_for_capitalized_words() {
        assert_eq!(lower_initial("Teh").as_deref(), Some("teh"));
        assert_eq!(lower_initial("Ärger").as_deref(), Some("ärger"));
        for word in ["teh", "TEH", "TeH", "I", "A’", "McCarthy", "’Tis"] {
            assert_eq!(lower_initial(word), None, "{word:?}");
        }
    }

    /// Each word is one en_US lacks (so the list says what it adds), is accepted with it, and so is its possessive.
    #[test]
    fn the_philosophy_list_adds_words_en_us_lacks() {
        let plain = Speller::load(BUNDLED_AFF, BUNDLED_DIC, PathBuf::new()).expect("en_US loads");
        let full = Speller::load_bundled(PathBuf::new()).expect("with the list");
        let check = |s: &Speller, w: &str| accepts(&read(&s.state).dict, w);
        let (mut known, mut refused) = (Vec::new(), Vec::new());
        for line in philosophy() {
            let (word, flags) = line.split_once('/').unwrap_or((line, ""));
            if check(&plain, word) {
                known.push(word);
            }
            if !check(&full, word) || (flags.contains('M') && !check(&full, &format!("{word}'s"))) {
                refused.push(word);
            }
        }
        assert!(refused.is_empty(), "not accepted: {refused:?}");
        assert!(known.is_empty(), "en_US has: {known:?}");
        let text = "Qualia, haecceity, perdurantism, Dasein, the noumenon, supervenience, mereology and aporias: the \
                    Kantian's counterfactually supervening truthmakers, and Wittgenstein\u{2019}s epistemology.";
        assert_eq!(full.check_paragraph(text).len(), 0);
        assert_eq!(full.check_paragraph("The supervenince of qualya").len(), 2, "typing errors are still found");
    }

    /// A word is known as it is written, with no rule passing it over: the halves of a word divided at a line's end
    /// are not words, the word is.
    #[test]
    fn a_word_is_known_or_not() {
        let speller = Speller::load_bundled(PathBuf::new()).expect("with the list");
        assert!(speller.knows("intelligent") && speller.knows("knowledge") && speller.knows("some"));
        assert!(!speller.knows("intelli") && !speller.knows("knowl") && !speller.knows(""));
        assert!(speller.knows("supervenience"), "the philosophy list too");
    }

    #[test]
    fn interleave_alternates_then_appends() {
        let s = |v: &[&str]| v.iter().map(|x| (*x).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            interleave(s(&["a1", "a2", "a3"]), s(&["b1"])),
            s(&["a1", "b1", "a2", "a3"])
        );
        assert_eq!(interleave(s(&[]), s(&["b1", "b2"])), s(&["b1", "b2"]));
    }

    #[test]
    fn sets_option_matches_whole_directive_names() {
        let aff = "SET UTF-8\nCHECKCOMPOUNDREP\nREP 1\n";
        assert!(sets_option(aff, "CHECKCOMPOUNDREP"));
        assert!(!sets_option(aff, "CHECKCOMPOUNDDUP"));
        assert!(!sets_option(
            "# CHECKCOMPOUNDREP\nCHECKCOMPOUNDREPX\n",
            "CHECKCOMPOUNDREP"
        ));
    }
}
