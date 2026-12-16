//! Per-language negation, hedge and contraction lexicons (§8.5 hardening).
//!
//! Text is first expanded with `cb_text::tokens::expand_contractions` and then with the language's own
//! [`Lexicon::contractions`] (which adds the apostrophe-less spellings people type in quick notes, such as "dont" or
//! "nao"), so "don't", "dont" and "do not" all count as one negation. Matching is on lowercase words (accents kept,
//! apostrophes in ASCII form), longest phrase first, never across a clause break.
//!
//! Counting rules beyond plain word lists, chosen so that a faithful rewrite keeps its count:
//! - idioms that contain a negation word but do not negate ("not only", "no doubt", "sans doute", "sin embargo") are
//!   skipped;
//! - a negation word in title case in the middle of a sentence is a noun or a name ("das Nichts"), not a negation;
//! - a correlative pair counts once per sentence ("ni ... ni", "noch ... noch"), and English "nor" never counts
//!   after another negation of its sentence ("neither ... nor", "I don't drink, nor do I smoke");
//! - a French "pas", "point" or "rien" after a determiner is a noun ("un pas", "un rien");
//! - a bare "No," / "Non," / "Não," answering at the start of a sentence is an interjection;
//! - negative concord: in Spanish, Italian and Portuguese a "no" / "non" / "não" absorbs the negative words that
//!   follow it in its clause ("no vino nadie" is one negation); in French "ne" absorbs its particles ("ne ... jamais
//!   rien" is one), at most one "pas" each, particles just before it ("rien ne va"), and a "ne" without particle that
//!   is followed by "que" is restrictive ("je n'ai que deux livres": no negation).
//!
//! Hedges are counted the same way, and one adverb may sit inside an English hedge phrase ("I really think"). A
//! few hedges count only as a clause of their own ("To me, ...", "..., for me."), since "give it to me" is no
//! hedge.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use unicode_segmentation::UnicodeSegmentation;

use crate::norm::{has_alnum, is_apostrophe, lex_key};

/// The word lists of one language. All entries are lowercase.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Lexicon {
    /// Negation words and phrases ("not", "never", "no one"...).
    pub negations: &'static [&'static str],
    /// Hedges ("may", "might", "perhaps", "maybe", "I think", "I suspect", "seems"...).
    pub hedges: &'static [&'static str],
    /// Contractions and their expansions (("don't", "do not"), ("isn't", "is not"), ("won't", "will not")...).
    pub contractions: &'static [(&'static str, &'static str)],
}

/// The lexicon of `lang`: en, de, fr, es, it, pt, nl; others fall back to en + punctuation-only checks.
#[must_use]
pub fn lexicon(lang: &str) -> &'static Lexicon {
    &LEXICONS[lang_id(lang).unwrap_or(LangId::En).index()]
}

/// Number of negations in `text`, counted AFTER expanding contractions ("don't" == "do not").
#[must_use]
pub fn negations(text: &str, lang: &str) -> u32 {
    let id = lang_id(lang).unwrap_or(LangId::En);
    let rules = &RULES[id.index()];
    let compiled = &COMPILED[id.index()];
    let toks = tokenize(&expand(text, lang, compiled));
    let hits = negation_hits(&toks, compiled, rules);
    let hits = drop_interjections(hits, &toks, rules);
    let hits = drop_paired(hits, &toks, rules);
    let count = if rules.heads.is_empty() {
        hits.len()
    } else {
        concord_count(&hits, &toks, rules, compiled)
    };
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// The hedges found in `text`, in order of appearance.
#[must_use]
pub fn hedges(text: &str, lang: &str) -> Vec<String> {
    let id = lang_id(lang).unwrap_or(LangId::En);
    let compiled = &COMPILED[id.index()];
    let toks = tokenize(&expand(text, lang, compiled));
    let adverb_gaps = RULES[id.index()].adverb_gaps;
    let mut out = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        let exact = match_at(&compiled.hedges, &toks, i);
        let gapped = if adverb_gaps {
            match_with_adverbs(&compiled.hedges, &toks, i)
        } else {
            None
        };
        match (exact, gapped) {
            (exact, Some((p, len))) if exact.is_none_or(|e| p.words.len() > e.words.len()) => {
                out.push(p.text.to_owned());
                i += len;
            }
            (Some(p), _) => {
                if !is_mid_sentence_noun(&toks[i], p) {
                    out.push(p.text.to_owned());
                }
                i += p.words.len();
            }
            _ => {
                if let Some(p) = match_framed(&compiled.framed_hedges, &toks, i) {
                    out.push(p.text.to_owned());
                    i += p.words.len();
                } else {
                    i += 1;
                }
            }
        }
    }
    out
}

/// Negations carried by a prefix, counted against the other text: a word of `original` that is a negative prefix
/// plus a word only `rewrite` has ("unhappy" when the rewrite says "happy" instead), and a word of `rewrite` that is
/// a negative prefix plus a word only `original` has ("disagree" where the original said "agree"). So a word must
/// have been replaced by its prefixed form or back: "not happy" -> "unhappy" keeps the total (1 + 0 = 0 + 1), and
/// "the form" -> "to inform the form" counts nothing. Words that only look prefixed ("discover", "impose") are
/// listed per language as stems.
pub(crate) fn prefix_negations(original: &str, rewrite: &str, lang: &str) -> (u32, u32) {
    let id = lang_id(lang).unwrap_or(LangId::En);
    let rules = &RULES[id.index()];
    // "unlikely", "impossible": negations of the lexicon already count on their own.
    let lexical = &LEXICONS[id.index()].negations;
    let words = |text: &str| -> HashSet<String> {
        let mut out = HashSet::new();
        // Apostrophes separate ("l'impossible"). A hyphenated word counts joined, and apart unless it starts with
        // a prefix ("non-violent" is "nonviolent", never "violent").
        for token in text.split(|c: char| !(c.is_alphanumeric() || c == '-')) {
            let token = token.trim_matches('-');
            if token.is_empty() {
                continue;
            }
            out.insert(lex_key(&token.replace('-', "")));
            let mut parts = token.split('-').filter(|w| !w.is_empty()).map(lex_key);
            if let Some(first) = parts.next()
                && token.contains('-')
                && !rules.negative_prefixes.contains(&first.as_str())
            {
                out.insert(first);
                out.extend(parts);
            }
        }
        out
    };
    let (a, b) = (words(original), words(rewrite));
    let count = |from: &HashSet<String>, other: &HashSet<String>| {
        let n = from
            .difference(other)
            .filter(|w| {
                !lexical.contains(&w.as_str())
                    && !rules
                        .prefix_exceptions
                        .iter()
                        .any(|stem| w.starts_with(stem))
            })
            .filter(|w| {
                rules.negative_prefixes.iter().any(|p| {
                    w.strip_prefix(p).is_some_and(|base| {
                        base.chars().count() >= 4
                            && base.chars().all(char::is_alphabetic)
                            && other.contains(base)
                            && !from.contains(base)
                    })
                })
            })
            .count();
        u32::try_from(n).unwrap_or(u32::MAX)
    };
    (count(&a, &b), count(&b, &a))
}

