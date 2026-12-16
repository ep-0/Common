//! The gate itself: thresholds, `check`, the borderline rule, the verifier merge and the resulting status (§8.5).

use std::collections::HashSet;

use cb_types::{
    FaithMetrics, FaithReport, RefineStyle, RefinementStatus, VerifierVerdict, Violation,
};

use crate::diff::change_ratio;
use crate::lexicon::{hedges, is_supported, negations, prefix_negations};
use crate::norm::fold;
use crate::terms::{TextView, term_present, url_spans};

/// Thresholds of the deterministic checks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FaithOptions {
    /// Least share of the original's content words the rewrite must keep (0.5).
    pub min_retention: f32,
    /// Largest share of the rewrite's content words that may be new (0.5; 0.6 for Expand).
    pub max_novelty: f32,
    /// Least embedding cosine between original and rewrite, when the embedder is available (0.80).
    pub min_cosine: f32,
    /// Within this fraction of a threshold (0.10 = 10%) a metric is borderline and the verifier runs.
    pub borderline_margin: f32,
}

impl Default for FaithOptions {
    /// The §4.9 defaults: retention 0.5, novelty 0.5, cosine 0.80, borderline margin 0.10.
    fn default() -> Self {
        Self {
            min_retention: 0.5,
            max_novelty: 0.5,
            min_cosine: 0.80,
            borderline_margin: 0.10,
        }
    }
}

impl FaithOptions {
    /// The defaults for a style: `max_novelty` is 0.6 for Expand and 0.5 otherwise.
    #[must_use]
    pub fn for_style(style: RefineStyle) -> Self {
        match style {
            RefineStyle::Expand => Self {
                max_novelty: 0.6,
                ..Self::default()
            },
            RefineStyle::Minimal
            | RefineStyle::Clarify
            | RefineStyle::Concise
            | RefineStyle::Formal
            | RefineStyle::Aphorism => Self::default(),
        }
    }
}

/// Runs every deterministic check of §8.5 on `rewrite` against `original`:
/// missing protected term, changed negation count (after contraction expansion, and counting a negative prefix
/// against the other text: "agree" -> "disagree" is a change, "not likely" -> "unlikely" is not), hedges dropped to
/// zero and a lost question are hard fails; the length ratio outside `style.ratio_bounds`, low retention, high novelty and low cosine
/// (only when `cosine` is given) are soft violations. Languages without a lexicon get punctuation-only checks.
///
/// - Protected terms are matched folded and word by word (see [`crate::protected_terms`]): "Kant's" keeps "Kant",
///   "1000" keeps "1,000", "3" keeps "three".
/// - Negations and hedges use the lexicon of `lang` (en, de, fr, es, it, pt, nl); for any other language they are
///   not checked, and only the question mark, the protected terms and the metrics are.
/// - A question is a `?` (or `？`, `¿`) outside URLs.
/// - The word ratio is rewrite words / original words (unicode word bounds).
/// - Retention is the share of the original's distinct content words (`cb_text::tokens::content_words`, folded)
///   found in the rewrite; novelty the share of the rewrite's distinct content words not in the original.
/// - An empty rewrite of a non-empty original is a hard fail, reported as `LengthRatio` with ratio 0.
///
/// `passed` is true when there is no violation at all; `verifier` is `None` until [`merge_verifier`].
#[must_use]
pub fn check(
    original: &str,
    rewrite: &str,
    protected: &[String],
    style: RefineStyle,
    lang: &str,
    opts: &FaithOptions,
    cosine: Option<f32>,
) -> FaithReport {
    let mut violations = Vec::new();

    let view = TextView::new(rewrite, lang);
    for term in protected {
        if !term_present(term, &view) {
            violations.push(Violation::MissingProtected { term: term.clone() });
        }
    }

    if is_supported(lang) {
        let (prefixed_before, prefixed_after) = prefix_negations(original, rewrite, lang);
        let before = negations(original, lang).saturating_add(prefixed_before);
        let after = negations(rewrite, lang).saturating_add(prefixed_after);
        if before != after {
            violations.push(Violation::NegationChanged { before, after });
        }
        let had = hedges(original, lang);
        if !had.is_empty() && hedges(rewrite, lang).is_empty() {
            let mut seen = HashSet::new();
            let hedges = had.into_iter().filter(|h| seen.insert(h.clone())).collect();
            violations.push(Violation::HedgeRemoved { hedges });
        }
    }

    if has_question(original) && !has_question(rewrite) {
        violations.push(Violation::QuestionLost);
    }

    let original_words = cb_text::tokens::words(original).len();
    let rewrite_words = cb_text::tokens::words(rewrite).len();
    let word_ratio = match (original_words, rewrite_words) {
        (0, 0) => 1.0,
        (0, r) => r as f32,
        (o, r) => r as f32 / o as f32,
    };
    let bounds = style.ratio_bounds(original_words);
    if word_ratio < bounds.0 || word_ratio > bounds.1 {
        violations.push(Violation::LengthRatio {
            ratio: word_ratio,
            bounds,
        });
    }

    let original_content = content_set(original, lang);
    let rewrite_content = content_set(rewrite, lang);
    let retention = if original_content.is_empty() {
        1.0
    } else {
        share(
            original_content.intersection(&rewrite_content).count(),
            original_content.len(),
        )
    };
    let novelty = if rewrite_content.is_empty() {
        0.0
    } else {
        share(
            rewrite_content.difference(&original_content).count(),
            rewrite_content.len(),
        )
    };
    if retention < opts.min_retention {
        violations.push(Violation::LowRetention {
            retained: retention,
        });
    }
    if novelty > opts.max_novelty {
        violations.push(Violation::HighNovelty { novel: novelty });
    }

    let cosine = cosine.filter(|c| c.is_finite());
    if let Some(c) = cosine
        && c < opts.min_cosine
    {
        violations.push(Violation::LowSimilarity { cosine: c });
    }

    let hard_fail = violations.iter().any(is_hard);
    FaithReport {
        passed: violations.is_empty(),
        hard_fail,
        violations,
        metrics: FaithMetrics {
            word_ratio,
            retention,
            novelty,
            change_ratio: change_ratio(original, rewrite),
            cosine,
        },
        verifier: None,
    }
}

