//! The prompt regression gates (§12): a prompt-version bump fails if JSON-valid-first-try drops more than 2 points,
//! gate precision falls below 0.95 or recall below 0.9, attribution accuracy drops, any guessed author appears, or
//! nDCG@5 drops more than 0.03.

use crate::metrics::{Metrics, Ratio};

/// Largest allowed drop of JSON-valid-first-try against the previous run, in percentage points.
pub const MAX_JSON_VALID_DROP_POINTS: f64 = 2.0;
/// Minimum faithfulness-gate hard-fail precision on the labelled pairs.
pub const MIN_FAITHFUL_PRECISION: f64 = 0.95;
/// Minimum faithfulness-gate hard-fail recall on the labelled pairs.
pub const MIN_FAITHFUL_RECALL: f64 = 0.9;
/// Largest allowed drop of nDCG@5 against the previous run.
pub const MAX_NDCG_DROP: f64 = 0.03;
/// Float slack for the comparisons (so 0.95 computed as 19/20 passes "0.95 or more").
const EPS: f64 = 1e-9;

/// One regression gate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Gate {
    /// JSON-valid-first-try dropped at most [`MAX_JSON_VALID_DROP_POINTS`].
    JsonValidFirstTry,
    /// Faithfulness precision at least [`MIN_FAITHFUL_PRECISION`].
    FaithfulPrecision,
    /// Faithfulness recall at least [`MIN_FAITHFUL_RECALL`].
    FaithfulRecall,
    /// Attribution accuracy did not drop.
    AttributionAccuracy,
    /// Zero model-guessed authors shown as attributions (absolute; no baseline needed).
    NoGuessedAuthors,
    /// nDCG@5 dropped at most [`MAX_NDCG_DROP`].
    Ndcg5,
}

impl Gate {
    /// Every gate, in report order.
    pub const ALL: [Gate; 6] = [
        Gate::JsonValidFirstTry,
        Gate::FaithfulPrecision,
        Gate::FaithfulRecall,
        Gate::AttributionAccuracy,
        Gate::NoGuessedAuthors,
        Gate::Ndcg5,
    ];

    /// The gate's name in the report.
    pub fn label(self) -> &'static str {
        match self {
            Gate::JsonValidFirstTry => "JSON valid first try",
            Gate::FaithfulPrecision => "Faithfulness precision",
            Gate::FaithfulRecall => "Faithfulness recall",
            Gate::AttributionAccuracy => "Attribution accuracy",
            Gate::NoGuessedAuthors => "No guessed authors",
            Gate::Ndcg5 => "nDCG@5",
        }
    }
}

/// The outcome of one gate.
#[derive(Clone, Debug, PartialEq)]
pub struct GateResult {
    /// Which gate.
    pub gate: Gate,
    /// `Pass`, `Fail`, or `Skipped` (the metric was not measured, or a relative gate has no baseline).
    pub verdict: Verdict,
    /// One line for the report ("94.1% -> 91.0% (-3.1 points, limit 2.0)").
    pub detail: String,
}

/// A gate's verdict.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Verdict {
    /// The gate held.
    Pass,
    /// The gate failed; the run exits with code 1.
    Fail,
    /// Not evaluated (metric not measured, or no baseline for a relative gate).
    Skipped,
}

impl Verdict {
    /// `PASS`, `FAIL` or `skipped`.
    pub fn label(self) -> &'static str {
        match self {
            Verdict::Pass => "PASS",
            Verdict::Fail => "FAIL",
            Verdict::Skipped => "skipped",
        }
    }
}

/// Evaluates every gate in [`Gate::ALL`] order. Relative gates compare with `previous` and are `Skipped` without it.
pub fn evaluate(current: &Metrics, previous: Option<&Metrics>) -> Vec<GateResult> {
    Gate::ALL
        .into_iter()
        .map(|gate| {
            let (verdict, detail) = match gate {
                Gate::JsonValidFirstTry => json_valid(current, previous),
                Gate::FaithfulPrecision => faithful_precision(current),
                Gate::FaithfulRecall => faithful_recall(current),
                Gate::AttributionAccuracy => attribution(current, previous),
                Gate::NoGuessedAuthors => guessed_authors(current),
                Gate::Ndcg5 => ndcg(current, previous),
            };
            GateResult {
                gate,
                verdict,
                detail,
            }
        })
        .collect()
}

