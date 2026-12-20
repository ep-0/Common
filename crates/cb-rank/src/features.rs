//! Individual ranking features, each in [0, 1] (DESIGN §8.7 "Features").

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use cb_text::tokens::{content_words, stopwords, words};
use cb_types::{Resource, ResourceKind, SourceId};

use crate::dedupe::{fold_term, title_key};

/// BM25 term-frequency saturation.
const BM25_K1: f32 = 1.2;
/// BM25 length normalization.
const BM25_B: f32 = 0.75;
/// Typical content-word length of a candidate's "title. snippet" (a title plus a 300-character snippet).
const AVG_DOC_TERMS: f32 = 25.0;
/// Matching this many distinct note terms (at full strength) gives the maximum lexical score, so a long note is not
/// penalized for words a short candidate text cannot hold.
const SATURATION_TERMS: f32 = 6.0;
/// Authority of a resource without any hit (no source to judge it by).
const UNKNOWN_AUTHORITY: f32 = 0.5;

/// Languages with tokenizer data in cb-text, in the order a tie is broken ("en" first).
pub(crate) const LANGS: [&str; 7] = ["en", "de", "fr", "es", "it", "pt", "nl"];

static STOP_SETS: LazyLock<Vec<HashSet<&'static str>>> = LazyLock::new(|| {
    LANGS
        .iter()
        .map(|l| stopwords(l).iter().copied().collect())
        .collect()
});

/// BM25-lite overlap of `a`'s content words (the note) with `b` (candidate "title. snippet"), in [0, 1]. Replaces
/// the semantic feature when there is no embedder.
///
/// Each distinct content word of `a` scores its BM25 term weight in `b` (saturating with repeats, normalized by `b`'s
/// length, capped at 1 per word); the sum is divided by the number of distinct words of `a`, but never by more than
/// six, so a candidate that matches six of a long note's words scores 1. Both texts are tokenized with the language
/// of `a` (guessed from its stopwords among cb-text's seven languages; English by default), and terms are compared
/// without diacritics. Empty input gives 0.
#[must_use]
pub fn lexical_similarity(a: &str, b: &str) -> f32 {
    LexQuery::new(a).score(b)
}

/// Source authority as further reading: SEP 1.0, IEP 0.9, a scholarly book 0.8, Open Library/Gutenberg (classic
/// and primary texts) 0.75, other scholarly kinds 0.7, a scholarly paper 0.6, Wikipedia 0.6.
///
/// Encyclopedia entries and book-length treatments rank above single papers: a narrow study that merely bears on a
/// note is weaker reading than an overview (scholarly indexes: OpenAlex, Crossref, Semantic Scholar, Europe PMC,
/// DOAJ). CORE (repository aggregator) 0.7, arXiv (preprints) 0.6, Wikiquote
/// and Wikidata 0.5.
#[must_use]
pub fn authority_prior(source: SourceId, kind: ResourceKind) -> f32 {
    let scholarly = |kind: ResourceKind| match kind {
        ResourceKind::Book => 0.8,
        ResourceKind::Paper => 0.6,
        ResourceKind::Encyclopedia
        | ResourceKind::PrimaryText
        | ResourceKind::Reference
        | ResourceKind::QuoteSource => 0.7,
    };
    match source {
        SourceId::Sep => 1.0,
        SourceId::Iep => 0.9,
        SourceId::OpenAlex
        | SourceId::OpenAlexSemantic
        | SourceId::Crossref
        | SourceId::SemanticScholar
        | SourceId::EuropePmc
        | SourceId::Doaj => scholarly(kind),
        SourceId::OpenLibrary | SourceId::Gutenberg => 0.75,
        SourceId::Core => 0.7,
        SourceId::Wikipedia | SourceId::Arxiv => 0.6,
        SourceId::Wikiquote | SourceId::Wikidata => 0.5,
    }
}

/// Reciprocal-rank fusion: sum of `1 / (k + rank)` over every (source, query, rank) list entry; `k` is 60. The
/// caller divides by the maximum in the set.
///
/// A (source, query) list that appears more than once counts once, at its best rank. Entries whose denominator is
/// not a positive finite number contribute nothing.
#[must_use]
pub fn rrf(ranks: &[(SourceId, String, u32)], k: f32) -> f32 {
    let mut best: Vec<(SourceId, &str, u32)> = Vec::with_capacity(ranks.len());
    for (source, query, rank) in ranks {
        if let Some(seen) = best.iter_mut().find(|b| b.0 == *source && b.1 == query) {
            seen.2 = seen.2.min(*rank);
        } else {
            best.push((*source, query, *rank));
        }
    }
    best.iter()
        .map(|&(_, _, rank)| {
            let d = k + rank as f32;
            if d.is_finite() && d > 0.0 {
                1.0 / d
            } else {
                0.0
            }
        })
        .sum()
}