/// True when `lang` has a lexicon of its own (en, de, fr, es, it, pt, nl, in any tag form such as "de-AT" or
/// "fr_FR"; an empty tag means English). Other languages get punctuation-only checks in the gate.
pub(crate) fn is_supported(lang: &str) -> bool {
    lang_id(lang).is_some()
}

/// True for German, where every noun is capitalized (so capitals say nothing about names).
pub(crate) fn is_german(lang: &str) -> bool {
    lang_id(lang) == Some(LangId::De)
}

/// True for English (also the empty tag), the only language whose number words are protected terms.
pub(crate) fn is_english(lang: &str) -> bool {
    lang_id(lang) == Some(LangId::En)
}

// ---------------------------------------------------------------------------------------------------------------
// Languages
// ---------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LangId {
    En,
    De,
    Fr,
    Es,
    It,
    Pt,
    Nl,
}

impl LangId {
    const ALL: [LangId; 7] = [
        LangId::En,
        LangId::De,
        LangId::Fr,
        LangId::Es,
        LangId::It,
        LangId::Pt,
        LangId::Nl,
    ];

    fn index(self) -> usize {
        match self {
            LangId::En => 0,
            LangId::De => 1,
            LangId::Fr => 2,
            LangId::Es => 3,
            LangId::It => 4,
            LangId::Pt => 5,
            LangId::Nl => 6,
        }
    }
}

/// Resolves a language tag ("en", "en_US", "de-AT", "FR", "deu"). An empty tag is English; unknown tags are None.
fn lang_id(tag: &str) -> Option<LangId> {
    let primary = tag
        .trim()
        .split(['-', '_'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    match primary.as_str() {
        "" | "en" | "eng" => Some(LangId::En),
        "de" | "deu" | "ger" => Some(LangId::De),
        "fr" | "fra" | "fre" => Some(LangId::Fr),
        "es" | "spa" => Some(LangId::Es),
        "it" | "ita" => Some(LangId::It),
        "pt" | "por" => Some(LangId::Pt),
        "nl" | "nld" | "dut" => Some(LangId::Nl),
        _ => None,
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Tokens
// ---------------------------------------------------------------------------------------------------------------

/// One word of the (expanded) text.
#[derive(Clone, Debug)]
struct Tok {
    /// [`lex_key`] form.
    word: String,
    /// First word of a sentence (or right after an opening quotation mark).
    initial: bool,
    /// First letter uppercase and some later letter lowercase ("Nichts", not "NOT").
    titlecase: bool,
    sentence: u32,
    clause: u32,
}

/// Splits the text into words with sentence and clause numbers. Sentence breaks: `. ! ? … :` and line breaks;
/// clause breaks: `, ; ( ) [ ] { }`, dashes used as punctuation and quotation marks.
fn tokenize(text: &str) -> Vec<Tok> {
    let mut toks = Vec::new();
    let (mut sentence, mut clause) = (0u32, 0u32);
    let mut next_initial = true;
    for seg in text.split_word_bounds() {
        if has_alnum(seg) {
            let mut letters = seg.chars().filter(|c| c.is_alphabetic());
            let titlecase =
                letters.next().is_some_and(char::is_uppercase) && letters.any(char::is_lowercase);
            toks.push(Tok {
                word: lex_key(seg),
                initial: next_initial,
                titlecase,
                sentence,
                clause,
            });
            next_initial = false;
            continue;
        }
        for c in seg.chars() {
            match c {
                '\n' | '.' | '!' | '?' | '\u{2026}' | ':' | '\u{00BF}' | '\u{00A1}'
                | '\u{FF1F}' | '\u{FF01}' => {
                    sentence += 1;
                    clause += 1;
                    next_initial = true;
                }
                ',' | ';' | ')' | ']' | '}' | '\u{2013}' | '\u{2014}' | '\u{2015}' => clause += 1,
                '(' | '[' | '{' => {
                    clause += 1;
                    next_initial = true;
                }
                c if crate::norm::is_double_quote(c)
                    || matches!(c, '\u{2039}' | '\u{203A}' | '\u{300C}' | '\u{300D}') =>
                {
                    clause += 1;
                    next_initial = true;
                }
                _ => {}
            }
        }
    }
    toks
}

/// A lexicon entry split into [`lex_key`] words.
#[derive(Clone, Debug)]
struct Phrase {
    text: &'static str,
    words: Vec<String>,
}

fn phrases(entries: &[&'static str]) -> Vec<Phrase> {
    let mut out: Vec<Phrase> = entries
        .iter()
        .map(|&text| Phrase {
            text,
            words: text.unicode_words().map(lex_key).collect(),
        })
        .filter(|p| !p.words.is_empty())
        .collect();
    // Longest first, so "no one" wins over "no" and "il me semble" over "semble".
    out.sort_by_key(|p| std::cmp::Reverse(p.words.len()));
    out
}

/// The longest phrase of `list` that starts at token `i` without crossing a clause break.
fn match_at<'a>(list: &'a [Phrase], toks: &[Tok], i: usize) -> Option<&'a Phrase> {
    let clause = toks.get(i)?.clause;
    list.iter().find(|p| {
        p.words.iter().enumerate().all(|(j, w)| {
            toks.get(i + j)
                .is_some_and(|t| t.clause == clause && t.word == *w)
        })
    })
}

/// A phrase of `list` that is a whole clause starting at token `i` ("To me, ..." / "..., for me.").
fn match_framed<'a>(list: &'a [Phrase], toks: &[Tok], i: usize) -> Option<&'a Phrase> {
    let p = match_at(list, toks, i)?;
    let clause = toks[i].clause;
    let starts = i == 0 || toks[i - 1].clause != clause;
    let ends = toks
        .get(i + p.words.len())
        .is_none_or(|t| t.clause != clause);
    (starts && ends).then_some(p)
}

/// The longest phrase of two words or more that starts at token `i` with at most one adverb between two of its
/// words ("I really think", "could honestly be"), in one clause. Returns the phrase and the tokens it spans.
fn match_with_adverbs<'a>(
    list: &'a [Phrase],
    toks: &[Tok],
    i: usize,
) -> Option<(&'a Phrase, usize)> {
    let clause = toks.get(i)?.clause;
    let same = |k: usize, w: &str| {
        toks.get(k)
            .is_some_and(|t| t.clause == clause && t.word == w)
    };
    list.iter().filter(|p| p.words.len() >= 2).find_map(|p| {
        let mut k = i;
        for (j, w) in p.words.iter().enumerate() {
            if j > 0
                && !same(k, w)
                && toks
                    .get(k)
                    .is_some_and(|t| t.clause == clause && is_gap_adverb(&t.word))
            {
                k += 1;
            }
            if !same(k, w) {
                return None;
            }
            k += 1;
        }
        Some((p, k - i))
    })
}

/// English adverbs that may sit inside a hedge phrase without changing it.
fn is_gap_adverb(word: &str) -> bool {
    const ADVERBS: [&str; 12] = [
        "really",
        "honestly",
        "actually",
        "just",
        "also",
        "still",
        "even",
        "truly",
        "frankly",
        "personally",
        "genuinely",
        "sometimes",
    ];
    ADVERBS.contains(&word)
        || (word.len() >= 5 && word.ends_with("ly") && word.chars().all(char::is_alphabetic))
}