/// True when no gate failed (skipped gates do not fail a run).
pub fn all_passed(results: &[GateResult]) -> bool {
    results.iter().all(|r| r.verdict != Verdict::Fail)
}

fn pct(v: f64) -> String {
    format!("{:.1}%", v * 100.0)
}

fn json_valid(current: &Metrics, previous: Option<&Metrics>) -> (Verdict, String) {
    let Some(cur) = current.json_valid_first_try.value() else {
        return (Verdict::Skipped, "not measured (enrich suite not run)".into());
    };
    let Some(prev) = previous.and_then(|p| p.json_valid_first_try.value()) else {
        return (Verdict::Skipped, format!("{}; no baseline", pct(cur)));
    };
    let delta_points = (cur - prev) * 100.0;
    let detail = format!(
        "{} -> {} ({delta_points:+.1} points, limit {MAX_JSON_VALID_DROP_POINTS:.1})",
        pct(prev),
        pct(cur)
    );
    if -delta_points > MAX_JSON_VALID_DROP_POINTS + EPS {
        (Verdict::Fail, detail)
    } else {
        (Verdict::Pass, detail)
    }
}

fn faithful_precision(current: &Metrics) -> (Verdict, String) {
    let c = current.faithful;
    if c.total() == 0 {
        return (Verdict::Skipped, "not measured (faithful suite not run)".into());
    }
    match c.precision() {
        // The gate never hard-failed a pair: no false positive is possible; recall reports the misses.
        None => (
            Verdict::Pass,
            format!("no hard fails on {} pairs (precision undefined)", c.total()),
        ),
        Some(p) => {
            let detail = format!(
                "{p:.3} (tp {}, fp {}; minimum {MIN_FAITHFUL_PRECISION:.2})",
                c.true_pos, c.false_pos
            );
            if p + EPS >= MIN_FAITHFUL_PRECISION {
                (Verdict::Pass, detail)
            } else {
                (Verdict::Fail, detail)
            }
        }
    }
}

fn faithful_recall(current: &Metrics) -> (Verdict, String) {
    let c = current.faithful;
    if c.total() == 0 {
        return (Verdict::Skipped, "not measured (faithful suite not run)".into());
    }
    match c.recall() {
        None => (Verdict::Skipped, "no pair is labelled hard fail".into()),
        Some(r) => {
            let detail = format!(
                "{r:.3} (tp {}, fn {}; minimum {MIN_FAITHFUL_RECALL:.2})",
                c.true_pos, c.false_neg
            );
            if r + EPS >= MIN_FAITHFUL_RECALL {
                (Verdict::Pass, detail)
            } else {
                (Verdict::Fail, detail)
            }
        }
    }
}

/// Compares one accuracy ratio with the baseline: `None` when either side was not measured.
fn compare_accuracy(name: &str, cur: Ratio, prev: Option<Ratio>) -> Option<(bool, String)> {
    let c = cur.value()?;
    let p = prev?.value()?;
    let dropped = c + EPS < p;
    Some((dropped, format!("{name} {} -> {}", pct(p), pct(c))))
}

fn attribution(current: &Metrics, previous: Option<&Metrics>) -> (Verdict, String) {
    if current.attribution_accuracy.total == 0 && current.provenance_accuracy.total == 0 {
        return (Verdict::Skipped, "not measured (enrich suite not run)".into());
    }
    let Some(prev) = previous else {
        let mut parts = Vec::new();
        if let Some(v) = current.attribution_accuracy.value() {
            parts.push(format!("displayed author {}", pct(v)));
        }
        if let Some(v) = current.provenance_accuracy.value() {
            parts.push(format!("provenance {}", pct(v)));
        }
        return (Verdict::Skipped, format!("{}; no baseline", parts.join(", ")));
    };
    let checks: Vec<(bool, String)> = [
        compare_accuracy(
            "displayed author",
            current.attribution_accuracy,
            Some(prev.attribution_accuracy),
        ),
        compare_accuracy(
            "provenance",
            current.provenance_accuracy,
            Some(prev.provenance_accuracy),
        ),
    ]
    .into_iter()
    .flatten()
    .collect();
    if checks.is_empty() {
        return (
            Verdict::Skipped,
            "no measurement shared with the baseline".into(),
        );
    }
    let failed = checks.iter().any(|(dropped, _)| *dropped);
    let detail = checks
        .into_iter()
        .map(|(dropped, d)| if dropped { format!("{d} (dropped)") } else { d })
        .collect::<Vec<_>>()
        .join("; ");
    if failed {
        (Verdict::Fail, detail)
    } else {
        (Verdict::Pass, detail)
    }
}

