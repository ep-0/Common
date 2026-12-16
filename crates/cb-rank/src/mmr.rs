//! Maximal marginal relevance diversification (DESIGN §8.7 "Diversify").

use std::collections::{HashMap, HashSet};

use cb_types::{RankedResource, SourceId};

use crate::dedupe::primary_source;
use crate::features::{cosine, jaccard, title_terms};

/// λ used when the caller passes a non-finite one (§8.7).
const DEFAULT_LAMBDA: f32 = 0.7;

/// Re-orders `ranked` (sorted by score) with MMR (`lambda` = 0.7): the first `k` (8) places are the diversified
/// picks, with at most `per_source_cap` (3) items from one source among them; every other item follows. Nothing is
/// dropped: the result holds every item of `ranked`. Similarity is the cosine of `vecs[i]` (the embedding of
/// `ranked[i]`), or title Jaccard without vectors.
///
/// Details:
/// - Each step picks the item maximizing `lambda * score - (1 - lambda) * max similarity to the items already
///   picked`; ties go to the higher score, then to the earlier item, so the first pick is always the best-scored one
///   (even with `lambda` 0). `lambda` is clamped to [0, 1].
/// - After the picks come the items not picked (beyond the top `k`, or held back by the cap), in score order (ties
///   keep their input order). A caller that wants only the diversified head truncates the result to `k`.
/// - An item's source is its first hit's; OpenAlex semantic search counts as OpenAlex. Items without hits share one
///   bucket. `per_source_cap` 0 means no cap.
/// - When the cap leaves fewer than `k` eligible items, fewer than `k` are picked and the held-back items follow
///   them. `k` 0 picks nothing: the result is the list in score order.
/// - Cosines are clamped to [0, 1]; a pair without two usable vectors of one dimension falls back to title Jaccard.
#[must_use]
pub fn mmr(
    ranked: Vec<RankedResource>,
    vecs: Option<&[Vec<f32>]>,
    lambda: f32,
    k: usize,
    per_source_cap: usize,
) -> Vec<RankedResource> {
    let n = ranked.len();
    let k = k.min(n);
    let lambda = if lambda.is_finite() {
        lambda.clamp(0.0, 1.0)
    } else {
        DEFAULT_LAMBDA
    };
    let relevance: Vec<f32> = ranked
        .iter()
        .map(|r| if r.score.is_finite() { r.score } else { 0.0 })
        .collect();
    let buckets: Vec<Option<SourceId>> = ranked.iter().map(cap_bucket).collect();
    let titles: Vec<HashSet<String>> = ranked
        .iter()
        .map(|r| title_terms(&r.resource.title))
        .collect();
    let similarity = |i: usize, j: usize| -> f32 {
        let vector = vecs
            .and_then(|v| Some((v.get(i)?, v.get(j)?)))
            .and_then(|(a, b)| cosine(a, b));
        match vector {
            Some(c) => c.clamp(0.0, 1.0),
            None => jaccard(&titles[i], &titles[j]),
        }
    };

    let mut taken = vec![false; n];
    let mut max_sim = vec![0.0f32; n];
    let mut per_bucket: HashMap<Option<SourceId>, usize> = HashMap::new();
    let mut picked: Vec<usize> = Vec::with_capacity(k);
    while picked.len() < k {
        let mut best: Option<(usize, f32)> = None;
        for i in 0..n {
            if taken[i] {
                continue;
            }
            if per_source_cap > 0
                && per_bucket.get(&buckets[i]).copied().unwrap_or(0) >= per_source_cap
            {
                continue;
            }
            let value = lambda * relevance[i] - (1.0 - lambda) * max_sim[i];
            let better = best.is_none_or(|(b, b_value)| {
                value > b_value || (value == b_value && relevance[i] > relevance[b])
            });
            if better {
                best = Some((i, value));
            }
        }
        let Some((i, _)) = best else {
            break;
        };
        taken[i] = true;
        *per_bucket.entry(buckets[i]).or_default() += 1;
        picked.push(i);
        for j in 0..n {
            if !taken[j] {
                max_sim[j] = max_sim[j].max(similarity(i, j));
            }
        }
    }

    // The rest of the list, in score order (stable: ties keep their input order).
    let mut rest: Vec<usize> = (0..n).filter(|&i| !taken[i]).collect();
    rest.sort_by(|&a, &b| relevance[b].total_cmp(&relevance[a]));

    let mut slots: Vec<Option<RankedResource>> = ranked.into_iter().map(Some).collect();
    picked
        .into_iter()
        .chain(rest)
        .filter_map(|i| slots.get_mut(i).and_then(Option::take))
        .collect()
}

/// The source an item counts against for the per-source cap.
fn cap_bucket(r: &RankedResource) -> Option<SourceId> {
    primary_source(&r.resource).map(|s| match s {
        SourceId::OpenAlexSemantic => SourceId::OpenAlex,
        other => other,
    })
}
