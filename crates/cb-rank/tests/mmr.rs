//! Acceptance: MMR per-source cap of 3 within the top 8, and diversification (DESIGN §8.7 "Diversify").

mod common;

use std::collections::{HashMap, HashSet};

use cb_rank::mmr;
use cb_types::{RankedResource, SourceId};
use common::ranked;
use proptest::prelude::*;

const LAMBDA: f32 = 0.7;
const TOP: usize = 8;
const CAP: usize = 3;

/// Counts per cap bucket (OpenAlex semantic search counts as OpenAlex).
fn per_source(out: &[RankedResource]) -> HashMap<Option<SourceId>, usize> {
    let mut m = HashMap::new();
    for r in out {
        let s = r.resource.hits.first().map(|h| match h.source {
            SourceId::OpenAlexSemantic => SourceId::OpenAlex,
            s => s,
        });
        *m.entry(s).or_default() += 1;
    }
    m
}

fn titles(out: &[RankedResource]) -> Vec<&str> {
    out.iter().map(|r| r.resource.title.as_str()).collect()
}

#[test]
fn per_source_cap_three_in_top_eight() {
    let topics = [
        "akrasia",
        "procrastination",
        "temptation",
        "willpower",
        "habit",
        "delay",
        "virtue",
        "self-control",
        "impulse",
        "regret",
    ];
    let mut list: Vec<RankedResource> = topics
        .iter()
        .enumerate()
        .map(|(i, t)| {
            ranked(
                SourceId::OpenAlex,
                &format!("Studies of {t}"),
                0.95 - 0.01 * i as f32,
            )
        })
        .collect();
    list.push(ranked(
        SourceId::OpenAlexSemantic,
        "Semantic neighbours of delay",
        0.84,
    ));
    list.push(ranked(SourceId::Sep, "Weakness of Will", 0.5));
    list.push(ranked(SourceId::Iep, "Akrasia in Greek Philosophy", 0.45));
    list.push(ranked(SourceId::Wikipedia, "Procrastination", 0.4));
    list.push(ranked(
        SourceId::OpenLibrary,
        "The Procrastination Equation",
        0.35,
    ));
    list.push(ranked(
        SourceId::OpenLibrary,
        "Solving the Procrastination Puzzle",
        0.3,
    ));
    list.push(ranked(SourceId::OpenLibrary, "Still Procrastinating", 0.25));
    list.push(ranked(
        SourceId::OpenLibrary,
        "Procrastination: Why You Do It",
        0.2,
    ));

    // Scores alone (lambda 1): the cap is the only thing that reorders, so the top 8 is exact. Eleven OpenAlex
    // items (semantic search included) outscore everything else, yet only three make it.
    let n = list.len();
    let out = mmr(list.clone(), None, 1.0, TOP, CAP);
    assert_eq!(
        titles(&out[..TOP]),
        [
            "Studies of akrasia",
            "Studies of procrastination",
            "Studies of temptation",
            "Weakness of Will",
            "Akrasia in Greek Philosophy",
            "Procrastination",
            "The Procrastination Equation",
            "Solving the Procrastination Puzzle",
        ]
    );
    // Nothing is dropped: the held-back and lower items follow the top 8 in score order.
    assert_eq!(out.len(), n);
    assert_eq!(
        titles(&out[TOP..]),
        [
            "Studies of willpower",
            "Studies of habit",
            "Studies of delay",
            "Studies of virtue",
            "Studies of self-control",
            "Studies of impulse",
            "Studies of regret",
            "Semantic neighbours of delay",
            "Still Procrastinating",
            "Procrastination: Why You Do It",
        ]
    );
    let counts = per_source(&out[..TOP]);
    assert_eq!(
        counts.get(&Some(SourceId::OpenAlex)),
        Some(&3),
        "{counts:?}"
    );
    assert_eq!(
        counts.get(&Some(SourceId::OpenLibrary)),
        Some(&2),
        "{counts:?}"
    );

    // The design's lambda 0.7 (title Jaccard without vectors): diversity reorders within the cap, never past it.
    let out = mmr(list, None, LAMBDA, TOP, CAP);
    assert_eq!(out.len(), n, "{:?}", titles(&out));
    assert_eq!(
        out[0].resource.title, "Studies of akrasia",
        "the best-scored item comes first"
    );
    let counts = per_source(&out[..TOP]);
    assert_eq!(
        counts.get(&Some(SourceId::OpenAlex)),
        Some(&3),
        "{counts:?}"
    );
    assert!(counts.values().all(|&c| c <= CAP), "{counts:?}");
    for s in [SourceId::Sep, SourceId::Iep] {
        assert_eq!(counts.get(&Some(s)), Some(&1), "{s:?}: {counts:?}");
    }
}

