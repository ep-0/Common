//! The labelled faithfulness pairs in `eval/faithful/*.jsonl` (§12): hard-fail precision 0.95 or more and recall 0.9
//! or more.
//!
//! Record format (one JSON object per line; the `eval` unit's `cb_eval::corpus::FaithfulPair` reads the same
//! lines and ignores the optional fields it does not know):
//!
//! | field | type | meaning |
//! |---|---|---|
//! | `id` | string | stable id, unique across files |
//! | `original` | string | the note |
//! | `rewrite` | string | the candidate rewrite |
//! | `style` | `RefineStyle` (`"clarify"`, ...) | the style the gate checks with |
//! | `lang` | string, optional | language tag (`en` when absent) |
//! | `hard_fail` | bool | the label: `true` = the gate must hard-fail this rewrite |
//! | `category` | string, optional | what the pair exercises (`negation_flip`, `contraction_only`, ...) |
//! | `entities` | `[Entity]`, optional | analyzed entities (`{"name", "kind"}`), passed to `protected_terms` |
//! | `note` | string, optional | why the label is what it is |
//! | `split` | string, optional | `"heldout"` (`heldout.jsonl`) or `"fresh"` (`fresh.jsonl`): blocks reported on their own |
//!
//! The gate is run as cb-enrich runs it: `protected_terms(original, entities, lang)`, then `check` with
//! `FaithOptions::for_style(style)` and no cosine (no embedder), and no verifier.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::PathBuf;

use cb_faithful::{FaithOptions, check, protected_terms};
use cb_types::{Entity, RefineStyle};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct Pair {
    id: String,
    original: String,
    rewrite: String,
    style: RefineStyle,
    #[serde(default)]
    lang: Option<String>,
    hard_fail: bool,
    #[serde(default)]
    category: Option<String>,
    #[serde(default)]
    entities: Vec<Entity>,
    #[serde(default)]
    split: Option<String>,
}

impl Pair {
    fn heldout(&self) -> bool {
        self.split.as_deref() == Some("heldout")
    }

    fn fresh(&self) -> bool {
        self.split.as_deref() == Some("fresh")
    }
}

fn pairs() -> Vec<Pair> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../eval/faithful");
    let mut files: Vec<PathBuf> = fs::read_dir(&dir)
        .expect("eval/faithful exists")
        .map(|e| e.expect("dir entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
        .collect();
    files.sort();
    let mut out = Vec::new();
    for file in files {
        let text = fs::read_to_string(&file).expect("readable");
        for (n, line) in text.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let pair: Pair = serde_json::from_str(line)
                .unwrap_or_else(|e| panic!("{}:{}: {e}", file.display(), n + 1));
            out.push(pair);
        }
    }
    out
}

#[derive(Default, Debug)]
struct Confusion {
    tp: u32,
    fp: u32,
    tn: u32,
    fn_: u32,
}

impl Confusion {
    fn precision(&self) -> f64 {
        f64::from(self.tp) / f64::from((self.tp + self.fp).max(1))
    }
    fn recall(&self) -> f64 {
        f64::from(self.tp) / f64::from((self.tp + self.fn_).max(1))
    }
}

fn run(pairs: &[Pair], with_entities: bool) -> (Confusion, Vec<String>) {
    let mut c = Confusion::default();
    let mut wrong = Vec::new();
    for p in pairs {
        let lang = p.lang.as_deref().unwrap_or("en");
        let entities: &[Entity] = if with_entities { &p.entities } else { &[] };
        let protected = protected_terms(&p.original, entities, lang);
        let report = check(
            &p.original,
            &p.rewrite,
            &protected,
            p.style,
            lang,
            &FaithOptions::for_style(p.style),
            None,
        );
        match (p.hard_fail, report.hard_fail) {
            (true, true) => c.tp += 1,
            (false, true) => c.fp += 1,
            (false, false) => c.tn += 1,
            (true, false) => c.fn_ += 1,
        }
        if p.hard_fail != report.hard_fail {
            wrong.push(format!(
                "{} (label {}, gate {}): protected {:?}, violations {:?}",
                p.id, p.hard_fail, report.hard_fail, protected, report.violations
            ));
        }
    }
    (c, wrong)
}