fn guessed_authors(current: &Metrics) -> (Verdict, String) {
    if !current.enrich_measured() {
        return (Verdict::Skipped, "not measured (enrich suite not run)".into());
    }
    match current.guessed_authors {
        0 => (Verdict::Pass, "0 guessed authors shown".into()),
        n => (
            Verdict::Fail,
            format!("{n} model-guessed author(s) shown as attributions (must be 0)"),
        ),
    }
}

fn ndcg(current: &Metrics, previous: Option<&Metrics>) -> (Verdict, String) {
    let Some(cur) = current.ndcg_at_5 else {
        return (
            Verdict::Skipped,
            "not measured (retrieval suite not run or offline)".into(),
        );
    };
    let Some(prev) = previous.and_then(|p| p.ndcg_at_5) else {
        return (Verdict::Skipped, format!("{cur:.3}; no baseline"));
    };
    let delta = cur - prev;
    let detail = format!("{prev:.3} -> {cur:.3} ({delta:+.3}, limit {MAX_NDCG_DROP:.2})");
    if -delta > MAX_NDCG_DROP + EPS {
        (Verdict::Fail, detail)
    } else {
        (Verdict::Pass, detail)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::Confusion;

    fn verdicts(results: &[GateResult]) -> Vec<(Gate, Verdict)> {
        results.iter().map(|r| (r.gate, r.verdict)).collect()
    }

    fn verdict_of(results: &[GateResult], gate: Gate) -> Verdict {
        results
            .iter()
            .find(|r| r.gate == gate)
            .map(|r| r.verdict)
            .expect("every gate is evaluated")
    }

    fn measured() -> Metrics {
        Metrics {
            json_valid_first_try: Ratio { hits: 95, total: 100 },
            attribution_accuracy: Ratio { hits: 18, total: 20 },
            provenance_accuracy: Ratio { hits: 7, total: 8 },
            ndcg_at_5: Some(0.60),
            faithful: Confusion {
                true_pos: 95,
                false_pos: 2,
                false_neg: 5,
                true_neg: 98,
            },
            ..Metrics::default()
        }
    }

    #[test]
    fn nothing_measured_skips_every_gate() {
        let results = evaluate(&Metrics::default(), None);
        assert_eq!(results.len(), Gate::ALL.len());
        assert!(results.iter().all(|r| r.verdict == Verdict::Skipped));
        assert!(all_passed(&results));
        // Gate order is the report order.
        assert_eq!(
            results.iter().map(|r| r.gate).collect::<Vec<_>>(),
            Gate::ALL.to_vec()
        );
    }

    #[test]
    fn absolute_gates_need_no_baseline() {
        let results = evaluate(&measured(), None);
        assert_eq!(
            verdicts(&results),
            vec![
                (Gate::JsonValidFirstTry, Verdict::Skipped),
                (Gate::FaithfulPrecision, Verdict::Pass),
                (Gate::FaithfulRecall, Verdict::Pass),
                (Gate::AttributionAccuracy, Verdict::Skipped),
                (Gate::NoGuessedAuthors, Verdict::Pass),
                (Gate::Ndcg5, Verdict::Skipped),
            ]
        );
    }

    #[test]
    fn an_identical_run_passes_everything() {
        let m = measured();
        let results = evaluate(&m, Some(&m));
        assert!(results.iter().all(|r| r.verdict == Verdict::Pass), "{results:#?}");
        assert!(all_passed(&results));
    }

    #[test]
    fn json_valid_drop_limit_is_two_points() {
        let prev = measured();
        let mut cur = measured();
        cur.json_valid_first_try = Ratio { hits: 93, total: 100 };
        let r = evaluate(&cur, Some(&prev));
        assert_eq!(verdict_of(&r, Gate::JsonValidFirstTry), Verdict::Pass);
        assert!(r[0].detail.contains("-2.0 points"), "{}", r[0].detail);
        cur.json_valid_first_try = Ratio { hits: 92, total: 100 };
        let r = evaluate(&cur, Some(&prev));
        assert_eq!(verdict_of(&r, Gate::JsonValidFirstTry), Verdict::Fail);
        assert_eq!(r[0].detail, "95.0% -> 92.0% (-3.0 points, limit 2.0)");
        assert!(!all_passed(&r));
        // An improvement passes.
        cur.json_valid_first_try = Ratio { hits: 100, total: 100 };
        assert_eq!(
            verdict_of(&evaluate(&cur, Some(&prev)), Gate::JsonValidFirstTry),
            Verdict::Pass
        );
    }

    #[test]
    fn faithfulness_thresholds_are_inclusive() {
        let mut m = Metrics::default();
        m.faithful = Confusion {
            true_pos: 19,
            false_pos: 1,
            false_neg: 0,
            true_neg: 10,
        };
        assert_eq!(verdict_of(&evaluate(&m, None), Gate::FaithfulPrecision), Verdict::Pass);
        m.faithful.false_pos = 2;
        assert_eq!(verdict_of(&evaluate(&m, None), Gate::FaithfulPrecision), Verdict::Fail);
        m.faithful = Confusion {
            true_pos: 9,
            false_pos: 0,
            false_neg: 1,
            true_neg: 10,
        };
        assert_eq!(verdict_of(&evaluate(&m, None), Gate::FaithfulRecall), Verdict::Pass);
        m.faithful.false_neg = 2;
        assert_eq!(verdict_of(&evaluate(&m, None), Gate::FaithfulRecall), Verdict::Fail);
    }

    #[test]
    fn a_gate_that_never_fires_fails_on_recall_not_precision() {
        let mut m = Metrics::default();
        m.faithful = Confusion {
            true_pos: 0,
            false_pos: 0,
            false_neg: 10,
            true_neg: 10,
        };
        let r = evaluate(&m, None);
        assert_eq!(verdict_of(&r, Gate::FaithfulPrecision), Verdict::Pass);
        assert_eq!(verdict_of(&r, Gate::FaithfulRecall), Verdict::Fail);
        // No positive labels at all: recall is undefined.
        m.faithful = Confusion {
            true_neg: 5,
            ..Confusion::default()
        };
        assert_eq!(verdict_of(&evaluate(&m, None), Gate::FaithfulRecall), Verdict::Skipped);
    }

    #[test]
    fn attribution_accuracy_may_not_drop_at_all() {
        let prev = measured();
        let mut cur = measured();
        cur.attribution_accuracy = Ratio { hits: 17, total: 20 };
        let r = evaluate(&cur, Some(&prev));
        assert_eq!(verdict_of(&r, Gate::AttributionAccuracy), Verdict::Fail);
        assert!(r[3].detail.contains("(dropped)"), "{}", r[3].detail);
        // Provenance dropping fails too.
        let mut cur = measured();
        cur.provenance_accuracy = Ratio { hits: 6, total: 8 };
        assert_eq!(
            verdict_of(&evaluate(&cur, Some(&prev)), Gate::AttributionAccuracy),
            Verdict::Fail
        );
        // An offline run (no provenance) is compared on the displayed author only.
        let mut cur = measured();
        cur.provenance_accuracy = Ratio::default();
        let r = evaluate(&cur, Some(&prev));
        assert_eq!(verdict_of(&r, Gate::AttributionAccuracy), Verdict::Pass);
        assert!(!r[3].detail.contains("provenance"), "{}", r[3].detail);
    }

    #[test]
    fn any_guessed_author_fails() {
        let mut m = measured();
        m.guessed_authors = 1;
        let r = evaluate(&m, None);
        assert_eq!(verdict_of(&r, Gate::NoGuessedAuthors), Verdict::Fail);
        assert!(!all_passed(&r));
    }

    #[test]
    fn ndcg_drop_limit() {
        let prev = measured();
        let mut cur = measured();
        cur.ndcg_at_5 = Some(0.57);
        assert_eq!(verdict_of(&evaluate(&cur, Some(&prev)), Gate::Ndcg5), Verdict::Pass);
        cur.ndcg_at_5 = Some(0.565);
        let r = evaluate(&cur, Some(&prev));
        assert_eq!(verdict_of(&r, Gate::Ndcg5), Verdict::Fail);
        assert_eq!(r[5].detail, "0.600 -> 0.565 (-0.035, limit 0.03)");
        // The baseline did not measure it: skipped.
        let mut prev = measured();
        prev.ndcg_at_5 = None;
        assert_eq!(verdict_of(&evaluate(&cur, Some(&prev)), Gate::Ndcg5), Verdict::Skipped);
    }

    #[test]
    fn labels() {
        for g in Gate::ALL {
            assert!(!g.label().is_empty());
        }
        assert_eq!(Verdict::Fail.label(), "FAIL");
    }
}
