//! Acceptance: score monotonicity and renormalization (DESIGN §8.7 "Features" and "Score").

mod common;

use cb_rank::{Candidate, RankInput, RankWeights, score};
use cb_types::{Relation, Resource, ResourceKind, SourceId, SuggestionState};
use common::{ResourceExt, approx, res};
use proptest::prelude::*;

const NOTE: &str =
    "Procrastination is a failure of akrasia: weakness of will against temptation and delay.";

fn cand(r: Resource) -> Candidate {
    let ranks = r
        .hits
        .iter()
        .map(|h| (h.source, h.query.clone(), h.rank))
        .collect();
    Candidate { resource: r, ranks }
}

fn input<'a>(candidates: Vec<Candidate>) -> RankInput<'a> {
    RankInput {
        candidates,
        note_text: NOTE,
        note_vec: None,
        rewrite_vec: None,
        cand_vecs: None,
        judgments: None,
    }
}

#[test]
fn missing_semantic_and_llm_are_renormalized_away() {
    let r = res(
        SourceId::OpenAlex,
        ResourceKind::Paper,
        "Akrasia and procrastination",
    )
    .snippet("Weakness of will explains delay.")
    .citations(10)
    .oa("https://oa.example/x.pdf");
    let out = score(input(vec![cand(r)]), &RankWeights::default());
    assert_eq!(out.len(), 1);
    let f = &out[0].features;
    assert_eq!(f.semantic, None);
    assert_eq!(f.llm, None);
    assert!(f.lexical > 0.0);
    assert!(approx(f.rrf, 1.0), "the only candidate holds the maximum");
    assert!(approx(f.authority, 0.6));
    assert!(approx(f.impact, 1.0));
    assert!(approx(f.access, 1.0));
    // lexical takes semantic's weight; llm's weight is renormalized away.
    let expected =
        (0.35 * f.lexical + 0.15 * f.rrf + 0.20 * f.authority + 0.05 * f.impact + 0.05 * f.access)
            / 0.80;
    assert!(
        approx(out[0].score, expected),
        "{} vs {expected}",
        out[0].score
    );
    assert_eq!(out[0].state, SuggestionState::Suggested);
}

#[test]
fn semantic_mixes_original_and_rewrite_and_clamps_negative_cosines() {
    let a = res(SourceId::OpenAlex, ResourceKind::Paper, "A");
    let b = res(SourceId::OpenAlex, ResourceKind::Paper, "B");
    let c = res(SourceId::OpenAlex, ResourceKind::Paper, "C");
    let d = res(SourceId::OpenAlex, ResourceKind::Paper, "D");
    let ids = [a.id, b.id, c.id, d.id];
    let note = [1.0f32, 0.0];
    let rewrite = [0.0f32, 1.0];
    let s = std::f32::consts::FRAC_1_SQRT_2;
    let vecs = vec![
        vec![1.0, 0.0],
        vec![s, s],
        vec![-1.0, 0.0],
        vec![1.0, 0.0, 0.0],
    ];
    let mut inp = input(vec![cand(a), cand(b), cand(c), cand(d)]);
    inp.note_vec = Some(&note);
    inp.rewrite_vec = Some(&rewrite);
    inp.cand_vecs = Some(&vecs);
    let out = score(inp, &RankWeights::default());
    let sem = |id| {
        out.iter()
            .find(|r| r.resource.id == id)
            .and_then(|r| r.features.semantic)
    };
    assert!(approx(sem(ids[0]).unwrap(), 0.7), "0.7 * 1 + 0.3 * 0");
    assert!(approx(sem(ids[1]).unwrap(), s), "0.7 * s + 0.3 * s");
    assert!(
        approx(sem(ids[2]).unwrap(), 0.0),
        "negative cosines clamp to 0"
    );
    assert!(
        approx(sem(ids[3]).unwrap(), 0.7),
        "a vector of another dimension is unusable: the median of the set (0, 0.7, s) stands in"
    );

    // With only the note vector, semantic is cos(original, candidate).
    let a = res(SourceId::OpenAlex, ResourceKind::Paper, "A");
    let vecs = vec![vec![s, s]];
    let mut inp = input(vec![cand(a)]);
    inp.note_vec = Some(&note);
    inp.cand_vecs = Some(&vecs);
    let out = score(inp, &RankWeights::default());
    assert!(approx(out[0].features.semantic.unwrap(), s));
}