#[test]
fn held_back_items_follow_the_picks_when_the_cap_runs_out() {
    let mut list: Vec<RankedResource> = (0..6)
        .map(|i| {
            ranked(
                SourceId::OpenAlex,
                &format!("Paper {i}"),
                0.9 - 0.1 * i as f32,
            )
        })
        .collect();
    list.push(ranked(SourceId::Sep, "Weakness of Will", 0.1));
    // Only four items are eligible for the top 8 (three OpenAlex, one SEP); the other OpenAlex items follow.
    let out = mmr(list.clone(), None, 1.0, TOP, CAP);
    assert_eq!(
        titles(&out),
        [
            "Paper 0",
            "Paper 1",
            "Paper 2",
            "Weakness of Will",
            "Paper 3",
            "Paper 4",
            "Paper 5"
        ]
    );
    // A cap of 0 means no cap: plain score order.
    assert_eq!(
        titles(&mmr(list, None, 1.0, TOP, 0)),
        [
            "Paper 0",
            "Paper 1",
            "Paper 2",
            "Paper 3",
            "Paper 4",
            "Paper 5",
            "Weakness of Will"
        ]
    );
}

#[test]
fn k_bounds_the_diversified_head_and_nothing_is_dropped() {
    let list: Vec<RankedResource> = (0..5)
        .map(|i| ranked(SourceId::ALL[i], &format!("Item {i}"), 0.5 - 0.1 * i as f32))
        .collect();
    let all = titles(&list).join("|");
    // k 0 picks nothing: the list in score order.
    assert_eq!(
        titles(&mmr(list.clone(), None, LAMBDA, 0, CAP)).join("|"),
        all
    );
    assert!(mmr(Vec::new(), None, LAMBDA, TOP, CAP).is_empty());
    assert_eq!(mmr(list.clone(), None, LAMBDA, 2, CAP).len(), 5);
    assert_eq!(mmr(list, None, LAMBDA, 100, CAP).len(), 5);
    // The tail is in score order even when the input is not.
    let shuffled = vec![
        ranked(SourceId::Sep, "Low", 0.1),
        ranked(SourceId::Iep, "High", 0.9),
        ranked(SourceId::Wikipedia, "Middle", 0.5),
    ];
    assert_eq!(
        titles(&mmr(shuffled, None, LAMBDA, 0, CAP)),
        ["High", "Middle", "Low"]
    );
}

#[test]
fn vectors_demote_near_duplicates() {
    let list = vec![
        ranked(SourceId::OpenAlex, "A", 0.90),
        ranked(SourceId::Crossref, "B", 0.89),
        ranked(SourceId::Sep, "C", 0.70),
    ];
    let vecs = vec![vec![1.0, 0.0], vec![0.999, 0.01], vec![0.0, 1.0]];
    let out = mmr(list.clone(), Some(&vecs), LAMBDA, TOP, CAP);
    assert_eq!(titles(&out), ["A", "C", "B"]);
    // With lambda 1 only the score counts.
    let out = mmr(list.clone(), Some(&vecs), 1.0, TOP, CAP);
    assert_eq!(titles(&out), ["A", "B", "C"]);
    // A non-finite lambda falls back to 0.7.
    let out = mmr(list, Some(&vecs), f32::NAN, TOP, CAP);
    assert_eq!(titles(&out), ["A", "C", "B"]);
}