/// A one-word entry in title case in the middle of a sentence is a noun or a name ("das Nichts", "in May").
fn is_mid_sentence_noun(tok: &Tok, p: &Phrase) -> bool {
    p.words.len() == 1 && tok.titlecase && !tok.initial
}

// ---------------------------------------------------------------------------------------------------------------
// Expansion
// ---------------------------------------------------------------------------------------------------------------

/// `cb_text`'s contraction expansion, then the lexicon's own table over runs of letters and apostrophes.
fn expand(text: &str, lang: &str, compiled: &Compiled) -> String {
    let base = cb_text::tokens::expand_contractions(text, lang);
    let mut out = String::with_capacity(base.len() + 8);
    let mut copied = 0;
    let mut iter = base.char_indices().peekable();
    while let Some((start, c)) = iter.next() {
        if !(c.is_alphabetic() || is_apostrophe(c)) {
            continue;
        }
        let mut end = start + c.len_utf8();
        while let Some(&(i, d)) = iter.peek() {
            if d.is_alphabetic() || is_apostrophe(d) {
                end = i + d.len_utf8();
                iter.next();
            } else {
                break;
            }
        }
        let run = &base[start..end];
        let trimmed_start = run.len() - run.trim_start_matches(is_apostrophe).len();
        let trimmed_end = run.trim_end_matches(is_apostrophe).len();
        let found = compiled
            .contractions
            .get(&lex_key(run))
            .map(|rep| (0..run.len(), *rep))
            .or_else(|| {
                (trimmed_start < trimmed_end)
                    .then(|| &run[trimmed_start..trimmed_end])
                    .and_then(|core| compiled.contractions.get(&lex_key(core)))
                    .map(|rep| (trimmed_start..trimmed_end, *rep))
            });
        if let Some((range, rep)) = found {
            out.push_str(&base[copied..start + range.start]);
            out.push_str(&with_case_of(&run[range.clone()], rep));
            copied = start + range.end;
        }
    }
    out.push_str(&base[copied..]);
    out
}

/// `rep` (lowercase) in the case style of `word`: "Dont" -> "Do not", "DONT" -> "DO NOT".
fn with_case_of(word: &str, rep: &str) -> String {
    let mut letters = word.chars().filter(|c| c.is_alphabetic());
    let first_upper = letters.next().is_some_and(char::is_uppercase);
    let rest: Vec<char> = letters.collect();
    if first_upper && !rest.is_empty() && rest.iter().all(|c| c.is_uppercase()) {
        rep.to_uppercase()
    } else if first_upper {
        let mut chars = rep.chars();
        chars
            .next()
            .map(|f| f.to_uppercase().chain(chars).collect())
            .unwrap_or_default()
    } else {
        rep.to_owned()
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Negation counting
// ---------------------------------------------------------------------------------------------------------------

/// A negation entry found at token `pos`.
#[derive(Clone, Copy, Debug)]
struct Hit {
    pos: usize,
    entry: &'static str,
}

fn negation_hits(toks: &[Tok], compiled: &Compiled, rules: &Rules) -> Vec<Hit> {
    let mut hits = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        if let Some(p) = match_at(&compiled.exceptions, toks, i) {
            i += p.words.len();
            continue;
        }
        if let Some(p) = match_at(&compiled.negations, toks, i) {
            if !is_mid_sentence_noun(&toks[i], p) && !is_noun_after_determiner(i, p, toks, rules) {
                hits.push(Hit {
                    pos: i,
                    entry: p.text,
                });
            }
            i += p.words.len();
            continue;
        }
        i += 1;
    }
    hits
}

/// French "un pas", "le point", "un rien": a negation word right after a determiner of its clause is a noun.
fn is_noun_after_determiner(i: usize, p: &Phrase, toks: &[Tok], rules: &Rules) -> bool {
    rules.noun_negations.contains(&p.text)
        && i.checked_sub(1)
            .and_then(|j| toks.get(j))
            .is_some_and(|prev| {
                prev.clause == toks[i].clause && rules.determiners.contains(&prev.word.as_str())
            })
}

/// Drops a bare "No," at the start of a sentence (the next word is in another clause, or there is none).
fn drop_interjections(mut hits: Vec<Hit>, toks: &[Tok], rules: &Rules) -> Vec<Hit> {
    hits.retain(|h| {
        let tok = &toks[h.pos];
        let alone = toks
            .get(h.pos + 1)
            .is_none_or(|next| next.clause != tok.clause);
        !(rules.interjections.contains(&h.entry) && tok.initial && alone)
    });
    hits
}

/// Drops the second half of a correlative pair in the same sentence ("ni ... ni": one negation), and a closer
/// ("nor") after any other negation of its sentence ("neither ... nor", "not ..., nor").
fn drop_paired(hits: Vec<Hit>, toks: &[Tok], rules: &Rules) -> Vec<Hit> {
    let mut opened: Vec<(u32, &'static str)> = Vec::new();
    let mut out = Vec::with_capacity(hits.len());
    let mut negated_sentences: Vec<u32> = Vec::new();
    for h in hits {
        let sentence = toks[h.pos].sentence;
        let closes = rules
            .pairs
            .iter()
            .any(|&(open, close)| close == h.entry && opened.contains(&(sentence, open)))
            || (rules.closers.contains(&h.entry) && negated_sentences.contains(&sentence));
        negated_sentences.push(sentence);
        if rules.pairs.iter().any(|&(open, _)| open == h.entry) {
            opened.push((sentence, h.entry));
        }
        if !closes {
            out.push(h);
        }
    }
    out
}

/// Negative concord: heads count, the negative words that follow a head in its clause do not (see the module docs).
fn concord_count(hits: &[Hit], toks: &[Tok], rules: &Rules, compiled: &Compiled) -> usize {
    let mut count = 0;
    // (clause of the current head, whether it already absorbed its one "pas")
    let mut current: Option<(u32, bool)> = None;
    for h in hits {
        let clause = toks[h.pos].clause;
        if current.is_some_and(|(c, _)| c != clause) {
            current = None;
        }
        if rules.heads.contains(&h.entry) {
            if is_restrictive_head(h.pos, toks, rules, compiled) {
                continue;
            }
            count += 1;
            current = Some((clause, false));
            continue;
        }
        if rules.never_absorbed.contains(&h.entry) {
            count += 1;
            continue;
        }
        if let Some((_, single_used)) = current.as_mut() {
            if rules.single_per_head.contains(&h.entry) {
                if *single_used {
                    count += 1;
                } else {
                    *single_used = true;
                }
            }
            continue;
        }
        let head_follows = (1..=rules.absorb_before).any(|d| {
            toks.get(h.pos + d)
                .is_some_and(|t| t.clause == clause && rules.heads.contains(&t.word.as_str()))
        });
        if !head_follows {
            count += 1;
        }
    }
    count
}

/// French "ne ... que" without a negative particle restricts ("only") instead of negating.
fn is_restrictive_head(pos: usize, toks: &[Tok], rules: &Rules, compiled: &Compiled) -> bool {
    let Some(restrictive) = rules.restrictive else {
        return false;
    };
    let clause = toks[pos].clause;
    let rest = toks[pos + 1..].iter().take_while(|t| t.clause == clause);
    let mut saw_que = false;
    for t in rest {
        if compiled.particles.contains(&t.word) {
            return false;
        }
        saw_que |= t.word == restrictive;
    }
    saw_que
}

// ---------------------------------------------------------------------------------------------------------------
// Tables
// ---------------------------------------------------------------------------------------------------------------

/// Counting rules beyond the public word lists.
struct Rules {
    /// Idioms that contain a negation word but do not negate.
    exceptions: &'static [&'static str],
    /// Concord heads ("no", "non", "não", French "ne").
    heads: &'static [&'static str],
    /// French particles that negate only together with "ne" ("personne", "plus", "point").
    absorb_only: &'static [&'static str],
    /// Particles a head absorbs only once ("pas").
    single_per_head: &'static [&'static str],
    /// Negations a head never absorbs ("sans", "sin": "without" negates on its own).
    never_absorbed: &'static [&'static str],
    /// A negation word this many words or fewer before a head is part of it ("rien ne va").
    absorb_before: usize,
    /// A head followed by this word and no particle restricts instead of negating (French "que").
    restrictive: Option<&'static str>,
    /// Correlative pairs counted once per sentence.
    pairs: &'static [(&'static str, &'static str)],
    /// Negations that do not count after another negation of their sentence (English "nor").
    closers: &'static [&'static str],
    /// Negation words that are nouns right after one of `determiners` (French "un pas").
    noun_negations: &'static [&'static str],
    determiners: &'static [&'static str],
    /// Hedges that count only as a clause of their own ("To me, ...").
    framed_hedges: &'static [&'static str],
    /// Prefixes that negate the word they attach to ("un" + "likely"), and the stems of words that only look like
    /// that ("discover", "imposed").
    negative_prefixes: &'static [&'static str],
    prefix_exceptions: &'static [&'static str],
    /// Bare answers at the start of a sentence ("No,").
    interjections: &'static [&'static str],
    /// One adverb may sit inside a multi-word hedge ("I really think"; English only).
    adverb_gaps: bool,
}