#[test]
fn judgments_set_llm_relation_and_why() {
    let rs: Vec<Resource> = (0..4)
        .map(|i| {
            res(
                SourceId::OpenAlex,
                ResourceKind::Paper,
                &format!("Work {i}"),
            )
        })
        .collect();
    let ids: Vec<_> = rs.iter().map(|r| r.id).collect();
    let judgments = vec![
        (0, 3, Relation::Supports, "  Directly on point. ".to_owned()),
        (
            0,
            0,
            Relation::None,
            "ignored: the first judgment of an index wins".to_owned(),
        ),
        (1, 9, Relation::Challenges, String::new()),
        (2, 1, Relation::Context, "Background".to_owned()),
        (42, 3, Relation::Source, "out of range".to_owned()),
    ];
    let mut inp = input(rs.into_iter().map(cand).collect());
    inp.judgments = Some(&judgments);
    let out = score(inp, &RankWeights::default());
    let get = |id| out.iter().find(|r| r.resource.id == id).unwrap();
    let r0 = get(ids[0]);
    assert!(approx(r0.features.llm.unwrap(), 1.0));
    assert_eq!(r0.relation, Some(Relation::Supports));
    assert_eq!(r0.why.as_deref(), Some("Directly on point."));
    let r1 = get(ids[1]);
    assert!(
        approx(r1.features.llm.unwrap(), 1.0),
        "relevance is clamped to 3"
    );
    assert_eq!(r1.relation, Some(Relation::Challenges));
    assert_eq!(r1.why, None);
    assert!(approx(get(ids[2]).features.llm.unwrap(), 1.0 / 3.0));
    let r3 = get(ids[3]);
    assert!(
        approx(r3.features.llm.unwrap(), 1.0 / 3.0),
        "an unjudged candidate gets the neutral prior once annotate judged others"
    );
    assert_eq!(
        (r3.relation, r3.why.as_deref()),
        (None, None),
        "unjudged: no relation"
    );
    for r in &out {
        assert!(
            approx(r.score, plain_mean(&r.features, &RankWeights::default())),
            "the score is the weighted mean of the reported features"
        );
    }
}

/// The weighted mean of the reported features (what `score` must equal once it has filled in set-level values);
/// without `semantic` (no embedder), `lexical` takes its weight.
fn plain_mean(f: &cb_types::ScoreFeatures, w: &RankWeights) -> f32 {
    let lexical_weight = if f.semantic.is_some() {
        w.lexical
    } else {
        w.semantic + w.lexical
    };
    let parts = [
        (w.semantic, f.semantic),
        (lexical_weight, Some(f.lexical)),
        (w.rrf, Some(f.rrf)),
        (w.llm, f.llm),
        (w.authority, Some(f.authority)),
        (w.impact, Some(f.impact)),
        (w.access, Some(f.access)),
    ];
    let (num, den) = parts
        .iter()
        .fold((0.0f32, 0.0f32), |(n, d), (wt, v)| match v {
            Some(v) => (n + wt * v, d + wt),
            None => (n, d),
        });
    num / den
}

#[test]
fn a_judged_candidate_is_not_overtaken_by_the_unjudged_tail() {
    // Two candidates that differ only in rank: `a` leads before annotate. Annotate sees `a` only.
    let a = res(SourceId::OpenAlex, ResourceKind::Paper, "Akrasia").hit("q", 1);
    let b = res(SourceId::OpenAlex, ResourceKind::Paper, "Akrasia").hit("q", 2);
    let (a_id, b_id) = (a.id, b.id);
    for relevance in [1u8, 2, 3] {
        let judgments = vec![(0usize, relevance, Relation::Context, String::new())];
        let mut inp = input(vec![cand(a.clone()), cand(b.clone())]);
        inp.judgments = Some(&judgments);
        let out = score(inp, &RankWeights::default());
        assert_eq!(out[0].resource.id, a_id, "relevance {relevance}");
        assert_eq!(out[1].resource.id, b_id);
    }
    // Judged irrelevant, it may fall below the unjudged tail.
    let judgments = vec![(0usize, 0u8, Relation::None, String::new())];
    let mut inp = input(vec![cand(a), cand(b)]);
    inp.judgments = Some(&judgments);
    let out = score(inp, &RankWeights::default());
    assert_eq!(out[0].resource.id, b_id);
}