/// Hard violations: a missing protected term, a changed negation count, all hedges removed, a lost question, and an
/// empty rewrite (`LengthRatio` with ratio 0). Everything else (verifier items included) only flags.
fn is_hard(v: &Violation) -> bool {
    match v {
        Violation::MissingProtected { .. }
        | Violation::NegationChanged { .. }
        | Violation::HedgeRemoved { .. }
        | Violation::QuestionLost => true,
        Violation::LengthRatio { ratio, .. } => *ratio <= 0.0,
        Violation::LowRetention { .. }
        | Violation::HighNovelty { .. }
        | Violation::LowSimilarity { .. }
        | Violation::Dropped { .. }
        | Violation::Added { .. }
        | Violation::CertaintyChanged => false,
    }
}

fn share(part: usize, whole: usize) -> f32 {
    (part as f32 / whole as f32).clamp(0.0, 1.0)
}

/// Distinct folded content words.
fn content_set(text: &str, lang: &str) -> HashSet<String> {
    cb_text::tokens::content_words(text, lang)
        .iter()
        .map(|w| fold(w))
        .filter(|w| !w.is_empty())
        .collect()
}

/// A question mark outside URLs.
fn has_question(text: &str) -> bool {
    let urls = url_spans(text);
    text.char_indices().any(|(i, c)| {
        matches!(c, '?' | '\u{FF1F}' | '\u{00BF}') && !urls.iter().any(|r| r.contains(&i))
    })
}

/// True when no hard fail but some metric is within `borderline_margin` of its threshold, or any soft violation exists.
///
/// "Within" is relative to the threshold: with the defaults, retention below 0.55, novelty above 0.45, or a cosine
/// below 0.88. (The report does not carry the style's length bounds, so the word ratio is borderline only when it is
/// out of bounds, which is a soft violation.)
#[must_use]
pub fn is_borderline(r: &FaithReport, opts: &FaithOptions) -> bool {
    if r.hard_fail || r.violations.iter().any(is_hard) {
        return false;
    }
    if !r.violations.is_empty() {
        return true;
    }
    let m = opts.borderline_margin.max(0.0);
    let x = &r.metrics;
    x.retention < opts.min_retention * (1.0 + m)
        || x.novelty > opts.max_novelty * (1.0 - m)
        || x.cosine.is_some_and(|c| c < opts.min_cosine * (1.0 + m))
}