/// The compiled tables of one language.
struct Compiled {
    negations: Vec<Phrase>,
    hedges: Vec<Phrase>,
    exceptions: Vec<Phrase>,
    framed_hedges: Vec<Phrase>,
    contractions: HashMap<String, &'static str>,
    /// French: every word that marks a "ne" as a real negation.
    particles: Vec<String>,
}

static COMPILED: LazyLock<Vec<Compiled>> = LazyLock::new(|| {
    LangId::ALL
        .iter()
        .map(|id| {
            let lex = &LEXICONS[id.index()];
            let rules = &RULES[id.index()];
            let particles = lex
                .negations
                .iter()
                .chain(rules.absorb_only)
                .filter(|w| !rules.heads.contains(w))
                .map(|w| lex_key(w))
                .collect();
            Compiled {
                negations: phrases(lex.negations),
                hedges: phrases(lex.hedges),
                exceptions: phrases(rules.exceptions),
                framed_hedges: phrases(rules.framed_hedges),
                contractions: lex
                    .contractions
                    .iter()
                    .map(|&(k, v)| (lex_key(k), v))
                    .collect(),
                particles,
            }
        })
        .collect()
});

static LEXICONS: [Lexicon; 7] = [EN, DE, FR, ES, IT, PT, NL];

static RULES: [Rules; 7] = [
    // en
    Rules {
        exceptions: &[
            "not only",
            "not just",
            "not merely",
            "not to mention",
            "no doubt",
            "without doubt",
            "without a doubt",
            "no matter",
            "nothing but",
            "never mind",
            "none other than",
            "not sure",
            "not certain",
        ],
        heads: &[],
        absorb_only: &[],
        single_per_head: &[],
        never_absorbed: &[],
        absorb_before: 0,
        restrictive: None,
        pairs: &[("neither", "nor")],
        closers: &["nor"],
        noun_negations: &[],
        determiners: &[],
        framed_hedges: &["to me", "for me"],
        negative_prefixes: &["un", "in", "im", "il", "ir", "dis", "non"],
        prefix_exceptions: &[
            "invaluable",
            "inflammable",
            "unravel",
            "unloosen",
            "irregardless",
            "unless",
            "unearth",
            "improv",
            "impress",
            "impos",
            "import",
            "impart",
            "implant",
            "imprint",
            "impound",
            "intend",
            "intent",
            "insur",
            "informs",
            "informed",
            "informing",
            "informat",
            "install",
            "invest",
            "invent",
            "inside",
            "insight",
            "income",
            "indeed",
            "instead",
            "inhabit",
            "inflam",
            "intake",
            "inland",
            "invoice",
            "inward",
            "inverse",
            "indoor",
            "instance",
            "discover",
            "display",
            "dispos",
            "discount",
            "disease",
            "distill",
            "dispatch",
            "discharg",
            "distract",
            "dissent",
            "dissolv",
            "discuss",
            "disclos",
            "discours",
            "discord",
        ],
        interjections: &["no"],
        adverb_gaps: true,
    },
    // de
    Rules {
        exceptions: &["nicht nur", "nicht zuletzt", "ohne zweifel", "nicht sicher"],
        heads: &[],
        absorb_only: &[],
        single_per_head: &[],
        never_absorbed: &[],
        absorb_before: 0,
        restrictive: None,
        // "noch" is not a negation ("noch einmal", "noch nicht"): "weder ... noch" counts once through "weder".
        pairs: &[],
        closers: &[],
        noun_negations: &[],
        determiners: &[],
        framed_hedges: &["für mich"],
        negative_prefixes: &["un", "miss", "nicht"],
        prefix_exceptions: &[],
        interjections: &[],
        adverb_gaps: false,
    },
    // fr
    Rules {
        exceptions: &[
            "non seulement",
            "sans doute",
            "ne importe",
            "rien que",
            "pas à pas",
            "à jamais",
        ],
        heads: &["ne"],
        absorb_only: &["personne", "plus", "point", "guere"],
        single_per_head: &["pas", "point"],
        never_absorbed: &["sans", "non", "impossible", "improbable"],
        absorb_before: 3,
        restrictive: Some("que"),
        pairs: &[("ni", "ni")],
        closers: &[],
        noun_negations: &["pas", "point", "rien"],
        determiners: &[
            "un", "le", "ce", "cet", "les", "des", "ces", "chaque", "mon", "ton", "son", "mes",
            "tes", "ses", "notre", "votre", "nos", "vos", "leur", "leurs", "premier", "premiers",
            "dernier", "derniers", "petit", "petits", "grand", "grands", "faux", "même", "deux",
            "trois", "quelques", "seul",
        ],
        framed_hedges: &["pour moi"],
        negative_prefixes: &["in", "im", "il", "ir", "dés", "dé", "mal"],
        prefix_exceptions: &[
            "démontr",
            "découvr",
            "défini",
            "dépass",
            "déten",
            "détin",
            "déplac",
            "dépos",
            "déroul",
            "détermin",
            "détourn",
            "défend",
            "dépend",
            "déclar",
            "délivr",
            "dépens",
            "impos",
            "import",
            "impress",
            "inform",
            "invent",
            "install",
            "illustr",
        ],
        interjections: &["non"],
        adverb_gaps: false,
    },
    // es
    Rules {
        exceptions: &[
            "no solo",
            "no sólo",
            "sin duda",
            "sin embargo",
            "no obstante",
        ],
        heads: &["no"],
        absorb_only: &[],
        single_per_head: &[],
        never_absorbed: &["sin", "imposible", "improbable"],
        absorb_before: 0,
        restrictive: None,
        pairs: &[("ni", "ni")],
        closers: &[],
        noun_negations: &[],
        determiners: &[],
        framed_hedges: &["para mí"],
        negative_prefixes: &["in", "im", "des", "dis"],
        prefix_exceptions: &[
            "impon",
            "impus",
            "import",
            "impres",
            "inform",
            "intent",
            "invent",
            "dispon",
            "dispus",
            "descubr",
            "describ",
            "desarroll",
            "despert",
        ],
        interjections: &["no"],
        adverb_gaps: false,
    },
    // it
    Rules {
        exceptions: &["non solo", "non soltanto", "senza dubbio", "non appena"],
        heads: &["non"],
        absorb_only: &[],
        single_per_head: &[],
        never_absorbed: &["senza", "impossibile", "improbabile"],
        absorb_before: 0,
        restrictive: None,
        pairs: &[("né", "né")],
        closers: &[],
        noun_negations: &[],
        determiners: &[],
        framed_hedges: &["per me"],
        negative_prefixes: &["in", "im", "il", "ir", "dis"],
        prefix_exceptions: &[
            "impor", "impon", "impos", "impres", "inform", "intend", "invent", "dispor", "dispon",
            "dispos", "illustr",
        ],
        interjections: &[],
        adverb_gaps: false,
    },
    // pt
    Rules {
        exceptions: &[
            "não só",
            "nao so",
            "não apenas",
            "nao apenas",
            "sem dúvida",
            "sem duvida",
            "não obstante",
            "nao obstante",
        ],
        heads: &["não", "nao"],
        absorb_only: &[],
        single_per_head: &[],
        never_absorbed: &["sem", "impossível", "improvável"],
        absorb_before: 0,
        restrictive: None,
        pairs: &[("nem", "nem")],
        closers: &[],
        noun_negations: &[],
        determiners: &[],
        framed_hedges: &["para mim"],
        negative_prefixes: &["in", "im", "des", "dis"],
        prefix_exceptions: &[
            "impor",
            "impus",
            "import",
            "impress",
            "inform",
            "intent",
            "invent",
            "dispor",
            "dispus",
            "descobr",
            "descrev",
            "desenvolv",
        ],
        interjections: &["não", "nao"],
        adverb_gaps: false,
    },
    // nl
    Rules {
        exceptions: &["niet alleen", "niet enkel", "zonder twijfel", "niet zeker"],
        heads: &[],
        absorb_only: &[],
        single_per_head: &[],
        never_absorbed: &[],
        absorb_before: 0,
        restrictive: None,
        pairs: &[("noch", "noch")],
        closers: &[],
        noun_negations: &[],
        determiners: &[],
        framed_hedges: &["voor mij"],
        negative_prefixes: &["on", "niet"],
        prefix_exceptions: &[],
        interjections: &[],
        adverb_gaps: false,
    },
];

