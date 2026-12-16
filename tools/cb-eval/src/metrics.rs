//! Every §12 metric and the pure scoring helpers.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;

use cb_types::{DialogueMode, Lane};
use serde::{Deserialize, Serialize};

/// A count-based rate (`hits / total`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ratio {
    /// Cases that met the criterion.
    pub hits: u32,
    /// Cases measured.
    pub total: u32,
}

impl Ratio {
    /// `hits / total`, or `None` when nothing was measured.
    pub fn value(&self) -> Option<f64> {
        (self.total > 0).then(|| f64::from(self.hits) / f64::from(self.total))
    }

    /// Counts one case.
    pub fn record(&mut self, hit: bool) {
        self.total = self.total.saturating_add(1);
        if hit {
            self.hits = self.hits.saturating_add(1);
        }
    }

    /// Adds another ratio's counts.
    pub fn absorb(&mut self, other: Ratio) {
        self.hits = self.hits.saturating_add(other.hits);
        self.total = self.total.saturating_add(other.total);
    }
}

/// Confusion counts of a binary classifier (the faithfulness gate's hard fail; positive = "hard fail").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Confusion {
    /// Labelled hard fail, gate hard-failed.
    pub true_pos: u32,
    /// Labelled acceptable, gate hard-failed.
    pub false_pos: u32,
    /// Labelled hard fail, gate passed it.
    pub false_neg: u32,
    /// Labelled acceptable, gate passed it.
    pub true_neg: u32,
}

impl Confusion {
    /// `tp / (tp + fp)`, or `None` when the gate never hard-failed.
    pub fn precision(&self) -> Option<f64> {
        let predicted = self.true_pos + self.false_pos;
        (predicted > 0).then(|| f64::from(self.true_pos) / f64::from(predicted))
    }

    /// `tp / (tp + fn)`, or `None` when no pair is labelled hard fail.
    pub fn recall(&self) -> Option<f64> {
        let actual = self.true_pos + self.false_neg;
        (actual > 0).then(|| f64::from(self.true_pos) / f64::from(actual))
    }

    /// Pairs counted.
    pub fn total(&self) -> u32 {
        self.true_pos
            .saturating_add(self.false_pos)
            .saturating_add(self.false_neg)
            .saturating_add(self.true_neg)
    }

    /// Counts one labelled case.
    pub fn record(&mut self, labelled_positive: bool, predicted_positive: bool) {
        let slot = match (labelled_positive, predicted_positive) {
            (true, true) => &mut self.true_pos,
            (false, true) => &mut self.false_pos,
            (true, false) => &mut self.false_neg,
            (false, false) => &mut self.true_neg,
        };
        *slot = slot.saturating_add(1);
    }
}

/// Latency and throughput of one lane.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LatencyStats {
    /// Calls measured.
    pub samples: u32,
    /// Median wall time per call, in milliseconds.
    pub p50_ms: f64,
    /// 95th percentile wall time per call, in milliseconds.
    pub p95_ms: f64,
    /// Mean prefill speed (tokens per second), from Ollama's metrics on cache-miss calls.
    pub prefill_tok_s: Option<f64>,
    /// Mean decode speed (tokens per second).
    pub decode_tok_s: Option<f64>,
}

impl LatencyStats {
    /// Percentiles of `wall_ms` and the means of the speed samples (non-finite and non-positive speeds ignored).
    /// `None` without a wall-time sample.
    pub fn from_samples(wall_ms: &[f64], prefill_tok_s: &[f64], decode_tok_s: &[f64]) -> Option<Self> {
        let mut sorted: Vec<f64> = wall_ms.iter().copied().filter(|v| v.is_finite()).collect();
        if sorted.is_empty() {
            return None;
        }
        sorted.sort_by(f64::total_cmp);
        Some(Self {
            samples: u32::try_from(sorted.len()).unwrap_or(u32::MAX),
            p50_ms: percentile(&sorted, 50.0),
            p95_ms: percentile(&sorted, 95.0),
            prefill_tok_s: mean(prefill_tok_s.iter().copied().filter(|v| v.is_finite() && *v > 0.0)),
            decode_tok_s: mean(decode_tok_s.iter().copied().filter(|v| v.is_finite() && *v > 0.0)),
        })
    }
}

/// One point of the dialogue presence-penalty sweep.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SweepPoint {
    /// The `presence_penalty` used for dialogue replies.
    pub presence_penalty: f32,
    /// Share of replies with at least one lint finding.
    pub lint_rate: f64,
    /// Mean [`repetition_rate`] of the replies.
    pub repetition: f64,
}