#[test]
fn a_candidate_without_a_vector_gets_the_median_semantic() {
    // Three candidates with vectors (cosines 1, 0.6 and 0 against the note) and one whose embedding failed.
    let rs: Vec<Resource> = (0..4)
        .map(|i| {
            res(
                SourceId::OpenAlex,
                ResourceKind::Paper,
                &format!("Akrasia procrastination temptation delay {i}"),
            )
        })
        .collect();
    let ids: Vec<_> = rs.iter().map(|r| r.id).collect();
    let note = [1.0f32, 0.0];
    let vecs = vec![vec![1.0, 0.0], vec![0.6, 0.8], vec![0.0, 1.0], Vec::new()];
    let mut inp = input(rs.into_iter().map(cand).collect());
    inp.note_vec = Some(&note);
    inp.cand_vecs = Some(&vecs);
    let out = score(inp, &RankWeights::default());
    let get = |id| out.iter().find(|r| r.resource.id == id).unwrap();
    assert!(approx(get(ids[1]).features.semantic.unwrap(), 0.6));
    let missing = get(ids[3]);
    assert!(
        approx(missing.features.semantic.unwrap(), 0.6),
        "the median of 1, 0.6 and 0, not the (high) lexical score: {:?}",
        missing.features
    );
    assert!(missing.features.lexical > 0.6, "{:?}", missing.features);
    assert!(approx(
        missing.score,
        plain_mean(&missing.features, &RankWeights::default())
    ));
}

#[test]
fn rrf_and_impact_are_normalized_by_the_set_maximum() {
    let both = res(SourceId::OpenAlex, ResourceKind::Paper, "Both lists")
        .citations(99)
        .hit("q1", 1);
    let mut both_c = cand(both.clone());
    both_c.ranks.push((SourceId::Crossref, "q2".to_owned(), 1));
    let one = res(SourceId::OpenAlex, ResourceKind::Paper, "One list")
        .citations(9)
        .hit("q1", 1);
    let none = res(SourceId::OpenAlex, ResourceKind::Paper, "No citations").hit("q1", 3);
    let out = score(
        input(vec![both_c, cand(one.clone()), cand(none.clone())]),
        &RankWeights::default(),
    );
    let get = |id| out.iter().find(|r| r.resource.id == id).unwrap();
    assert!(approx(get(both.id).features.rrf, 1.0));
    assert!(approx(get(one.id).features.rrf, 0.5));
    assert!(approx(
        get(none.id).features.rrf,
        (1.0 / 63.0) / (2.0 / 61.0)
    ));
    assert!(approx(get(both.id).features.impact, 1.0));
    assert!(approx(
        get(one.id).features.impact,
        10f32.ln() / 100f32.ln()
    ));
    assert!(approx(get(none.id).features.impact, 0.0));
}

#[test]
fn access_and_authority() {
    let sep = res(
        SourceId::Sep,
        ResourceKind::Encyclopedia,
        "Weakness of Will",
    );
    let gut = res(
        SourceId::Gutenberg,
        ResourceKind::PrimaryText,
        "Nicomachean Ethics",
    );
    let closed = res(
        SourceId::OpenLibrary,
        ResourceKind::Book,
        "The Procrastination Equation",
    );
    let oa = res(SourceId::OpenAlex, ResourceKind::Paper, "Akrasia").oa("https://oa.example/a.pdf");
    let wiki = res(SourceId::Wikipedia, ResourceKind::Encyclopedia, "Akrasia");
    let ids = [sep.id, gut.id, closed.id, oa.id, wiki.id];
    let out = score(
        input(vec![
            cand(sep),
            cand(gut),
            cand(closed),
            cand(oa),
            cand(wiki),
        ]),
        &RankWeights::default(),
    );
    let get = |id| out.iter().find(|r| r.resource.id == id).unwrap();
    let expect = [(1.0, 1.0), (0.75, 1.0), (0.75, 0.0), (0.6, 1.0), (0.6, 1.0)];
    for (id, (authority, access)) in ids.into_iter().zip(expect) {
        let f = &get(id).features;
        assert!(approx(f.authority, authority), "{id}: {f:?}");
        assert!(approx(f.access, access), "{id}: {f:?}");
    }
}