const EN: Lexicon = Lexicon {
    negations: &[
        "not",
        "no",
        "never",
        "nothing",
        "nobody",
        "none",
        "nowhere",
        "neither",
        "nor",
        "cannot",
        "without",
        "no one",
        "rarely",
        "seldom",
        "hardly",
        "barely",
        "scarcely",
        "unlikely",
        "impossible",
        "unable",
    ],
    hedges: &[
        "may",
        "might",
        "perhaps",
        "maybe",
        "possibly",
        "probably",
        "likely",
        "unlikely",
        "seems",
        "seem",
        "seemed",
        "seemingly",
        "appears to",
        "appear to",
        "appeared to",
        "apparently",
        "presumably",
        "arguably",
        "supposedly",
        "conceivably",
        "potentially",
        "somewhat",
        "sort of",
        "sorta",
        "kinda",
        "i think",
        "i thought",
        "i suspect",
        "i guess",
        "i believe",
        "i suppose",
        "i wonder",
        "i imagine",
        "i feel like",
        "i feel that",
        "i would say",
        "i would guess",
        "i would think",
        "i do not think",
        "not sure",
        "unsure",
        "not certain",
        "uncertain",
        "tend to",
        "tends to",
        "in a way",
        "more or less",
        "to some extent",
        "could",
        "could be",
        "as far as i know",
        "if i am right",
        "possible",
        "possibility",
        "appears",
        "appear",
        "appeared",
        "suggests",
        "in my view",
        "in my opinion",
        "in my humble opinion",
        "in my honest opinion",
        "to my mind",
        "reportedly",
        "allegedly",
        "purportedly",
        "ostensibly",
        "fairly sure",
        "pretty sure",
        "quite sure",
        "reasonably sure",
        "fairly certain",
        "pretty certain",
        "almost",
        "nearly",
        "roughly",
        "approximately",
        "virtually",
        "practically",
        "my guess is",
        "chances are",
        "it looks like",
        "imo",
        "imho",
    ],
    contractions: &[
        ("can't", "cannot"),
        ("won't", "will not"),
        ("shan't", "shall not"),
        ("ain't", "is not"),
        ("don't", "do not"),
        ("doesn't", "does not"),
        ("didn't", "did not"),
        ("isn't", "is not"),
        ("aren't", "are not"),
        ("wasn't", "was not"),
        ("weren't", "were not"),
        ("haven't", "have not"),
        ("hasn't", "has not"),
        ("hadn't", "had not"),
        ("wouldn't", "would not"),
        ("shouldn't", "should not"),
        ("couldn't", "could not"),
        ("mustn't", "must not"),
        ("needn't", "need not"),
        ("mightn't", "might not"),
        ("i'm", "i am"),
        ("i'd", "i would"),
        ("i've", "i have"),
        ("i'll", "i will"),
        ("it's", "it is"),
        ("that's", "that is"),
        ("let's", "let us"),
        ("you're", "you are"),
        ("we're", "we are"),
        ("they're", "they are"),
        // Spellings without the apostrophe, common in quick notes.
        ("dont", "do not"),
        ("doesnt", "does not"),
        ("didnt", "did not"),
        ("isnt", "is not"),
        ("arent", "are not"),
        ("wasnt", "was not"),
        ("werent", "were not"),
        ("havent", "have not"),
        ("hasnt", "has not"),
        ("hadnt", "had not"),
        ("wouldnt", "would not"),
        ("shouldnt", "should not"),
        ("couldnt", "could not"),
        ("mustnt", "must not"),
        ("aint", "is not"),
        ("cant", "cannot"),
        ("wont", "will not"),
        ("dunno", "do not know"),
        ("im", "i am"),
        ("ive", "i have"),
        ("gonna", "going to"),
        ("wanna", "want to"),
    ],
};

