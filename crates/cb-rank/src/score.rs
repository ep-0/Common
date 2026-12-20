//! Weighted score fusion (DESIGN §8.7 "Score").

use cb_types::{RankedResource, Relation, Resource, ScoreFeatures, SuggestionState};

use crate::Candidate;
use crate::features::{LexQuery, access, cosine, resource_authority};
use crate::rrf;

/// The RRF constant of §8.7.
const RRF_K: f32 = 60.0;
/// Weight of cos(original, candidate) within `semantic`; the rewrite gets the rest.
const SEMANTIC_ORIGINAL: f32 = 0.7;
/// Highest annotate relevance.
const MAX_RELEVANCE: u8 = 3;
/// `llm` of an unjudged candidate when annotate judged others: relevance 1 of 3 ("tangential"), a neutral prior for
/// the tail annotate never saw.
const UNJUDGED_LLM: f32 = 1.0 / 3.0;

/// Feature weights. Missing features (no embedder, no annotate judgments) are renormalized away.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RankWeights {
    pub semantic: f32,
    pub lexical: f32,
    pub rrf: f32,
    pub llm: f32,
    pub authority: f32,
    pub impact: f32,
    pub access: f32,
}

impl Default for RankWeights {
    /// 0.30 semantic, 0.05 lexical, 0.15 rrf, 0.20 llm, 0.20 authority, 0.05 impact, 0.05 access (authority is
    /// weighted up so encyclopedia entries and overviews lead the further reading).
    fn default() -> Self {
        Self {
            semantic: 0.30,
            lexical: 0.05,
            rrf: 0.15,
            llm: 0.20,
            authority: 0.20,
            impact: 0.05,
            access: 0.05,
        }
    }
}

/// Everything [`score`] needs. Vectors are optional: without them `semantic` is missing and `lexical` stands in.
#[derive(Clone, Debug)]
pub struct RankInput<'a> {
    pub candidates: Vec<Candidate>,
    /// The original note text (anchors the lexical feature).
    pub note_text: &'a str,
    /// Embedding of the original note.
    pub note_vec: Option<&'a [f32]>,
    /// Embedding of the analyzer's `semantic_query` rewrite.
    pub rewrite_vec: Option<&'a [f32]>,
    /// `cand_vecs[i]` embeds `candidates[i]` ("title. snippet").
    pub cand_vecs: Option<&'a [Vec<f32>]>,
    /// Annotate judgments: `(candidate index, relevance 0..=3, relation, why)`.
    pub judgments: Option<&'a [(usize, u8, Relation, String)]>,
}