/// A tokenized note for repeated [`lexical_similarity`] scoring against many candidates.
pub(crate) struct LexQuery {
    lang: &'static str,
    terms: Vec<String>,
}

impl LexQuery {
    pub(crate) fn new(note: &str) -> Self {
        let lang = guess_lang(note);
        let mut terms = terms_of(note, lang);
        let mut seen = HashSet::new();
        terms.retain(|t| seen.insert(t.clone()));
        Self { lang, terms }
    }

    pub(crate) fn score(&self, doc: &str) -> f32 {
        if self.terms.is_empty() {
            return 0.0;
        }
        let doc_terms = terms_of(doc, self.lang);
        if doc_terms.is_empty() {
            return 0.0;
        }
        let mut tf: HashMap<&str, u32> = HashMap::new();
        for t in &doc_terms {
            *tf.entry(t.as_str()).or_default() += 1;
        }
        let len_norm = 1.0 - BM25_B + BM25_B * (doc_terms.len() as f32 / AVG_DOC_TERMS);
        let sum: f32 = self
            .terms
            .iter()
            .filter_map(|t| tf.get(t.as_str()))
            .map(|&f| {
                let f = f as f32;
                (f * (BM25_K1 + 1.0) / (f + BM25_K1 * len_norm)).min(1.0)
            })
            .sum();
        let denom = (self.terms.len() as f32).min(SATURATION_TERMS);
        (sum / denom).clamp(0.0, 1.0)
    }
}

/// Every word of `text`, folded without diacritics, in order.
pub(crate) fn words_of(text: &str) -> Vec<String> {
    words(text).into_iter().filter_map(fold_words).collect()
}

/// What French and Italian put in front of a vowel ("l'éternel", "dell'anima"). It is dropped: titles usually have it
/// where a query does not.
const ELISIONS: &[&str] = &[
    "l", "d", "j", "m", "n", "s", "t", "c", "qu", "jusqu", "lorsqu", "puisqu", "dell", "nell", "all", "sull", "dall",
    "un", "quell",
];

/// One word as [`words`] gives it, folded; nothing when no letter or digit is left.
pub(crate) fn fold_words(word: &str) -> Option<String> {
    let rest = match word.split_once(['\'', '\u{2019}']) {
        Some((head, rest)) if !rest.is_empty() && ELISIONS.contains(&fold_term(head).as_str()) => rest,
        _ => word,
    };
    Some(fold_term(rest)).filter(|w| !w.is_empty())
}

/// Content words of `text` in `lang`, folded without diacritics.
pub(crate) fn terms_of(text: &str, lang: &str) -> Vec<String> {
    content_words(text, lang)
        .iter()
        .map(|w| fold_term(w))
        .filter(|w| !w.is_empty())
        .collect()
}

/// The language whose stopwords occur most often in `text` (English on a tie or without any).
pub(crate) fn guess_lang(text: &str) -> &'static str {
    guess_lang_of(text, 1)
}

/// [`guess_lang`], English unless at least `least` stopwords say otherwise.
pub(crate) fn guess_lang_of(text: &str, least: usize) -> &'static str {
    let lower: Vec<String> = words(text).iter().map(|w| w.to_lowercase()).collect();
    let mut best = (LANGS[0], 0usize);
    for (lang, set) in LANGS.iter().zip(STOP_SETS.iter()) {
        let hits = lower.iter().filter(|w| set.contains(w.as_str())).count();
        if hits >= least && hits > best.1 {
            best = (lang, hits);
        }
    }
    best.0
}

/// Content-word set of a title for title Jaccard (the words of its title key when it has no content words).
pub(crate) fn title_terms(title: &str) -> HashSet<String> {
    let set: HashSet<String> = terms_of(title, guess_lang(title)).into_iter().collect();
    if set.is_empty() {
        title_key(title)
            .split(' ')
            .filter(|w| !w.is_empty())
            .map(str::to_owned)
            .collect()
    } else {
        set
    }
}