/// Folds the verifier's answer into `report`: `dropped` and `added` items and a certainty change become violations,
/// and `verdict` is recorded in `report.verifier`.
///
/// The verifier's items are soft (they flag); the verdict "changed" makes the report a hard fail. Items are
/// trimmed, and empty or repeated ones dropped. Merging again replaces the previous verifier answer.
/// `passed` ends up true only with no violation at all and the verdict "same".
pub fn merge_verifier(
    report: &mut FaithReport,
    dropped: Vec<String>,
    added: Vec<String>,
    certainty_changed: bool,
    verdict: VerifierVerdict,
) {
    report.violations.retain(|v| {
        !matches!(
            v,
            Violation::Dropped { .. } | Violation::Added { .. } | Violation::CertaintyChanged
        )
    });
    let dropped = clean_items(dropped);
    if !dropped.is_empty() {
        report
            .violations
            .push(Violation::Dropped { items: dropped });
    }
    let added = clean_items(added);
    if !added.is_empty() {
        report.violations.push(Violation::Added { items: added });
    }
    if certainty_changed {
        report.violations.push(Violation::CertaintyChanged);
    }
    report.verifier = Some(verdict);
    report.hard_fail = report.violations.iter().any(is_hard) || verdict == VerifierVerdict::Changed;
    report.passed =
        !report.hard_fail && report.violations.is_empty() && verdict == VerifierVerdict::Same;
}

fn clean_items(items: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    items
        .into_iter()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty() && seen.insert(s.to_lowercase()))
        .collect()
}