/// Scores every candidate (`semantic` = 0.7 cos(original, candidate) + 0.3 cos(rewrite, candidate); `impact` =
/// log1p(citations) / log1p(max); `access` = 1 for OA, public domain or full text) and returns them sorted by score,
/// descending. Renormalizes weights for missing features.
///
/// Missing is decided for the whole set, never per candidate, so every candidate is scored on the same features and
/// scores stay comparable:
/// - `semantic` is missing when no candidate has a usable vector (no embedder, §8.7): then `lexical` takes its weight
///   for every candidate. When some candidates have one, a candidate without a usable vector (absent, empty, zero, or
///   of another dimension) gets the median `semantic` of the set, a neutral value on the cosine scale, rather than
///   its lexical score.
/// - `llm` is missing when there is no judgment: its weight is renormalized away. When annotate judged some
///   candidates (it sees only the top 8), every unjudged one gets 1/3 (relevance 1 of 3, "tangential").
///   A candidate judged relevance 1 or more therefore never falls below an unjudged candidate it outscored before
///   annotate, while one judged 0 can.
/// - The filled-in values are written to `features`, so the score is always the weighted mean of `features`; judged
///   candidates are the ones with a `relation`.
///
/// Details:
/// - Cosines are clamped to [0, 1]. With only one of the two query vectors, `semantic` is that one cosine.
/// - `rrf` is divided by the maximum in the set; `llm` = relevance / 3 (clamped) for judged candidates.
///   Out-of-range judgment indices are ignored; the first judgment of an index wins.
/// - The score is the weighted mean of the features, so it is in [0, 1] and never decreases when one of the
///   candidate's own features grows. Negative or non-finite weights count as 0.
/// - Ties keep the candidates' order (first appearance). Every result is `Suggested`; `relation` and `why` come from
///   the judgment (an empty `why` is `None`).
#[must_use]
pub fn score(input: RankInput<'_>, w: &RankWeights) -> Vec<RankedResource> {
    let RankInput {
        candidates,
        note_text,
        note_vec,
        rewrite_vec,
        cand_vecs,
        judgments,
    } = input;
    let lex = LexQuery::new(note_text);
    let rrf_raw: Vec<f32> = candidates.iter().map(|c| rrf(&c.ranks, RRF_K)).collect();
    let rrf_max = rrf_raw.iter().copied().fold(0.0f32, f32::max);
    let citations_max = candidates
        .iter()
        .filter_map(|c| c.resource.citations)
        .max()
        .unwrap_or(0);

    let mut judged: Vec<Option<Judgment>> = vec![None; candidates.len()];
    for (idx, relevance, relation, why) in judgments.unwrap_or_default() {
        if let Some(slot) = judged.get_mut(*idx)
            && slot.is_none()
        {
            let why = why.trim();
            *slot = Some(Judgment {
                llm: f32::from((*relevance).min(MAX_RELEVANCE)) / f32::from(MAX_RELEVANCE),
                relation: *relation,
                why: (!why.is_empty()).then(|| why.to_owned()),
            });
        }
    }

    let llm_fill = judged.iter().any(Option::is_some).then_some(UNJUDGED_LLM);
    let semantics: Vec<Option<f32>> = (0..candidates.len())
        .map(|i| {
            cand_vecs
                .and_then(|v| v.get(i))
                .and_then(|cv| semantic_feature(note_vec, rewrite_vec, cv))
        })
        .collect();
    let semantic_fill = median(semantics.iter().flatten().copied().collect());

    let mut out: Vec<RankedResource> = candidates
        .into_iter()
        .zip(judged)
        .zip(semantics)
        .enumerate()
        .map(|(i, ((c, judgment), semantic))| {
            let rrf_raw_i = rrf_raw.get(i).copied().unwrap_or(0.0);
            let features = ScoreFeatures {
                semantic: semantic.or(semantic_fill),
                lexical: lex.score(&candidate_text(&c.resource)),
                rrf: if rrf_max > 0.0 {
                    unit(rrf_raw_i / rrf_max)
                } else {
                    0.0
                },
                llm: judgment.as_ref().map(|j| j.llm).or(llm_fill),
                authority: resource_authority(&c.resource),
                impact: impact(c.resource.citations, citations_max),
                access: access(&c.resource),
            };
            let score = combine(&features, w);
            let (relation, why) = judgment.map_or((None, None), |j| (Some(j.relation), j.why));
            RankedResource {
                links: cb_types::links::resolve_links(&c.resource),
                resource: c.resource,
                score,
                features,
                relation,
                why,
                state: SuggestionState::Suggested,
            }
        })
        .collect();
    out.sort_by(|a, b| b.score.total_cmp(&a.score));
    out
}

#[derive(Clone)]
struct Judgment {
    llm: f32,
    relation: Relation,
    why: Option<String>,
}

/// "title. snippet", the text both the lexical feature and the candidate embedding see.
fn candidate_text(r: &Resource) -> String {
    match r
        .snippet
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(snippet) => format!("{}. {snippet}", r.title.trim()),
        None => r.title.trim().to_owned(),
    }
}

fn semantic_feature(note: Option<&[f32]>, rewrite: Option<&[f32]>, cand: &[f32]) -> Option<f32> {
    let original = note.and_then(|n| cosine(n, cand)).map(unit);
    let rewritten = rewrite.and_then(|r| cosine(r, cand)).map(unit);
    match (original, rewritten) {
        (Some(o), Some(r)) => Some(SEMANTIC_ORIGINAL * o + (1.0 - SEMANTIC_ORIGINAL) * r),
        (Some(o), None) => Some(o),
        (None, Some(r)) => Some(r),
        (None, None) => None,
    }
}

