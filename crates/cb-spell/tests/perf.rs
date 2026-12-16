//! The spell-check budget (DESIGN §13 `spell`): 50k words checked in 30 ms or less after warm-up.
//!
//! "Checked" is the uncached path: every paragraph of each measured document is new to the speller. Warm-up is one
//! pass over a different document (first-use costs: the skip-rule regex, dictionary memory, the allocator). Each test
//! measures five 50k-word documents:
//! - synthetic Zipf prose (`common::prose`), with Markdown and Book syntax and known misspellings;
//! - realistic prose: paragraphs drawn from the sentences of `fixtures/essay.md`, an essay written for this fixture
//!   with names, inflected and long words. Real prose costs more per word than the Zipf corpus, whose most frequent
//!   words are short and uninflected.
//!
//! The 30 ms budget is asserted on the median for optimized builds (`cargo test -p cb-spell --release --test perf`).
//! Unoptimized test builds compile this crate, and spellbook's checker (generic over its hasher, so it is
//! instantiated here), at opt-level 0: workspace `[profile.dev.package."*"]` optimizes only dependencies' own code.
//! They assert a looser bound on the fastest run, which still catches algorithmic regressions without failing when
//! parallel builds load the machine.

mod common;

use std::collections::HashSet;
use std::time::{Duration, Instant};

use cb_spell::Speller;

const WORDS: usize = 50_000;
const BUDGET: Duration = Duration::from_millis(30);
const UNOPTIMIZED_BUDGET: Duration = Duration::from_millis(250);

const ESSAY: &str = include_str!("fixtures/essay.md");

fn speller() -> (tempfile::TempDir, Speller) {
    let dir = tempfile::tempdir().expect("create a temporary directory");
    let speller =
        Speller::load_bundled(dir.path().join("user.dic")).expect("load the bundled dictionary");
    (dir, speller)
}

/// Checks each document uncached (after warming up on `warm_up`), then the first one again from the cache. Returns
/// the misspelled ranges found and asserts the budget.
fn assert_budget(
    name: &str,
    speller: &Speller,
    warm_up: &[String],
    documents: &[Vec<String>],
) -> usize {
    for p in warm_up {
        let _ = speller.check_paragraph(p);
    }
    let mut cold = Vec::new();
    let mut misspelled = 0;
    for doc in documents {
        let start = Instant::now();
        for p in doc {
            misspelled += speller.check_paragraph(p).len();
        }
        cold.push(start.elapsed());
    }
    let start = Instant::now();
    for p in &documents[0] {
        let _ = speller.check_paragraph(p);
    }
    let cached = start.elapsed();

    cold.sort();
    let (fastest, median, slowest) = (cold[0], cold[cold.len() / 2], cold[cold.len() - 1]);
    let optimized = !cfg!(debug_assertions);
    eprintln!(
        "cb-spell {name}: {WORDS} words, {} paragraphs per document; uncached min {fastest:?} median {median:?} max \
         {slowest:?}; cached {cached:?}; {misspelled} misspellings found ({} build)",
        documents[0].len(),
        if optimized {
            "optimized"
        } else {
            "unoptimized"
        },
    );
    if optimized {
        assert!(
            median <= BUDGET,
            "{name}: median {median:?} over the {BUDGET:?} budget"
        );
    } else {
        assert!(
            fastest <= UNOPTIMIZED_BUDGET,
            "{name}: fastest run {fastest:?} over the unoptimized bound {UNOPTIMIZED_BUDGET:?}"
        );
    }
    assert!(
        cached <= fastest,
        "{name}: a cached pass is never slower than an uncached one"
    );
    misspelled
}

#[test]
fn fifty_thousand_words_within_budget_after_warm_up() {
    let (_dir, speller) = speller();
    let text = |doc: Vec<common::Paragraph>| doc.into_iter().map(|p| p.text).collect::<Vec<_>>();
    let warm_up = text(common::prose(1, 5_000));
    let documents: Vec<Vec<String>> = (2..=6)
        .map(|seed| text(common::prose(seed, WORDS)))
        .collect();
    let misspelled = assert_budget("synthetic prose", &speller, &warm_up, &documents);
    assert!(misspelled > 0);
}

/// The essay's sentences, each with its closing punctuation.
fn sentences() -> Vec<&'static str> {
    let mut out = Vec::new();
    for paragraph in ESSAY.split("\n\n") {
        let mut rest = paragraph.trim();
        while !rest.is_empty() {
            let end = rest.find(". ").map_or(rest.len(), |i| i + 1);
            out.push(rest[..end].trim());
            rest = rest[end..].trim_start();
        }
    }
    out
}

/// Documents of paragraphs of three to eight essay sentences in random order, each document totalling at least
/// `words[i]` words. No paragraph appears twice, so none is ever served from the cache.
fn essay_documents(words: &[usize]) -> Vec<Vec<String>> {
    let sentences = sentences();
    let mut rng = common::Rng::new(29);
    let mut seen = HashSet::new();
    words
        .iter()
        .map(|&words| {
            let mut paragraphs = Vec::new();
            let mut total = 0;
            while total < words {
                let count = 3 + rng.below(6);
                let picked: Vec<&str> = (0..count)
                    .map(|_| sentences[rng.below(sentences.len())])
                    .collect();
                let paragraph = picked.join(" ");
                if seen.insert(paragraph.clone()) {
                    total += paragraph.split_whitespace().count();
                    paragraphs.push(paragraph);
                }
            }
            paragraphs
        })
        .collect()
}

#[test]
fn fifty_thousand_words_of_realistic_prose_within_budget_after_warm_up() {
    assert!(sentences().len() > 50, "{} sentences", sentences().len());
    let (_dir, speller) = speller();
    let mut documents = essay_documents(&[5_000, WORDS, WORDS, WORDS, WORDS, WORDS]);
    let warm_up = documents.remove(0);
    let _ = assert_budget("realistic prose", &speller, &warm_up, &documents);
}