const DE: Lexicon = Lexicon {
    negations: &[
        "nicht",
        "nie",
        "niemals",
        "kein",
        "keine",
        "keinen",
        "keinem",
        "keiner",
        "keines",
        "nichts",
        "niemand",
        "niemanden",
        "niemandem",
        "nirgends",
        "nirgendwo",
        "weder",
        "ohne",
        "keineswegs",
        "keinesfalls",
        "kaum",
        "selten",
        "unmöglich",
        "unwahrscheinlich",
    ],
    hedges: &[
        "vielleicht",
        "wahrscheinlich",
        "möglicherweise",
        "eventuell",
        "vermutlich",
        "anscheinend",
        "scheinbar",
        "offenbar",
        "wohl",
        "womöglich",
        "angeblich",
        "gewissermaßen",
        "irgendwie",
        "sozusagen",
        "scheint",
        "scheinen",
        "schien",
        "könnte",
        "könnten",
        "dürfte",
        "dürften",
        "ich glaube",
        "ich denke",
        "ich vermute",
        "ich nehme an",
        // Verb-second order after a fronted clause or adverb ("..., glaube ich", "Heute denke ich ...").
        "glaube ich",
        "glaub ich",
        "denke ich",
        "vermute ich",
        "nehme ich an",
        "nicht sicher",
        "unsicher",
        "kann sein",
        "mag sein",
        "meiner meinung nach",
        "meiner ansicht nach",
        "meines erachtens",
    ],
    contractions: &[
        ("geht's", "geht es"),
        ("gibt's", "gibt es"),
        ("wie's", "wie es"),
        ("hab's", "habe es"),
        ("zum", "zu dem"),
        ("zur", "zu der"),
        ("im", "in dem"),
        ("ins", "in das"),
        ("am", "an dem"),
        ("vom", "von dem"),
        ("beim", "bei dem"),
        ("nix", "nichts"),
        ("nich", "nicht"),
    ],
};

const FR: Lexicon = Lexicon {
    negations: &[
        "ne",
        "pas",
        "jamais",
        "rien",
        "aucun",
        "aucune",
        "nullement",
        "guère",
        "ni",
        "sans",
        "non",
        "nulle part",
        "rarement",
        "à peine",
        "impossible",
        "improbable",
    ],
    hedges: &[
        "peut-être",
        "peut-etre",
        "probablement",
        "sans doute",
        "semble",
        "semblent",
        "semblait",
        "il semble",
        "il me semble",
        "paraît",
        "il paraît",
        "je pense",
        "je crois",
        "je suppose",
        "je imagine",
        "apparemment",
        "éventuellement",
        "possiblement",
        "vraisemblablement",
        "pourrait",
        "pourraient",
        "il se peut",
        "pas sûr",
        "pas certain",
        "à mon avis",
        "à mon sens",
        "selon moi",
        // "d'après moi", as expanded.
        "de après moi",
    ],
    contractions: &[
        ("n'est", "ne est"),
        ("c'est", "ce est"),
        ("j'ai", "je ai"),
        ("qu'il", "que il"),
        ("s'il", "si il"),
        ("l'on", "le on"),
        ("au", "à le"),
        ("aux", "à les"),
        ("du", "de le"),
    ],
};

const ES: Lexicon = Lexicon {
    negations: &[
        "no",
        "nunca",
        "jamás",
        "jamas",
        "nada",
        "nadie",
        "ningún",
        "ningun",
        "ninguno",
        "ninguna",
        "ningunos",
        "ningunas",
        "ni",
        "tampoco",
        "sin",
        "rara vez",
        "raramente",
        "imposible",
        "improbable",
    ],
    hedges: &[
        "quizás",
        "quizas",
        "quizá",
        "quiza",
        "tal vez",
        "acaso",
        "probablemente",
        "posiblemente",
        "parece",
        "parecen",
        "parecía",
        "al parecer",
        "creo",
        "creo que",
        "supongo",
        "a lo mejor",
        "puede que",
        "puede ser",
        "podría",
        "podrían",
        "seguramente",
        "aparentemente",
        "no estoy seguro",
        "no estoy segura",
        "en mi opinión",
        "a mi parecer",
        "a mi juicio",
    ],
    contractions: &[("al", "a el"), ("del", "de el"), ("pa", "para")],
};

const IT: Lexicon = Lexicon {
    negations: &[
        "non",
        "mai",
        "niente",
        "nulla",
        "nessuno",
        "nessuna",
        "nessun",
        "né",
        "neanche",
        "nemmeno",
        "neppure",
        "mica",
        "senza",
        "raramente",
        "di rado",
        "impossibile",
        "improbabile",
    ],
    hedges: &[
        "forse",
        "probabilmente",
        "magari",
        "sembra",
        "sembrano",
        "sembrava",
        "pare",
        "a quanto pare",
        "credo",
        "penso",
        "suppongo",
        "possibilmente",
        "potrebbe",
        "potrebbero",
        "presumibilmente",
        "apparentemente",
        "non sono sicuro",
        "non sono sicura",
        "può darsi",
        "può essere",
        "secondo me",
        "a mio parere",
        "a mio avviso",
    ],
    contractions: &[
        ("c'è", "ci è"),
        ("com'è", "come è"),
        ("dov'è", "dove è"),
        ("cos'è", "cosa è"),
        ("po'", "poco"),
        ("nel", "in il"),
        ("della", "di la"),
    ],
};

const PT: Lexicon = Lexicon {
    negations: &[
        "não",
        "nao",
        "nunca",
        "jamais",
        "nada",
        "ninguém",
        "ninguem",
        "nenhum",
        "nenhuma",
        "nenhuns",
        "nenhumas",
        "nem",
        "tampouco",
        "sem",
        "raramente",
        "impossível",
        "improvável",
    ],
    hedges: &[
        "talvez",
        "provavelmente",
        "possivelmente",
        "parece",
        "parecem",
        "parecia",
        "acho",
        "acho que",
        "creio",
        "suponho",
        "aparentemente",
        "poderia",
        "poderiam",
        "pode ser",
        "quiçá",
        "se calhar",
        "não tenho certeza",
        "nao tenho certeza",
        // "na minha opinião", as expanded.
        "em a minha opinião",
        "a meu ver",
    ],
    contractions: &[
        ("do", "de o"),
        ("da", "de a"),
        ("no", "em o"),
        ("na", "em a"),
        ("ao", "a o"),
        ("num", "em um"),
        ("numa", "em uma"),
        ("pelo", "por o"),
        ("pela", "por a"),
        ("pra", "para"),
        ("pro", "para o"),
    ],
};