/// Jaccard similarity of two term sets; 0 when both are empty.
pub(crate) fn jaccard(a: &HashSet<String>, b: &HashSet<String>) -> f32 {
    let union = a.union(b).count();
    if union == 0 {
        return 0.0;
    }
    a.intersection(b).count() as f32 / union as f32
}

/// Cosine similarity in [-1, 1]; `None` when the vectors differ in length, are empty, have zero norm or hold
/// non-finite values.
pub(crate) fn cosine(a: &[f32], b: &[f32]) -> Option<f32> {
    if a.len() != b.len() || a.is_empty() {
        return None;
    }
    let (mut dot, mut na, mut nb) = (0.0f64, 0.0f64, 0.0f64);
    for (&x, &y) in a.iter().zip(b) {
        let (x, y) = (f64::from(x), f64::from(y));
        dot += x * y;
        na += x * x;
        nb += y * y;
    }
    let denom = (na * nb).sqrt();
    if !(dot.is_finite() && denom.is_finite()) || denom <= 0.0 {
        return None;
    }
    Some((dot / denom).clamp(-1.0, 1.0) as f32)
}

/// The authority of a resource: the best prior over the sources it appeared in.
pub(crate) fn resource_authority(r: &Resource) -> f32 {
    r.hits
        .iter()
        .map(|h| authority_prior(h.source, r.kind))
        .reduce(f32::max)
        .unwrap_or(UNKNOWN_AUTHORITY)
}

/// 1 for open access (an OA URL), public domain (Gutenberg) or free full text (SEP, IEP, Wikipedia, Wikiquote, arXiv,
/// DOAJ), else 0.
pub(crate) fn access(r: &Resource) -> f32 {
    let oa = r.oa_url.as_deref().is_some_and(|u| !u.trim().is_empty());
    let free_source = r.hits.iter().any(|h| {
        matches!(
            h.source,
            SourceId::Sep
                | SourceId::Iep
                | SourceId::Wikipedia
                | SourceId::Wikiquote
                | SourceId::Gutenberg
                | SourceId::Arxiv
                | SourceId::Doaj
        )
    });
    if oa || free_source { 1.0 } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_guess() {
        assert_eq!(guess_lang("The unexamined life is not worth living."), "en");
        assert_eq!(
            guess_lang("Der Mensch ist, was er isst, und nicht mehr."),
            "de"
        );
        assert_eq!(
            guess_lang("Le cœur a ses raisons que la raison ne connaît point."),
            "fr"
        );
        assert_eq!(guess_lang("Amor fati"), "en");
        assert_eq!(guess_lang(""), "en");
    }

    #[test]
    fn cosine_edge_cases() {
        assert_eq!(cosine(&[], &[]), None);
        assert_eq!(cosine(&[1.0], &[1.0, 0.0]), None);
        assert_eq!(cosine(&[0.0, 0.0], &[1.0, 0.0]), None);
        assert_eq!(cosine(&[f32::NAN, 0.0], &[1.0, 0.0]), None);
        assert_eq!(cosine(&[f32::INFINITY, 0.0], &[1.0, 0.0]), None);
        let c = cosine(&[1.0, 0.0], &[0.0, 1.0]).unwrap();
        assert!(c.abs() < 1e-6);
        let c = cosine(&[1.0, 1.0], &[2.0, 2.0]).unwrap();
        assert!((c - 1.0).abs() < 1e-6);
        let c = cosine(&[1.0, 0.0], &[-1.0, 0.0]).unwrap();
        assert!((c + 1.0).abs() < 1e-6);
    }

    #[test]
    fn jaccard_of_titles() {
        let a = title_terms("The Problem of Evil");
        let b = title_terms("The Problem of Induction");
        assert!((jaccard(&a, &b) - 1.0 / 3.0).abs() < 1e-6, "{a:?} {b:?}");
        assert!((jaccard(&a, &a) - 1.0).abs() < 1e-6);
        assert_eq!(jaccard(&HashSet::new(), &HashSet::new()), 0.0);
        // A title made only of stopwords still has terms.
        assert!(!title_terms("Being and Time").is_empty());
        assert!(!title_terms("It").is_empty());
    }

    #[test]
    fn lexical_ignores_diacritics_and_case() {
        let s = lexical_similarity(
            "Épictète on freedom",
            "EPICTETE and the freedom of the will",
        );
        assert!(s > 0.3, "{s}");
    }
}