/// Every metric of one run (§12). Rates are [`Ratio`]s so the report can show counts; `None` = not measured in this
/// run (its suite was skipped).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Metrics {
    /// Structured outputs that validated on the first attempt.
    pub json_valid_first_try: Ratio,
    /// Structured outputs that needed the repair ladder.
    pub repaired: Ratio,
    /// Structured outputs that fell back to the deterministic degrade path (or failed outright).
    pub degraded: Ratio,
    /// Refinements whose faithfulness gate status was Ok.
    pub gate_pass: Ratio,
    /// Verifier verdicts that agree with the hand labels of the labelled faithfulness pairs ("changed" exactly for
    /// the pairs labelled hard fail).
    pub verifier_agreement: Ratio,
    /// Quotations whose displayed author matches the hand label (the author the note states, or none).
    pub attribution_accuracy: Ratio,
    /// Quote provenance results (Wikiquote, no model) that match the labelled `AttributionStatus`. Online only.
    pub provenance_accuracy: Ratio,
    /// Analyzed kinds that match the labelled kind (informational; no gate).
    pub kind_accuracy: Ratio,
    /// Model-guessed authors shown as attributions. Hard gate: must be 0.
    pub guessed_authors: u32,
    /// Mean Jaccard similarity of each note's tags across reruns.
    pub tag_stability: Option<f64>,
    /// Mean retrieval nDCG@5 against the hand-judged relevance.
    pub ndcg_at_5: Option<f64>,
    /// Notes whose nDCG@5 was measured.
    pub ndcg_notes: u32,
    /// Dialogue lint rate per mode (replies with at least one finding).
    pub dialogue_lint: Vec<(DialogueMode, Ratio)>,
    /// Latency per lane.
    pub latency: Vec<(Lane, LatencyStats)>,
    /// Faithfulness-gate hard-fail confusion counts on the labelled pairs.
    pub faithful: Confusion,
    /// KV prefix reuse ratio per dialogue mode (cached prompt tokens / previous prompt + reply tokens).
    pub kv_reuse: Vec<(DialogueMode, f64)>,
    /// The presence-penalty sweep.
    pub presence_sweep: Vec<SweepPoint>,
}

impl Metrics {
    /// True when the enrichment suite measured anything (the guessed-author gate needs it).
    pub fn enrich_measured(&self) -> bool {
        self.json_valid_first_try.total > 0 || self.attribution_accuracy.total > 0
    }
}

/// nDCG@k. `ranked_gains` are the graded gains of the results in ranked order (0 for an unjudged result);
/// `judged_gains` are all hand-judged gains for the note (the ideal ordering is computed from them).
/// Returns `None` when the ideal DCG is 0 (no relevant resource judged).
///
/// Uses the exponential gain `2^g - 1` and the discount `log2(rank + 1)` (rank from 1), the usual form for graded
/// relevance. Negative or non-finite gains count as 0, and the result is capped at 1 (a ranked list can only reach
/// the ideal when its gains come from the judged set).
pub fn ndcg_at_k(ranked_gains: &[f64], judged_gains: &[f64], k: usize) -> Option<f64> {
    let gain = |g: f64| if g.is_finite() && g > 0.0 { g.exp2() - 1.0 } else { 0.0 };
    let dcg = |gains: &mut dyn Iterator<Item = f64>| -> f64 {
        gains
            .take(k)
            .enumerate()
            .map(|(i, g)| gain(g) / ((i as f64) + 2.0).log2())
            .sum()
    };
    let mut ideal: Vec<f64> = judged_gains.to_vec();
    ideal.sort_by(|a, b| gain(*b).total_cmp(&gain(*a)));
    let idcg = dcg(&mut ideal.into_iter());
    if idcg <= 0.0 {
        return None;
    }
    let actual = dcg(&mut ranked_gains.iter().copied());
    Some((actual / idcg).clamp(0.0, 1.0))
}

/// Jaccard similarity of two tag sets (1.0 when both are empty).
pub fn jaccard<T: Eq + Hash>(a: &[T], b: &[T]) -> f64 {
    let a: HashSet<&T> = a.iter().collect();
    let b: HashSet<&T> = b.iter().collect();
    let union = a.union(&b).count();
    if union == 0 {
        return 1.0;
    }
    let inter = a.intersection(&b).count();
    inter as f64 / union as f64
}

/// Mean pairwise [`jaccard`] over every pair of runs (1.0 for fewer than two runs).
pub fn mean_pairwise_jaccard<T: Eq + Hash>(runs: &[Vec<T>]) -> f64 {
    let mut sum = 0.0;
    let mut pairs = 0u32;
    for (i, a) in runs.iter().enumerate() {
        for b in &runs[i + 1..] {
            sum += jaccard(a, b);
            pairs += 1;
        }
    }
    if pairs == 0 { 1.0 } else { sum / f64::from(pairs) }
}