#[test]
fn sorted_by_score_and_ties_keep_input_order() {
    let rs: Vec<Resource> = (0..5)
        .map(|i| {
            res(
                SourceId::OpenLibrary,
                ResourceKind::Book,
                &format!("Unrelated title {i}"),
            )
            .hit("q", 1)
        })
        .collect();
    let ids: Vec<_> = rs.iter().map(|r| r.id).collect();
    let mut cands: Vec<Candidate> = rs.into_iter().map(cand).collect();
    // The fourth candidate also appears in a second list, so it ranks first.
    cands[3].ranks.push((SourceId::OpenAlex, "q".to_owned(), 1));
    let out = score(input(cands), &RankWeights::default());
    let got: Vec<_> = out.iter().map(|r| r.resource.id).collect();
    assert_eq!(got, vec![ids[3], ids[0], ids[1], ids[2], ids[4]]);
    assert!(out.windows(2).all(|w| w[0].score >= w[1].score));
}

#[test]
fn empty_input_and_empty_note() {
    assert!(score(input(Vec::new()), &RankWeights::default()).is_empty());
    let mut inp = input(vec![cand(res(
        SourceId::OpenAlex,
        ResourceKind::Paper,
        "Anything",
    ))]);
    inp.note_text = "";
    let out = score(inp, &RankWeights::default());
    assert_eq!(out[0].features.lexical, 0.0);
    assert!((0.0..=1.0).contains(&out[0].score));
}

/// Note words available to candidate snippets, all content words of [`NOTE`].
const NOTE_WORDS: [&str; 6] = [
    "procrastination",
    "akrasia",
    "weakness",
    "temptation",
    "delay",
    "failure",
];

#[derive(Clone, Debug)]
struct Spec {
    source: SourceId,
    rank: u32,
    second_list: bool,
    relevance: Option<u8>,
    angle: f32,
    citations: Option<u32>,
    oa: bool,
    note_words: usize,
}

fn arb_spec() -> impl Strategy<Value = Spec> {
    (
        prop::sample::select(vec![
            SourceId::OpenAlex,
            SourceId::OpenLibrary,
            SourceId::Sep,
            SourceId::Crossref,
        ]),
        1u32..20,
        any::<bool>(),
        prop::option::of(0u8..=3),
        0.0f32..std::f32::consts::PI,
        prop::option::of(0u32..10_000),
        any::<bool>(),
        0usize..=NOTE_WORDS.len(),
    )
        .prop_map(
            |(source, rank, second_list, relevance, angle, citations, oa, note_words)| Spec {
                source,
                rank,
                second_list,
                relevance,
                angle,
                citations,
                oa,
                note_words,
            },
        )
}

/// Applies improvement `kind` to one candidate's spec: a better rank, another list, a higher judgment, a vector
/// closer to the note, more citations, an OA URL, or one more note word in its snippet.
fn improve(s: &mut Spec, kind: usize) {
    match kind {
        0 => s.rank = s.rank.saturating_sub(5).max(1),
        1 => s.second_list = true,
        2 => s.relevance = Some(s.relevance.map_or(3, |r| (r + 1).min(3))),
        3 => s.angle *= 0.5,
        4 => s.citations = Some(s.citations.map_or(1, |c| c * 2 + 1)),
        5 => s.oa = true,
        _ => s.note_words = (s.note_words + 1).min(NOTE_WORDS.len()),
    }
}

struct Built {
    candidates: Vec<Candidate>,
    vecs: Vec<Vec<f32>>,
    judgments: Vec<(usize, u8, Relation, String)>,
}

fn build(specs: &[Spec], ids: &[cb_types::ResourceId]) -> Built {
    let mut candidates = Vec::new();
    let mut vecs = Vec::new();
    let mut judgments = Vec::new();
    for (i, (s, id)) in specs.iter().zip(ids).enumerate() {
        let kind = if s.source == SourceId::Sep {
            ResourceKind::Encyclopedia
        } else {
            ResourceKind::Paper
        };
        let mut snippet: Vec<&str> = vec!["lorem", "ipsum", "dolor"];
        snippet.extend(&NOTE_WORDS[..s.note_words]);
        let mut r = res(s.source, kind, &format!("Title number {i}"))
            .snippet(&snippet.join(" "))
            .hit("q", s.rank);
        r.id = *id;
        r.citations = s.citations;
        if s.oa {
            r = r.oa("https://oa.example/x.pdf");
        }
        let mut c = cand(r);
        if s.second_list {
            c.ranks.push((s.source, "q2".to_owned(), s.rank));
        }
        candidates.push(c);
        vecs.push(vec![s.angle.cos(), s.angle.sin()]);
        if let Some(rel) = s.relevance {
            judgments.push((i, rel, Relation::Context, String::new()));
        }
    }
    Built {
        candidates,
        vecs,
        judgments,
    }
}