#[test]
fn ties_go_to_the_higher_score() {
    // With lambda 0 every first-step value is 0: the best-scored item must still lead, even out of order.
    let list = vec![
        ranked(SourceId::OpenAlex, "Low", 0.2),
        ranked(SourceId::Sep, "High", 0.9),
        ranked(SourceId::Iep, "Middle", 0.5),
    ];
    let out = mmr(list, None, 0.0, TOP, CAP);
    assert_eq!(titles(&out), ["High", "Middle", "Low"]);
}

#[test]
fn title_jaccard_without_vectors() {
    let list = vec![
        ranked(SourceId::OpenAlex, "Stoic Ethics and Virtue", 0.90),
        ranked(SourceId::Crossref, "Stoic ethics and virtue", 0.89),
        ranked(SourceId::Sep, "Procrastination research", 0.70),
    ];
    let out = mmr(list, None, LAMBDA, TOP, CAP);
    assert_eq!(
        titles(&out),
        [
            "Stoic Ethics and Virtue",
            "Procrastination research",
            "Stoic ethics and virtue"
        ]
    );
}

#[test]
fn unusable_vectors_fall_back_to_title_jaccard() {
    let list = vec![
        ranked(SourceId::OpenAlex, "Stoic Ethics and Virtue", 0.90),
        ranked(SourceId::Crossref, "Stoic ethics and virtue", 0.89),
        ranked(SourceId::Sep, "Procrastination research", 0.70),
    ];
    // Wrong dimension for the first item, and one vector missing: those pairs use title Jaccard.
    let vecs = vec![vec![1.0, 0.0, 0.0], vec![0.0, 1.0]];
    let out = mmr(list, Some(&vecs), LAMBDA, TOP, CAP);
    assert_eq!(
        titles(&out),
        [
            "Stoic Ethics and Virtue",
            "Procrastination research",
            "Stoic ethics and virtue"
        ]
    );
}

fn arb_list() -> impl Strategy<Value = Vec<(SourceId, f32, u8)>> {
    prop::collection::vec(
        (
            prop::sample::select(vec![
                SourceId::OpenAlex,
                SourceId::OpenAlexSemantic,
                SourceId::Sep,
                SourceId::Wikipedia,
                SourceId::OpenLibrary,
            ]),
            0.0f32..=1.0,
            0u8..4,
        ),
        0..30,
    )
}

proptest! {
    /// No source exceeds the cap within the diversified head, which is as long as the cap allows (up to k); every
    /// input item comes out exactly once; the best-scored item leads; the tail is in score order.
    #[test]
    fn cap_and_length_invariants(
        items in arb_list(),
        k in 0usize..12,
        cap in 1usize..5,
        lambda in 0.0f32..=1.0,
        with_vectors in any::<bool>(),
    ) {
        let list: Vec<RankedResource> = items
            .iter()
            .enumerate()
            .map(|(i, (s, score, topic))| ranked(*s, &format!("topic{topic} item{i}"), *score))
            .collect();
        let vecs: Vec<Vec<f32>> = items
            .iter()
            .map(|(_, _, topic)| { let a = f32::from(*topic); vec![a.cos(), a.sin()] })
            .collect();
        let out = mmr(list.clone(), with_vectors.then_some(&vecs[..]), lambda, k, cap);

        let available = per_source(&list);
        let feasible: usize = available.values().map(|&c| c.min(cap)).sum();
        let head = k.min(feasible);
        prop_assert_eq!(out.len(), list.len());
        prop_assert!(per_source(&out[..head]).values().all(|&c| c <= cap));
        let ids: HashSet<_> = out.iter().map(|r| r.resource.id).collect();
        let input_ids: HashSet<_> = list.iter().map(|r| r.resource.id).collect();
        prop_assert_eq!(ids.len(), out.len());
        prop_assert_eq!(ids, input_ids);
        if let Some(first) = out.first() {
            let best = list.iter().map(|r| r.score).fold(f32::MIN, f32::max);
            prop_assert!(first.score >= best, "{} < {best}", first.score);
        }
        prop_assert!(out[head..].windows(2).all(|w| w[0].score >= w[1].score), "tail in score order");
    }
}