/// Share of repeated word trigrams in `text` (0.0 = none), the repetition metric of the presence-penalty sweep.
///
/// Words are runs of letters, digits and apostrophes, compared case-insensitively; a trigram counts as repeated
/// each time it occurs after its first occurrence. Text with fewer than three words scores 0.
pub fn repetition_rate(text: &str) -> f64 {
    let words: Vec<String> = text
        .split(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '\u{2019}'))
        .map(|w| w.trim_matches(|c| c == '\'' || c == '\u{2019}'))
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    if words.len() < 3 {
        return 0.0;
    }
    let mut seen: HashMap<(&str, &str, &str), u32> = HashMap::new();
    let mut repeated = 0u32;
    let mut total = 0u32;
    for w in words.windows(3) {
        total += 1;
        let count = seen.entry((&w[0], &w[1], &w[2])).or_insert(0);
        if *count > 0 {
            repeated += 1;
        }
        *count += 1;
    }
    f64::from(repeated) / f64::from(total)
}

/// The `p`-th percentile (0 to 100) of an ascending, non-empty slice, by linear interpolation between ranks.
/// 0.0 for an empty slice.
pub fn percentile(sorted: &[f64], p: f64) -> f64 {
    match sorted {
        [] => 0.0,
        [only] => *only,
        _ => {
            let rank = (p.clamp(0.0, 100.0) / 100.0) * (sorted.len() - 1) as f64;
            let lo = rank.floor() as usize;
            let hi = rank.ceil() as usize;
            let frac = rank - lo as f64;
            sorted[lo] + (sorted[hi] - sorted[lo]) * frac
        }
    }
}