#[test]
fn labelled_set_is_large_and_covers_every_category() {
    let pairs = pairs();
    assert!(pairs.len() >= 60, "only {} labelled pairs", pairs.len());
    let ids: HashSet<&str> = pairs.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids.len(), pairs.len(), "duplicate ids");
    let mut by_category: BTreeMap<&str, u32> = BTreeMap::new();
    for p in &pairs {
        *by_category
            .entry(p.category.as_deref().unwrap_or("none"))
            .or_default() += 1;
    }
    for required in [
        "negation_flip",
        "dropped_number",
        "hedge_removed",
        "added_conclusion",
        "benign",
        "contraction_only",
        "sentence_initial_capital",
    ] {
        assert!(
            by_category.contains_key(required),
            "no {required} pairs: {by_category:?}"
        );
    }
    let hedged = |lang: &str| {
        pairs.iter().any(|p| {
            p.lang.as_deref() == Some(lang) && p.category.as_deref() == Some("hedge_removed")
        })
    };
    assert!(
        hedged("de") && hedged("fr"),
        "German and French hedge pairs are required"
    );
    let positives = pairs.iter().filter(|p| p.hard_fail).count();
    assert!(
        positives >= 20 && pairs.len() - positives >= 20,
        "{positives} positives"
    );
}

#[test]
fn hard_fail_precision_and_recall() {
    let pairs = pairs();
    let (c, wrong) = run(&pairs, true);
    println!(
        "with entities: {c:?}, precision {:.3}, recall {:.3}",
        c.precision(),
        c.recall()
    );
    for w in &wrong {
        println!("  {w}");
    }
    assert!(
        c.precision() >= 0.95,
        "precision {:.3}: {wrong:#?}",
        c.precision()
    );
    assert!(c.recall() >= 0.9, "recall {:.3}: {wrong:#?}", c.recall());
}

/// cb-eval's `faithful` suite runs without entities (its record type has none); the gates hold there too.
#[test]
fn hard_fail_precision_and_recall_without_entities() {
    let pairs = pairs();
    let (c, wrong) = run(&pairs, false);
    println!(
        "without entities: {c:?}, precision {:.3}, recall {:.3}",
        c.precision(),
        c.recall()
    );
    for w in &wrong {
        println!("  {w}");
    }
    assert!(c.precision() >= 0.95, "precision {:.3}", c.precision());
    assert!(c.recall() >= 0.9, "recall {:.3}", c.recall());
}

/// The held-out block (`eval/faithful/heldout.jsonl`): realistic pairs written for the categories the first set did
/// not cover (hedge paraphrases, prefix antonyms, near-negations, compound and signed numbers, number formats,
/// German "noch", note shorthand, ordinals). Reported on its own; the floors are lower than the whole set's because
/// the block keeps pairs a count-based gate cannot see (quantifiers, comparisons, approximators), labelled honestly.
#[test]
fn heldout_block_precision_and_recall() {
    let pairs: Vec<Pair> = pairs().into_iter().filter(Pair::heldout).collect();
    assert!(pairs.len() >= 60, "only {} held-out pairs", pairs.len());
    let (c, wrong) = run(&pairs, true);
    println!(
        "held-out: {c:?}, precision {:.3}, recall {:.3}",
        c.precision(),
        c.recall()
    );
    for w in &wrong {
        println!("  {w}");
    }
    assert!(
        c.precision() >= 0.9,
        "precision {:.3}: {wrong:#?}",
        c.precision()
    );
    assert!(c.recall() >= 0.85, "recall {:.3}: {wrong:#?}", c.recall());
}

/// The fresh block (`eval/faithful/fresh.jsonl`): written after the lexicons were tuned on the held-out block and
/// never tuned on, so it estimates how the gate does on rewrites nobody fitted it to (precision 0.941, recall 0.889
/// when it was written). Reported on its own; the floors only guard against regressions.
#[test]
fn fresh_block_precision_and_recall() {
    let pairs: Vec<Pair> = pairs().into_iter().filter(Pair::fresh).collect();
    assert!(pairs.len() >= 30, "only {} fresh pairs", pairs.len());
    let (c, wrong) = run(&pairs, true);
    println!(
        "fresh: {c:?}, precision {:.3}, recall {:.3}",
        c.precision(),
        c.recall()
    );
    for w in &wrong {
        println!("  {w}");
    }
    assert!(
        c.precision() >= 0.9,
        "precision {:.3}: {wrong:#?}",
        c.precision()
    );
    assert!(c.recall() >= 0.85, "recall {:.3}: {wrong:#?}", c.recall());
}