/// Hard fail -> Rejected; soft violations or verdict "minor" -> Flagged; else Ok.
///
/// The verdict "changed" also rejects, even on a report whose `hard_fail` was not updated by [`merge_verifier`].
#[must_use]
pub fn status_of(report: &FaithReport) -> RefinementStatus {
    if report.hard_fail
        || report.violations.iter().any(is_hard)
        || report.verifier == Some(VerifierVerdict::Changed)
    {
        RefinementStatus::Rejected
    } else if !report.violations.is_empty() || report.verifier == Some(VerifierVerdict::Minor) {
        RefinementStatus::Flagged
    } else {
        RefinementStatus::Ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_design() {
        let o = FaithOptions::default();
        assert_eq!(
            (
                o.min_retention,
                o.max_novelty,
                o.min_cosine,
                o.borderline_margin
            ),
            (0.5, 0.5, 0.80, 0.10)
        );
    }

    fn gate(original: &str, rewrite: &str, style: RefineStyle, lang: &str) -> FaithReport {
        let protected = crate::protected_terms(original, &[], lang);
        check(
            original,
            rewrite,
            &protected,
            style,
            lang,
            &FaithOptions::for_style(style),
            None,
        )
    }

    fn kinds(r: &FaithReport) -> Vec<&'static str> {
        r.violations
            .iter()
            .map(|v| match v {
                Violation::MissingProtected { .. } => "missing",
                Violation::NegationChanged { .. } => "negation",
                Violation::HedgeRemoved { .. } => "hedge",
                Violation::QuestionLost => "question",
                Violation::LengthRatio { .. } => "length",
                Violation::LowRetention { .. } => "retention",
                Violation::HighNovelty { .. } => "novelty",
                Violation::LowSimilarity { .. } => "cosine",
                Violation::Dropped { .. } => "dropped",
                Violation::Added { .. } => "added",
                Violation::CertaintyChanged => "certainty",
            })
            .collect()
    }

    #[test]
    fn a_faithful_rewrite_passes() {
        let r = gate(
            "I suspect Montaigne wrote 107 essays because he couldn't stop asking questions.",
            "I suspect Montaigne wrote 107 essays because he could not stop asking questions.",
            RefineStyle::Clarify,
            "en",
        );
        assert!(r.passed && !r.hard_fail, "{:?}", r.violations);
        assert_eq!(status_of(&r), RefinementStatus::Ok);
        assert_eq!(r.verifier, None);
        assert!((r.metrics.retention - 1.0).abs() < 1e-6);
        assert!(r.metrics.novelty.abs() < 1e-6);
        assert!(r.metrics.change_ratio > 0.0 && r.metrics.change_ratio < 0.2);
        assert_eq!(r.metrics.cosine, None);
    }

    #[test]
    fn contraction_only_changes_never_trip_the_negation_check() {
        let pairs = [
            ("I don't agree.", "I do not agree."),
            (
                "It isn't fair and it won't last.",
                "It is not fair, and it will not last.",
            ),
            ("We can't know.", "We cannot know."),
            ("I do not know why.", "I don't know why."),
            ("dont stop", "Don't stop."),
            ("She shouldn’t wait.", "She should not wait."),
        ];
        for (a, b) in pairs {
            let r = gate(a, b, RefineStyle::Minimal, "en");
            assert!(
                !kinds(&r).contains(&"negation"),
                "{a} / {b}: {:?}",
                r.violations
            );
            assert!(!r.hard_fail, "{a} / {b}: {:?}", r.violations);
        }
        let r = gate(
            "Ce n'est pas vrai.",
            "C'est pas vrai.",
            RefineStyle::Minimal,
            "fr",
        );
        assert!(!r.hard_fail, "{:?}", r.violations);
        let r = gate(
            "Das geht's nicht.",
            "Das geht es nicht.",
            RefineStyle::Minimal,
            "de",
        );
        assert!(!r.hard_fail, "{:?}", r.violations);
    }

    #[test]
    fn hard_fails() {
        let r = gate(
            "I don't trust it.",
            "I trust it.",
            RefineStyle::Clarify,
            "en",
        );
        assert_eq!(kinds(&r), vec!["negation"]);
        assert!(r.hard_fail && !r.passed);
        assert_eq!(
            r.violations[0],
            Violation::NegationChanged {
                before: 1,
                after: 0
            }
        );
        assert_eq!(status_of(&r), RefinementStatus::Rejected);

        // The hedges are content words too, so retention drops as well (soft).
        let r = gate(
            "Maybe I should rest, perhaps.",
            "I should rest.",
            RefineStyle::Clarify,
            "en",
        );
        assert_eq!(
            r.violations[0],
            Violation::HedgeRemoved {
                hedges: vec!["maybe".into(), "perhaps".into()]
            }
        );
        assert!(r.hard_fail);

        let r = gate("Is it fear?", "It is fear.", RefineStyle::Clarify, "en");
        assert_eq!(kinds(&r), vec!["question"]);

        let r = gate(
            "I slept 9 hours, said Ana.",
            "I slept a lot, said Ana.",
            RefineStyle::Clarify,
            "en",
        );
        assert_eq!(
            r.violations[0],
            Violation::MissingProtected { term: "9".into() }
        );
        assert!(r.hard_fail);
    }

    #[test]
    fn sentence_initial_capitals_are_not_names() {
        let r = gate(
            "Discipline beats motivation. Motivation fades.",
            "Discipline beats motivation, which fades.",
            RefineStyle::Clarify,
            "en",
        );
        assert!(!r.hard_fail, "{:?}", r.violations);
        // Capitalized elsewhere, so the sentence-initial word is a name.
        let r = gate(
            "Hume was right. Even Hume doubted it.",
            "He was right, though he doubted it.",
            RefineStyle::Clarify,
            "en",
        );
        assert_eq!(
            r.violations[0],
            Violation::MissingProtected {
                term: "Hume".into()
            }
        );
    }

    #[test]
    fn languages_without_a_lexicon_get_punctuation_only_checks() {
        // "non" is a Latin negation, but Latin has no lexicon: the gate does not count it.
        let r = gate(
            "Non scholae sed vitae discimus.",
            "Scholae et vitae discimus.",
            RefineStyle::Clarify,
            "la",
        );
        assert!(!r.hard_fail, "{:?}", r.violations);
        let r = gate(
            "Quid est veritas?",
            "Veritas est.",
            RefineStyle::Clarify,
            "la",
        );
        assert_eq!(kinds(&r), vec!["question"]);
        let r = gate(
            "Natus anno 1564.",
            "Natus anno 1565.",
            RefineStyle::Clarify,
            "el",
        );
        assert_eq!(
            r.violations[0],
            Violation::MissingProtected {
                term: "1564".into()
            }
        );
        // A question mark inside a URL is not a question.
        let r = gate(
            "Notes at https://example.org/?q=stoa today",
            "Notes at https://example.org/?q=stoa for today",
            RefineStyle::Clarify,
            "en",
        );
        assert!(!kinds(&r).contains(&"question"));
        let r = gate(
            "¿Por qué leo?",
            "¿Por qué leo yo?",
            RefineStyle::Clarify,
            "es",
        );
        assert!(!r.hard_fail, "{:?}", r.violations);
    }

    #[test]
    fn length_bounds_per_style() {
        let ten = "one two three four five six seven eight nine ten";
        let words = |n: usize| ten.split(' ').cycle().take(n).collect::<Vec<_>>().join(" ");
        let length_flagged = |original: &str, m: usize, style: RefineStyle| {
            let r = check(
                original,
                &words(m),
                &[],
                style,
                "en",
                &FaithOptions::for_style(style),
                None,
            );
            assert!(
                !r.violations.iter().any(is_hard),
                "length is soft: {style:?} -> {m}"
            );
            r.violations
                .iter()
                .any(|v| matches!(v, Violation::LengthRatio { .. }))
        };
        for style in RefineStyle::ALL {
            for n in [3usize, 7, 10, 40] {
                let original = words(n);
                let (lo, hi) = style.ratio_bounds(n);
                let inside: Vec<usize> = (1..=4 * n)
                    .filter(|&m| {
                        let r = m as f32 / n as f32;
                        r >= lo && r <= hi
                    })
                    .collect();
                let (Some(&first), Some(&last)) = (inside.first(), inside.last()) else {
                    panic!("{style:?} at {n} words admits no length");
                };
                assert!(
                    !length_flagged(&original, first, style),
                    "{style:?} {n} -> {first}"
                );
                assert!(
                    !length_flagged(&original, last, style),
                    "{style:?} {n} -> {last}"
                );
                assert!(
                    length_flagged(&original, last + 1, style),
                    "{style:?} {n} -> {}",
                    last + 1
                );
                if first > 1 {
                    assert!(
                        length_flagged(&original, first - 1, style),
                        "{style:?} {n} -> {}",
                        first - 1
                    );
                }
            }
        }
        // Aphorism: at most 25 words, whatever the original.
        let long = words(100);
        let r = check(
            &long,
            &words(26),
            &[],
            RefineStyle::Aphorism,
            "en",
            &FaithOptions::default(),
            None,
        );
        assert!(
            matches!(r.violations[0], Violation::LengthRatio { bounds: (_, hi), .. } if (hi - 0.25).abs() < 1e-6)
        );
        let r = check(
            &long,
            &words(25),
            &[],
            RefineStyle::Aphorism,
            "en",
            &FaithOptions::default(),
            None,
        );
        assert!(
            !r.violations
                .iter()
                .any(|v| matches!(v, Violation::LengthRatio { .. }))
        );
    }

    #[test]
    fn empty_texts() {
        let r = gate("Habits compound.", "", RefineStyle::Clarify, "en");
        assert!(r.hard_fail, "an empty rewrite is a hard fail");
        assert!(matches!(r.violations[0], Violation::LengthRatio { ratio, .. } if ratio == 0.0));
        let r = gate("", "", RefineStyle::Clarify, "en");
        assert!(r.passed, "{:?}", r.violations);
        for m in [
            r.metrics.word_ratio,
            r.metrics.retention,
            r.metrics.novelty,
            r.metrics.change_ratio,
        ] {
            assert!(m.is_finite());
        }
        let r = gate("", "Something new.", RefineStyle::Clarify, "en");
        assert!(r.metrics.word_ratio.is_finite() && !r.hard_fail);
    }

    #[test]
    fn retention_novelty_and_cosine_are_soft() {
        let opts = FaithOptions::default();
        let r = check(
            "Slow reading builds deep memory.",
            "Careful study creates lasting recall.",
            &[],
            RefineStyle::Clarify,
            "en",
            &opts,
            Some(0.7),
        );
        assert_eq!(kinds(&r), vec!["retention", "novelty", "cosine"]);
        assert!(!r.hard_fail && !r.passed);
        assert_eq!(status_of(&r), RefinementStatus::Flagged);
        assert!(is_borderline(&r, &opts));
        assert_eq!(r.metrics.cosine, Some(0.7));
        // A non-finite cosine is ignored.
        let r = check(
            "Same words.",
            "Same words.",
            &[],
            RefineStyle::Minimal,
            "en",
            &opts,
            Some(f32::NAN),
        );
        assert_eq!(r.metrics.cosine, None);
        assert!(r.passed);
    }

    #[test]
    fn borderline_rule() {
        let opts = FaithOptions::default();
        let clean = |retention: f32, novelty: f32, cosine: Option<f32>| FaithReport {
            passed: true,
            hard_fail: false,
            violations: Vec::new(),
            metrics: FaithMetrics {
                word_ratio: 1.0,
                retention,
                novelty,
                change_ratio: 0.1,
                cosine,
            },
            verifier: None,
        };
        assert!(!is_borderline(&clean(0.9, 0.1, Some(0.95)), &opts));
        assert!(!is_borderline(&clean(0.9, 0.1, None), &opts));
        assert!(is_borderline(&clean(0.54, 0.1, None), &opts));
        assert!(!is_borderline(&clean(0.56, 0.1, None), &opts));
        assert!(is_borderline(&clean(0.9, 0.46, None), &opts));
        assert!(!is_borderline(&clean(0.9, 0.44, None), &opts));
        assert!(is_borderline(&clean(0.9, 0.1, Some(0.87)), &opts));
        assert!(!is_borderline(&clean(0.9, 0.1, Some(0.89)), &opts));
        // Expand allows 0.6 novelty: 0.5 is within 10% of it.
        assert!(is_borderline(
            &clean(0.9, 0.55, None),
            &FaithOptions::for_style(RefineStyle::Expand)
        ));
        // Hard fails are not borderline: they are retried, not verified.
        let mut hard = clean(0.9, 0.1, None);
        hard.violations.push(Violation::QuestionLost);
        hard.hard_fail = true;
        assert!(!is_borderline(&hard, &opts));
        // Any soft violation is borderline.
        let mut soft = clean(0.9, 0.1, None);
        soft.violations.push(Violation::LengthRatio {
            ratio: 2.0,
            bounds: (0.6, 1.6),
        });
        assert!(is_borderline(&soft, &opts));
    }

    #[test]
    fn verifier_merge_and_status() {
        let opts = FaithOptions::default();
        let base = check(
            "I like slow mornings.",
            "I like slow mornings.",
            &[],
            RefineStyle::Minimal,
            "en",
            &opts,
            None,
        );
        assert_eq!(status_of(&base), RefinementStatus::Ok);

        let mut r = base.clone();
        merge_verifier(&mut r, vec![], vec![], false, VerifierVerdict::Same);
        assert!(r.passed && !r.hard_fail);
        assert_eq!(r.verifier, Some(VerifierVerdict::Same));
        assert_eq!(status_of(&r), RefinementStatus::Ok);

        let mut r = base.clone();
        merge_verifier(
            &mut r,
            vec![" the caveat ".into(), "".into(), "The caveat".into()],
            vec!["a reason".into()],
            true,
            VerifierVerdict::Minor,
        );
        assert_eq!(
            r.violations,
            vec![
                Violation::Dropped {
                    items: vec!["the caveat".into()]
                },
                Violation::Added {
                    items: vec!["a reason".into()]
                },
                Violation::CertaintyChanged,
            ]
        );
        assert!(!r.hard_fail && !r.passed);
        assert_eq!(status_of(&r), RefinementStatus::Flagged);

        // Merging again replaces the previous answer.
        merge_verifier(&mut r, vec![], vec![], false, VerifierVerdict::Changed);
        assert!(r.violations.is_empty());
        assert!(r.hard_fail && !r.passed);
        assert_eq!(status_of(&r), RefinementStatus::Rejected);

        // Verdict "minor" alone flags; deterministic hard fails stay hard whatever the verifier says.
        let mut r = base.clone();
        merge_verifier(&mut r, vec![], vec![], false, VerifierVerdict::Minor);
        assert_eq!(status_of(&r), RefinementStatus::Flagged);
        let mut r = check(
            "Is it?",
            "It is.",
            &[],
            RefineStyle::Minimal,
            "en",
            &opts,
            None,
        );
        merge_verifier(&mut r, vec![], vec![], false, VerifierVerdict::Same);
        assert!(r.hard_fail);
        assert_eq!(status_of(&r), RefinementStatus::Rejected);

        // A "changed" verdict rejects even when `hard_fail` was not updated.
        let mut r = base;
        r.verifier = Some(VerifierVerdict::Changed);
        assert_eq!(status_of(&r), RefinementStatus::Rejected);
    }

    #[test]
    fn reports_serialize_with_finite_numbers() {
        let r = gate("", "word", RefineStyle::Clarify, "en");
        let json = serde_json::to_value(&r).expect("serializes");
        assert!(json["metrics"]["word_ratio"].is_number());
    }

    #[test]
    fn expand_allows_more_novelty() {
        for style in RefineStyle::ALL {
            let expected = if style == RefineStyle::Expand {
                0.6
            } else {
                0.5
            };
            assert_eq!(FaithOptions::for_style(style).max_novelty, expected);
        }
    }
}