const NL: Lexicon = Lexicon {
    negations: &[
        "niet",
        "nooit",
        "geen",
        "niets",
        "niks",
        "niemand",
        "nergens",
        "noch",
        "zonder",
        "geenszins",
        "zelden",
        "nauwelijks",
        "onmogelijk",
        "onwaarschijnlijk",
    ],
    hedges: &[
        "misschien",
        "waarschijnlijk",
        "mogelijk",
        "mogelijkerwijs",
        "wellicht",
        "blijkbaar",
        "kennelijk",
        "schijnt",
        "schijnen",
        "lijkt",
        "lijken",
        "leek",
        "ik denk",
        "ik geloof",
        "ik vermoed",
        // Verb-second order ("..., denk ik", "Volgens mij geloof ik ...").
        "denk ik",
        "geloof ik",
        "vermoed ik",
        "vermoedelijk",
        "zou kunnen",
        "eventueel",
        "volgens mij",
        "niet zeker",
        "onzeker",
        "allicht",
        "naar mijn mening",
        "mijns inziens",
    ],
    contractions: &[
        ("'t", "het"),
        ("'n", "een"),
        ("'k", "ik"),
        ("z'n", "zijn"),
        ("m'n", "mijn"),
        ("zo'n", "zo een"),
        ("da's", "dat is"),
    ],
};

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn neg(text: &str, lang: &str) -> u32 {
        negations(text, lang)
    }

    #[test]
    fn lexicon_resolves_tags_and_falls_back_to_english() {
        assert_eq!(lexicon("en"), &EN);
        assert_eq!(lexicon("de-AT"), &DE);
        assert_eq!(lexicon("fr_FR"), &FR);
        assert_eq!(lexicon("ES"), &ES);
        assert_eq!(lexicon("ita"), &IT);
        assert_eq!(lexicon("pt-BR"), &PT);
        assert_eq!(lexicon("nl"), &NL);
        assert_eq!(lexicon("la"), &EN);
        assert_eq!(lexicon("other"), &EN);
        assert!(
            is_supported("de_CH") && is_supported("") && !is_supported("sv") && !is_supported("el")
        );
    }

    #[test]
    fn every_lexicon_is_lowercase_and_non_empty() {
        for id in LangId::ALL {
            let lex = &LEXICONS[id.index()];
            assert!(
                !lex.negations.is_empty() && !lex.hedges.is_empty() && !lex.contractions.is_empty()
            );
            let entries = lex
                .negations
                .iter()
                .chain(lex.hedges)
                .chain(lex.contractions.iter().map(|(k, _)| k))
                .chain(lex.contractions.iter().map(|(_, v)| v));
            for e in entries {
                assert_eq!(*e, e.to_lowercase(), "{id:?}: {e}");
            }
            let rules = &RULES[id.index()];
            for head in rules.heads {
                assert!(
                    lex.negations.contains(head),
                    "{id:?}: head {head} not a negation"
                );
            }
        }
    }

    #[test]
    fn english_contractions_never_change_the_count() {
        let pairs = [
            ("I don't agree.", "I do not agree."),
            (
                "It isn't fair and it won't last.",
                "It is not fair and it will not last.",
            ),
            ("She can't go.", "She cannot go."),
            ("She can't go.", "She can not go."),
            ("I dont think so", "I do not think so"),
            ("We shouldn’t wait", "We should not wait"),
            ("DON'T PANIC", "do not panic"),
            ("I dunno", "I do not know"),
        ];
        for (a, b) in pairs {
            assert_eq!(neg(a, "en"), neg(b, "en"), "{a} / {b}");
            assert!(neg(a, "en") > 0, "{a}");
        }
        assert_eq!(neg("It isn't fair and it won't last.", "en"), 2);
    }

    #[test]
    fn english_negation_rules() {
        assert_eq!(neg("Nobody came and nothing happened.", "en"), 2);
        assert_eq!(neg("No one knows.", "en"), 1);
        assert_eq!(neg("It is not only wrong but harmful.", "en"), 0);
        assert_eq!(neg("There is no doubt that it works.", "en"), 0);
        assert_eq!(neg("Neither Kant nor Hegel saw it.", "en"), 1);
        assert_eq!(neg("Neither Kant saw it. Nor did Hegel.", "en"), 2);
        assert_eq!(neg("No, that is wrong.", "en"), 0);
        assert_eq!(neg("No reader is neutral.", "en"), 1);
        assert_eq!(neg("I said no.", "en"), 1);
        assert_eq!(neg("I left without a word.", "en"), 1);
        assert_eq!(neg("I'm not sure it matters.", "en"), 0);
        assert_eq!(neg("I do NOT agree.", "en"), 1);
        assert_eq!(neg("", "en"), 0);
    }

    #[test]
    fn german_negations() {
        assert_eq!(neg("Ich habe keine Zeit und nie Lust.", "de"), 2);
        assert_eq!(neg("Das ist nicht nur falsch.", "de"), 0);
        assert_eq!(neg("Weder Kant noch Hegel.", "de"), 1);
        assert_eq!(neg("Er starrte in das Nichts.", "de"), 0);
        assert_eq!(neg("Nichts ist gewiss.", "de"), 1);
        assert_eq!(neg("Das hab ich nix verstanden.", "de"), 1);
    }

    #[test]
    fn french_concord() {
        assert_eq!(neg("Je ne sais pas.", "fr"), 1);
        assert_eq!(neg("Je sais pas.", "fr"), 1);
        assert_eq!(neg("Il ne dit jamais rien.", "fr"), 1);
        assert_eq!(neg("Je ne mange plus de viande.", "fr"), 1);
        assert_eq!(neg("Je n'ai que deux livres.", "fr"), 0);
        assert_eq!(neg("Rien ne va.", "fr"), 1);
        assert_eq!(neg("Je n’aime ni le thé ni le café.", "fr"), 1);
        assert_eq!(neg("Je ne sais pas et c'est pas grave.", "fr"), 2);
        assert_eq!(neg("Je ne veux pas, je ne peux pas.", "fr"), 2);
        assert_eq!(neg("C'est sans doute vrai.", "fr"), 0);
        assert_eq!(neg("Non, je ne veux pas.", "fr"), 1);
        assert_eq!(neg("Il part sans moi.", "fr"), 1);
        assert_eq!(
            neg("Ce n'est pas vrai.", "fr"),
            neg("C'est pas vrai.", "fr")
        );
    }

    #[test]
    fn spanish_italian_portuguese_concord() {
        assert_eq!(neg("No vino nadie.", "es"), 1);
        assert_eq!(neg("Nadie vino.", "es"), 1);
        assert_eq!(neg("No lo hice nunca.", "es"), neg("Nunca lo hice.", "es"));
        assert_eq!(neg("Sin embargo, es verdad.", "es"), 0);
        assert_eq!(neg("No sé y no quiero saber.", "es"), 2);
        assert_eq!(neg("Non ho mai visto niente.", "it"), 1);
        assert_eq!(neg("Nessuno è venuto.", "it"), 1);
        assert_eq!(neg("Ne parlo spesso.", "it"), 0);
        assert_eq!(neg("Né io né te.", "it"), 1);
        assert_eq!(neg("Não vi ninguém.", "pt"), 1);
        assert_eq!(neg("Nao vi ninguem.", "pt"), 1);
        assert_eq!(neg("Ninguém veio.", "pt"), 1);
        assert_eq!(neg("Moro no Brasil.", "pt"), 0);
    }

    #[test]
    fn dutch_negations() {
        assert_eq!(neg("Ik heb geen tijd en ik kom niet.", "nl"), 2);
        assert_eq!(neg("Niet alleen dat.", "nl"), 0);
        assert_eq!(neg("Noch hij noch zij.", "nl"), 1);
    }

    #[test]
    fn hedges_in_order_and_per_language() {
        assert_eq!(
            hedges("I think it might work, perhaps.", "en"),
            vec!["i think", "might", "perhaps"]
        );
        assert_eq!(
            hedges("I'd say it seems right.", "en"),
            vec!["i would say", "seems"]
        );
        assert_eq!(hedges("It works.", "en"), Vec::<String>::new());
        assert_eq!(hedges("We met in May.", "en"), Vec::<String>::new());
        assert_eq!(hedges("May I ask?", "en"), vec!["may"]);
        assert_eq!(hedges("Vielleicht hat er recht.", "de"), vec!["vielleicht"]);
        assert_eq!(
            hedges("Ich glaube, das ist wohl so.", "de"),
            vec!["ich glaube", "wohl"]
        );
        assert_eq!(
            hedges("Es geht um das Wohl aller.", "de"),
            Vec::<String>::new()
        );
        assert_eq!(hedges("C'est peut-être vrai.", "fr"), vec!["peut-être"]);
        assert_eq!(
            hedges("Il me semble que non. Je pense que oui.", "fr"),
            vec!["il me semble", "je pense"]
        );
        assert_eq!(hedges("J'imagine que oui.", "fr"), vec!["je imagine"]);
        assert_eq!(hedges("Quizás tenga razón.", "es"), vec!["quizás"]);
        assert_eq!(hedges("Forse ha ragione.", "it"), vec!["forse"]);
        assert_eq!(hedges("Talvez tenha razão.", "pt"), vec!["talvez"]);
        assert_eq!(
            hedges("Misschien heeft hij gelijk.", "nl"),
            vec!["misschien"]
        );
    }

    #[test]
    fn verb_second_hedges() {
        assert_eq!(
            hedges("Ich schreibe, glaube ich, um zu denken.", "de"),
            vec!["glaube ich"]
        );
        assert_eq!(hedges("Heute denke ich anders.", "de"), vec!["denke ich"]);
        assert_eq!(
            hedges("Gewoontes vormen ons, denk ik.", "nl"),
            vec!["denk ik"]
        );
    }

    #[test]
    fn english_hedges_with_an_adverb_inside() {
        assert_eq!(hedges("I really think so.", "en"), vec!["i think"]);
        assert_eq!(
            hedges("Meetings could honestly be emails.", "en"),
            vec!["could be"]
        );
        assert_eq!(hedges("I seriously doubt it.", "en"), Vec::<String>::new());
        assert_eq!(hedges("I, frankly, think so.", "en"), Vec::<String>::new());
    }

    #[test]
    fn near_negations_and_closers() {
        assert_eq!(neg("I rarely reread novels.", "en"), 1);
        assert_eq!(neg("I could hardly breathe.", "en"), 1);
        assert_eq!(neg("It's unlikely to work.", "en"), 1);
        assert_eq!(neg("I didn't like it, nor did my sister.", "en"), 1);
        assert_eq!(neg("Neither my sister nor I liked it.", "en"), 1);
        assert_eq!(neg("I like it. Nor do I mind the rest.", "en"), 1);
        assert_eq!(neg("Ich lese selten Romane.", "de"), 1);
        assert_eq!(neg("Je lis rarement des romans.", "fr"), 1);
        assert_eq!(neg("Leo rara vez.", "es"), 1);
        assert_eq!(neg("Ik lees zelden romans.", "nl"), 1);
    }

    #[test]
    fn german_noch_is_not_a_negation() {
        assert_eq!(neg("Ich lese das noch einmal.", "de"), 0);
        assert_eq!(neg("Ich habe es noch nicht gelesen.", "de"), 1);
        assert_eq!(neg("Weder Kant noch Hegel.", "de"), 1);
        assert_eq!(neg("Es gibt noch viel zu tun.", "de"), 0);
    }

    #[test]
    fn french_negation_words_used_as_nouns() {
        assert_eq!(neg("Il fait un pas de plus.", "fr"), 0);
        assert_eq!(neg("Un rien le fâche.", "fr"), 0);
        assert_eq!(neg("Chaque pas compte.", "fr"), 0);
        assert_eq!(neg("Il avance pas à pas.", "fr"), 0);
        assert_eq!(neg("Il ne fait pas un pas.", "fr"), 1);
        assert_eq!(neg("Ce n'est pas un pas en avant.", "fr"), 1);
        assert_eq!(neg("Il ne dit rien de plus.", "fr"), 1);
    }

    #[test]
    fn opinion_and_framed_hedges() {
        assert_eq!(
            hedges("In my opinion the sequel is better.", "en"),
            vec!["in my opinion"]
        );
        assert_eq!(hedges("IMHO it's clunky.", "en"), vec!["imho"]);
        assert_eq!(hedges("To me, it is the best.", "en"), vec!["to me"]);
        assert_eq!(hedges("It is the best, for me.", "en"), vec!["for me"]);
        assert_eq!(hedges("Give it to me.", "en"), Vec::<String>::new());
        assert_eq!(hedges("A gift for me and you.", "en"), Vec::<String>::new());
        assert_eq!(hedges("It could rain.", "en"), vec!["could"]);
        assert_eq!(
            hedges("Meiner Meinung nach stimmt das.", "de"),
            vec!["meiner meinung nach"]
        );
        assert_eq!(
            hedges("D'après moi, c'est vrai.", "fr"),
            vec!["de après moi"]
        );
        assert_eq!(hedges("Pour moi, c'est vrai.", "fr"), vec!["pour moi"]);
        assert_eq!(hedges("C'est pour moi.", "fr"), Vec::<String>::new());
        assert_eq!(hedges("Secondo me ha ragione.", "it"), vec!["secondo me"]);
        assert_eq!(
            hedges("Na minha opinião, sim.", "pt"),
            vec!["em a minha opinião"]
        );
    }

    #[test]
    fn negative_prefixes_count_against_the_other_text() {
        let p = |a: &str, b: &str| prefix_negations(a, b, "en");
        assert_eq!(p("I agree with Hume.", "I disagree with Hume."), (0, 1));
        assert_eq!(p("I'm unhappy.", "I'm happy."), (1, 0));
        assert_eq!(p("I'm not happy.", "I'm unhappy."), (0, 1));
        assert_eq!(p("It is non-violent.", "It is violent."), (1, 0));
        assert_eq!(p("She was certain.", "She was uncertain about it."), (0, 1));
        // A kept base word, a look-alike, and a word of the lexicon do not count.
        assert_eq!(p("the form", "to inform the form"), (0, 0));
        assert_eq!(p("Cover it.", "Discover it."), (0, 0));
        assert_eq!(p("It's likely.", "It's unlikely."), (0, 0));
        let fr = |a: &str, b: &str| prefix_negations(a, b, "fr");
        assert_eq!(fr("C'est faisable.", "C'est infaisable."), (0, 1));
        assert_eq!(fr("Il montre que oui.", "Il démontre que oui."), (0, 0));
        let de = |a: &str, b: &str| prefix_negations(a, b, "de");
        assert_eq!(de("Das ist klar.", "Das ist unklar."), (0, 1));
    }

    #[test]
    fn expansion_keeps_case_and_text() {
        let compiled = &COMPILED[LangId::En.index()];
        assert_eq!(expand("Dont stop.", "en", compiled), "Do not stop.");
        assert_eq!(expand("DONT STOP", "en", compiled), "DO NOT STOP");
        assert_eq!(expand("'quoted' text", "en", compiled), "'quoted' text");
        assert_eq!(expand("", "en", compiled), "");
    }
}