/// Arithmetic mean, `None` for no values.
pub fn mean(values: impl IntoIterator<Item = f64>) -> Option<f64> {
    let (sum, n) = values
        .into_iter()
        .fold((0.0, 0u32), |(s, n), v| (s + v, n + 1));
    (n > 0).then(|| sum / f64::from(n))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn ratio_and_confusion_counts() {
        let mut r = Ratio::default();
        assert_eq!(r.value(), None);
        r.record(true);
        r.record(false);
        assert_eq!(r, Ratio { hits: 1, total: 2 });
        r.absorb(Ratio { hits: 2, total: 2 });
        assert_eq!(r.value(), Some(0.75));

        let mut c = Confusion::default();
        assert_eq!((c.precision(), c.recall(), c.total()), (None, None, 0));
        c.record(true, true);
        c.record(true, false);
        c.record(false, true);
        c.record(false, false);
        c.record(false, false);
        assert_eq!(
            c,
            Confusion {
                true_pos: 1,
                false_pos: 1,
                false_neg: 1,
                true_neg: 2
            }
        );
        assert_eq!(c.precision(), Some(0.5));
        assert_eq!(c.recall(), Some(0.5));
        assert_eq!(c.total(), 5);
    }

    #[test]
    fn ndcg_of_the_ideal_order_is_one() {
        let judged = [3.0, 2.0, 0.0, 1.0];
        assert_eq!(ndcg_at_k(&[3.0, 2.0, 1.0, 0.0, 0.0], &judged, 5), Some(1.0));
    }

    #[test]
    fn ndcg_known_value() {
        // Ranked [0, 3]: DCG = 7 / log2(3); ideal [3]: 7 / log2(2) = 7.
        let v = ndcg_at_k(&[0.0, 3.0], &[3.0], 5).expect("defined");
        assert!(close(v, 1.0 / 3f64.log2()), "{v}");
        // Order matters with several relevant results.
        let good = ndcg_at_k(&[3.0, 1.0], &[3.0, 1.0], 5).expect("defined");
        let bad = ndcg_at_k(&[1.0, 3.0], &[3.0, 1.0], 5).expect("defined");
        assert!(close(good, 1.0) && bad < good, "{good} {bad}");
    }

    #[test]
    fn ndcg_only_counts_the_top_k() {
        assert_eq!(ndcg_at_k(&[0.0, 0.0, 3.0], &[3.0], 2), Some(0.0));
        assert!(ndcg_at_k(&[0.0, 0.0, 3.0], &[3.0], 3).expect("defined") > 0.0);
    }

    #[test]
    fn ndcg_is_undefined_without_relevant_judgements() {
        assert_eq!(ndcg_at_k(&[1.0], &[], 5), None);
        assert_eq!(ndcg_at_k(&[1.0], &[0.0, -1.0, f64::NAN], 5), None);
        assert_eq!(ndcg_at_k(&[], &[2.0], 0), None);
    }

    #[test]
    fn ndcg_is_capped_at_one() {
        // A ranked gain that is not among the judged ones cannot push the score over 1.
        assert_eq!(ndcg_at_k(&[3.0, 3.0], &[3.0], 5), Some(1.0));
        assert_eq!(ndcg_at_k(&[], &[3.0], 5), Some(0.0));
    }

    #[test]
    fn jaccard_cases() {
        let empty: [&str; 0] = [];
        assert_eq!(jaccard(&empty, &empty), 1.0);
        assert_eq!(jaccard(&["a"], &empty), 0.0);
        assert_eq!(jaccard(&["a", "b"], &["b", "a"]), 1.0);
        assert!(close(jaccard(&["a", "b", "b"], &["b", "c"]), 1.0 / 3.0));
    }

    #[test]
    fn mean_pairwise_jaccard_cases() {
        assert_eq!(mean_pairwise_jaccard::<&str>(&[]), 1.0);
        assert_eq!(mean_pairwise_jaccard(&[vec!["a"]]), 1.0);
        let runs = vec![vec!["a", "b"], vec!["a", "b"], vec!["c"]];
        // Pairs: 1.0, 0.0, 0.0.
        assert!(close(mean_pairwise_jaccard(&runs), 1.0 / 3.0));
    }

    #[test]
    fn repetition_rate_cases() {
        assert_eq!(repetition_rate(""), 0.0);
        assert_eq!(repetition_rate("two words"), 0.0);
        assert_eq!(repetition_rate("one two three four"), 0.0);
        // "a b c a b c": trigrams abc, bca, cab, abc -> 1 repeated of 4.
        assert!(close(repetition_rate("a b c a b c"), 0.25));
        // Case and punctuation do not matter.
        assert!(close(repetition_rate("What is it? what is it."), 0.25));
        let looping = "I think so. I think so. I think so. I think so.";
        assert!(repetition_rate(looping) > 0.6, "{}", repetition_rate(looping));
        // Apostrophes stay inside words.
        assert_eq!(repetition_rate("don't do that don't"), 0.0);
    }

    #[test]
    fn percentiles_and_means() {
        assert_eq!(percentile(&[], 50.0), 0.0);
        assert_eq!(percentile(&[7.0], 95.0), 7.0);
        let v = [1.0, 2.0, 3.0, 4.0, 5.0];
        assert_eq!(percentile(&v, 50.0), 3.0);
        assert!(close(percentile(&v, 95.0), 4.8));
        assert_eq!(percentile(&v, 0.0), 1.0);
        assert_eq!(percentile(&v, 100.0), 5.0);
        assert_eq!(mean([]), None);
        assert_eq!(mean([1.0, 2.0]), Some(1.5));
    }

    #[test]
    fn latency_stats_from_samples() {
        assert_eq!(LatencyStats::from_samples(&[], &[1.0], &[1.0]), None);
        let s = LatencyStats::from_samples(&[300.0, 100.0, 200.0], &[], &[10.0, 0.0, 30.0, f64::NAN])
            .expect("stats");
        assert_eq!(s.samples, 3);
        assert_eq!(s.p50_ms, 200.0);
        assert!(close(s.p95_ms, 290.0));
        assert_eq!(s.prefill_tok_s, None);
        assert_eq!(s.decode_tok_s, Some(20.0));
    }

    #[test]
    fn metrics_round_trip_and_tolerate_missing_fields() {
        let m = Metrics {
            json_valid_first_try: Ratio { hits: 9, total: 10 },
            guessed_authors: 1,
            tag_stability: Some(0.8),
            dialogue_lint: vec![(DialogueMode::Socratic, Ratio { hits: 1, total: 4 })],
            latency: vec![(Lane::Gpu, LatencyStats::default())],
            kv_reuse: vec![(DialogueMode::Open, 0.97)],
            presence_sweep: vec![SweepPoint {
                presence_penalty: 1.0,
                lint_rate: 0.2,
                repetition: 0.01,
            }],
            ..Metrics::default()
        };
        let json = serde_json::to_string(&m).expect("serialize");
        let back: Metrics = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back, m);
        // A run saved before a metric existed still loads.
        let old: Metrics = serde_json::from_str(r#"{"guessed_authors": 2}"#).expect("old run");
        assert_eq!(old.guessed_authors, 2);
        assert!(!old.enrich_measured());
        assert!(m.enrich_measured());
    }
}