fn score_of(b: &Built, with_vectors: bool, id: cb_types::ResourceId, w: &RankWeights) -> f32 {
    let note = [1.0f32, 0.0];
    let out = score(
        RankInput {
            candidates: b.candidates.clone(),
            note_text: NOTE,
            note_vec: with_vectors.then_some(&note[..]),
            rewrite_vec: None,
            cand_vecs: with_vectors.then_some(&b.vecs[..]),
            judgments: Some(&b.judgments),
        },
        w,
    );
    assert!(out.windows(2).all(|p| p[0].score >= p[1].score), "sorted");
    assert!(
        out.iter().all(|r| (0.0..=1.0).contains(&r.score)),
        "in [0, 1]"
    );
    out.iter()
        .find(|r| r.resource.id == id)
        .map(|r| r.score)
        .expect("every candidate is scored")
}

proptest! {
    /// Improving any one of a candidate's own inputs never lowers its score, with or without an embedder, for the
    /// default weights and for arbitrary non-negative ones.
    #[test]
    fn score_is_monotone_in_each_candidates_own_features(
        specs in prop::collection::vec(arb_spec(), 1..6),
        target in 0usize..6,
        kind in 0usize..7,
        with_vectors in any::<bool>(),
        custom in prop::option::of(prop::array::uniform7(0.0f32..=1.0)),
    ) {
        let target = target % specs.len();
        let w = custom.map_or_else(RankWeights::default, |v| RankWeights {
            semantic: v[0], lexical: v[1], rrf: v[2], llm: v[3], authority: v[4], impact: v[5], access: v[6],
        });
        let ids: Vec<_> = specs.iter().map(|_| cb_types::ResourceId::new()).collect();
        let before = build(&specs, &ids);
        let mut better = specs.clone();
        improve(&mut better[target], kind);
        let after = build(&better, &ids);
        let (a, b) = (score_of(&before, with_vectors, ids[target], &w), score_of(&after, with_vectors, ids[target], &w));
        prop_assert!(b + 1e-5 >= a, "{a} -> {b} after improvement {kind} of {:?}", specs[target]);
    }

    /// Annotate judges only the top of the list. After the re-score, a candidate judged relevance 1 or more never
    /// falls below an unjudged candidate that it outscored (or tied) before annotate: the unjudged tail does not
    /// profit from not being seen.
    #[test]
    fn judged_relevant_candidates_keep_their_lead_over_the_unjudged(
        specs in prop::collection::vec(arb_spec(), 2..8),
        with_vectors in any::<bool>(),
        custom in prop::option::of(prop::array::uniform7(0.0f32..=1.0)),
    ) {
        let w = custom.map_or_else(RankWeights::default, |v| RankWeights {
            semantic: v[0], lexical: v[1], rrf: v[2], llm: v[3], authority: v[4], impact: v[5], access: v[6],
        });
        let ids: Vec<_> = specs.iter().map(|_| cb_types::ResourceId::new()).collect();
        let unjudged: Vec<Spec> = specs.iter().map(|s| Spec { relevance: None, ..s.clone() }).collect();
        let before = build(&unjudged, &ids);
        let after = build(&specs, &ids);
        let first: Vec<f32> = ids.iter().map(|&id| score_of(&before, with_vectors, id, &w)).collect();
        let second: Vec<f32> = ids.iter().map(|&id| score_of(&after, with_vectors, id, &w)).collect();
        for (j, sj) in specs.iter().enumerate() {
            if !sj.relevance.is_some_and(|r| r >= 1) {
                continue;
            }
            for (u, su) in specs.iter().enumerate() {
                if su.relevance.is_none() && first[j] >= first[u] {
                    prop_assert!(
                        second[j] + 1e-5 >= second[u],
                        "judged {:?} fell from {} to {}, below unjudged {} -> {}",
                        sj.relevance, first[j], second[j], first[u], second[u]
                    );
                }
            }
        }
    }
}