/// The median of finite values (the mean of the two middle ones for an even count); `None` when there are none.
fn median(mut values: Vec<f32>) -> Option<f32> {
    values.retain(|v| v.is_finite());
    values.sort_by(f32::total_cmp);
    let n = values.len();
    match n {
        0 => None,
        _ if n % 2 == 1 => values.get(n / 2).copied(),
        _ => Some((values.get(n / 2 - 1)? + values.get(n / 2)?) / 2.0),
    }
}

/// log1p(citations) / log1p(max in the set), capped at 1; 0 without citations.
fn impact(citations: Option<u32>, max: u32) -> f32 {
    match citations {
        Some(c) if max > 0 => {
            let v = f64::from(c).ln_1p() / f64::from(max.max(c)).ln_1p();
            unit(v as f32)
        }
        _ => 0.0,
    }
}

/// Clamps to [0, 1]; NaN becomes 0.
fn unit(x: f32) -> f32 {
    if x.is_nan() { 0.0 } else { x.clamp(0.0, 1.0) }
}

/// A usable weight: negative and non-finite weights count as 0.
fn weight(x: f32) -> f32 {
    if x.is_finite() && x > 0.0 { x } else { 0.0 }
}

/// The weighted mean of the present features (missing ones renormalized away; `lexical` takes `semantic`'s weight
/// when `semantic` is missing). 0 when no present feature has weight.
fn combine(f: &ScoreFeatures, w: &RankWeights) -> f32 {
    let mut num = 0.0f32;
    let mut den = 0.0f32;
    let mut add = |wt: f32, v: f32| {
        let wt = weight(wt);
        num += wt * unit(v);
        den += wt;
    };
    match f.semantic {
        Some(s) => {
            add(w.semantic, s);
            add(w.lexical, f.lexical);
        }
        None => add(weight(w.semantic) + weight(w.lexical), f.lexical),
    }
    add(w.rrf, f.rrf);
    if let Some(l) = f.llm {
        add(w.llm, l);
    }
    add(w.authority, f.authority);
    add(w.impact, f.impact);
    add(w.access, f.access);
    if den > 0.0 { unit(num / den) } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn default_weights_sum_to_one() {
        let w = RankWeights::default();
        let sum = w.semantic + w.lexical + w.rrf + w.llm + w.authority + w.impact + w.access;
        assert!((sum - 1.0).abs() < 1e-6, "{sum}");
    }

    fn feats(v: [f32; 7], semantic: bool, llm: bool) -> ScoreFeatures {
        ScoreFeatures {
            semantic: semantic.then_some(v[0]),
            lexical: v[1],
            rrf: v[2],
            llm: llm.then_some(v[3]),
            authority: v[4],
            impact: v[5],
            access: v[6],
        }
    }

    fn set(f: &mut ScoreFeatures, i: usize, x: f32) {
        match i {
            0 => f.semantic = f.semantic.map(|_| x),
            1 => f.lexical = x,
            2 => f.rrf = x,
            3 => f.llm = f.llm.map(|_| x),
            4 => f.authority = x,
            5 => f.impact = x,
            _ => f.access = x,
        }
    }

    fn get(f: &ScoreFeatures, i: usize) -> Option<f32> {
        match i {
            0 => f.semantic,
            1 => Some(f.lexical),
            2 => Some(f.rrf),
            3 => f.llm,
            4 => Some(f.authority),
            5 => Some(f.impact),
            _ => Some(f.access),
        }
    }

    fn weights(v: [f32; 7]) -> RankWeights {
        RankWeights {
            semantic: v[0],
            lexical: v[1],
            rrf: v[2],
            llm: v[3],
            authority: v[4],
            impact: v[5],
            access: v[6],
        }
    }

    #[test]
    fn all_features_present_is_the_plain_weighted_sum() {
        let f = feats([0.9, 0.5, 1.0, 2.0 / 3.0, 0.8, 0.25, 1.0], true, true);
        let expected = 0.30 * 0.9
            + 0.05 * 0.5
            + 0.15 * 1.0
            + 0.20 * (2.0 / 3.0)
            + 0.20 * 0.8
            + 0.05 * 0.25
            + 0.05;
        let got = combine(&f, &RankWeights::default());
        assert!((got - expected).abs() < 1e-6, "{got} vs {expected}");
    }

    #[test]
    fn missing_semantic_gives_its_weight_to_lexical_and_missing_llm_is_renormalized() {
        let f = feats([0.0, 0.5, 1.0, 0.0, 0.8, 0.25, 1.0], false, false);
        let expected = (0.35 * 0.5 + 0.15 * 1.0 + 0.20 * 0.8 + 0.05 * 0.25 + 0.05 * 1.0) / 0.80;
        let got = combine(&f, &RankWeights::default());
        assert!((got - expected).abs() < 1e-6, "{got} vs {expected}");
    }

    #[test]
    fn degenerate_weights_and_values() {
        let zero = weights([0.0; 7]);
        assert_eq!(combine(&feats([1.0; 7], true, true), &zero), 0.0);
        let bad = weights([f32::NAN, -1.0, f32::INFINITY, 0.0, 1.0, 0.0, 0.0]);
        let got = combine(
            &feats([1.0, 1.0, 1.0, 1.0, 0.5, 1.0, 1.0], true, true),
            &bad,
        );
        assert!((got - 0.5).abs() < 1e-6, "{got}");
        let nan = feats([f32::NAN, 2.0, -1.0, 0.5, 0.5, 0.5, 0.5], true, true);
        let got = combine(&nan, &RankWeights::default());
        assert!((0.0..=1.0).contains(&got), "{got}");
    }

    #[test]
    fn medians() {
        assert_eq!(median(Vec::new()), None);
        assert_eq!(median(vec![f32::NAN]), None);
        assert_eq!(median(vec![0.4]), Some(0.4));
        assert_eq!(median(vec![0.9, 0.1, 0.5]), Some(0.5));
        assert_eq!(median(vec![0.8, 0.2, 0.6, 0.4]), Some(0.5));
        assert_eq!(median(vec![0.3, f32::INFINITY, 0.7]), Some(0.5));
    }

    #[test]
    fn impact_is_log_scaled_against_the_maximum() {
        assert_eq!(impact(None, 100), 0.0);
        assert_eq!(impact(Some(0), 0), 0.0);
        assert!((impact(Some(100), 100) - 1.0).abs() < 1e-6);
        let half = impact(Some(9), 99);
        assert!((half - (10f32.ln() / 100f32.ln())).abs() < 1e-6, "{half}");
        // A value above the stated maximum is capped at 1.
        assert!((impact(Some(1_000), 10) - 1.0).abs() < 1e-6);
    }

    proptest! {
        /// Raising any single present feature never lowers the score, whatever the (non-negative) weights.
        #[test]
        fn combine_is_monotone_in_every_feature(
            v in prop::array::uniform7(0.0f32..=1.0),
            wv in prop::array::uniform7(0.0f32..=1.0),
            semantic in any::<bool>(),
            llm in any::<bool>(),
            i in 0usize..7,
            bump in 0.0f32..=1.0,
        ) {
            let w = weights(wv);
            let base = feats(v, semantic, llm);
            let Some(old) = get(&base, i) else { return Ok(()); };
            let mut better = base.clone();
            set(&mut better, i, (old + bump).min(1.0));
            let (a, b) = (combine(&base, &w), combine(&better, &w));
            prop_assert!(b + 1e-6 >= a, "{a} -> {b} (feature {i})");
            prop_assert!((0.0..=1.0).contains(&a) && (0.0..=1.0).contains(&b));
        }

        /// A candidate that is at least as good in every feature scores at least as high.
        #[test]
        fn dominance_orders_scores(
            lo in prop::array::uniform7(0.0f32..=1.0),
            delta in prop::array::uniform7(0.0f32..=1.0),
            wv in prop::array::uniform7(0.0f32..=1.0),
            semantic in any::<bool>(),
            llm in any::<bool>(),
        ) {
            let w = weights(wv);
            let hi: [f32; 7] = std::array::from_fn(|k| (lo[k] + delta[k]).min(1.0));
            let (a, b) = (combine(&feats(lo, semantic, llm), &w), combine(&feats(hi, semantic, llm), &w));
            prop_assert!(b + 1e-6 >= a, "{a} vs {b}");
        }
    }
}
