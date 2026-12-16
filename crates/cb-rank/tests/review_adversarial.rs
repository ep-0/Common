//! Adversarial review tests (reviewer-owned). Each test asserts the behaviour the design calls for; a failure is a
//! finding, not a broken fixture.

mod common;

use cb_rank::{Candidate, RankInput, RankWeights, dedupe, dedupe_key, mmr, score};
use cb_types::{Relation, Resource, ResourceKind, SourceId};
use common::{ResourceExt, ranked, res};

use ResourceKind::{Book, Encyclopedia, Paper};
use SourceId::{OpenAlex, OpenLibrary, Sep, Wikipedia};

/// Volume numbers after the subtitle colon keep DOI-less volumes apart in the fuzzy pass, but the exact pass (and the
/// UNIQUE `resources.dedupe_key`) ignores them: "Capital: Volume I" and "Capital: Volume II" collapse into one.
#[test]
fn review_volumes_after_colon_without_doi_stay_apart() {
    let v1 = res(OpenLibrary, Book, "Capital: Volume I")
        .authors(&["Karl Marx"])
        .year(1992)
        .native("OL1W");
    let v2 = res(OpenLibrary, Book, "Capital: Volume II")
        .authors(&["Karl Marx"])
        .year(1992)
        .native("OL2W");
    assert_ne!(
        dedupe_key(&v1),
        dedupe_key(&v2),
        "two volumes share one store row key"
    );
    let out = dedupe(vec![v1, v2]);
    assert_eq!(out.len(), 2, "volumes merged: {out:#?}");
}

/// The fuzzy pass must not depend on input (= source arrival) order, and must not chain two records whose years are
/// two apart into one candidate.
#[test]
fn review_fuzzy_pass_is_order_independent() {
    let e = |y: i32| {
        res(OpenAlex, Book, "The Procrastination Equation")
            .authors(&["Piers Steel"])
            .year(y)
            .native(&format!("W{y}"))
    };
    let (a, b, c) = (e(2010), e(2011), e(2012));
    let abc = dedupe(vec![a.clone(), b.clone(), c.clone()]).len();
    let acb = dedupe(vec![a, c, b]).len();
    assert_eq!(abc, acb, "candidate count depends on arrival order");
}

/// The pairwise guard "generic titles with different DOIs never merge" is bypassed through a DOI-less bridge record.
#[test]
fn review_generic_doi_guard_not_bypassed_by_chaining() {
    let ch = |doi: Option<&str>, n: &str| {
        let r = res(SourceId::Crossref, Paper, "Introduction")
            .authors(&["Robert Kane"])
            .year(2011)
            .native(n);
        match doi {
            Some(d) => r.doi(d),
            None => r,
        }
    };
    let a = ch(Some("10.1093/oxfordhb/9780195399691.003.0001"), "a");
    let bridge = ch(None, "b");
    let c = ch(Some("10.1093/oxfordhb/9780195399691.003.0002"), "c");
    let out = dedupe(vec![a, bridge, c]);
    let doi_count = out
        .iter()
        .filter(|c| c.resource.hits.iter().any(|h| h.native_id == "a"))
        .flat_map(|c| c.resource.hits.iter())
        .filter(|h| h.native_id == "c")
        .count();
    assert_eq!(doi_count, 0, "two distinct-DOI chapters merged: {out:#?}");
}

/// Wikipedia titles may contain '/': the slug must be the whole title path, not its last segment.
#[test]
fn review_wikipedia_slug_with_slash() {
    let either_or =
        res(Wikipedia, Encyclopedia, "Either/Or").url("https://en.wikipedia.org/wiki/Either/Or");
    let or = res(Wikipedia, Encyclopedia, "Or").url("https://en.wikipedia.org/wiki/Or");
    assert_ne!(dedupe_key(&either_or), dedupe_key(&or));
    assert_eq!(dedupe(vec![either_or, or]).len(), 2);
}

/// After annotate re-scores the top 8, a candidate the model judged relevant (2 of 3) should not drop below an
/// unjudged candidate that it outscored before annotate. Per-candidate renormalization of `llm` lets it.
#[test]
fn review_judged_relevant_candidate_not_overtaken_by_unjudged() {
    const NOTE: &str = "Weakness of will and procrastination.";
    let a = res(Sep, Encyclopedia, "Weakness of Will and Procrastination").hit("q", 1);
    let b = res(Sep, Encyclopedia, "Weakness of Will and Procrastination").hit("q", 2);
    let (a_id, b_id) = (a.id, b.id);
    let cand = |r: Resource| {
        let ranks = r
            .hits
            .iter()
            .map(|h| (h.source, h.query.clone(), h.rank))
            .collect();
        Candidate { resource: r, ranks }
    };
    let cands = vec![cand(a), cand(b)];
    let first = score(
        RankInput {
            candidates: cands.clone(),
            note_text: NOTE,
            note_vec: None,
            rewrite_vec: None,
            cand_vecs: None,
            judgments: None,
        },
        &RankWeights::default(),
    );
    assert_eq!(first[0].resource.id, a_id, "a leads before annotate");
    // Annotate judged only `a` (it was in the top 8; `b` stands for the unjudged tail).
    let judgments = vec![(0usize, 2u8, Relation::Supports, "relevant".to_owned())];
    let second = score(
        RankInput {
            candidates: cands,
            note_text: NOTE,
            note_vec: None,
            rewrite_vec: None,
            cand_vecs: None,
            judgments: Some(&judgments),
        },
        &RankWeights::default(),
    );
    let pos = |id| second.iter().position(|r| r.resource.id == id);
    assert!(
        pos(a_id) < pos(b_id),
        "judged-relevant a ({}) fell below unjudged b ({})",
        second[pos(a_id).unwrap()].score,
        second[pos(b_id).unwrap()].score
    );
}

/// §8.7 caps sources "within the top 8"; nothing says the rest of the list is dropped. With k = 8 every candidate
/// beyond the top 8 (and every capped one) is lost unless the caller cloned the list first.
#[test]
fn review_mmr_keeps_the_tail() {
    let list: Vec<_> = (0..12)
        .map(|i| ranked(OpenAlex, &format!("Paper {i}"), 0.9 - 0.01 * i as f32))
        .chain([ranked(Sep, "Weakness of Will", 0.3)])
        .collect();
    let n = list.len();
    let out = mmr(list, None, 0.7, 8, 3);
    assert_eq!(out.len(), n, "mmr returned {} of {n} candidates", out.len());
}

/// Two different works by one author in one year with distinct DOIs, whose titles differ only after the colon, are
/// fuzzily merged (the key is cut at the colon, so Jaro-Winkler sees identical strings).
#[test]
fn review_distinct_dois_differing_only_in_subtitle_stay_apart() {
    let a = res(SourceId::Crossref, Paper, "Moral Luck: A Defense")
        .authors(&["Jane Doe"])
        .year(2015)
        .doi("10.1111/phpr.11111")
        .native("10.1111/phpr.11111");
    let b = res(
        SourceId::Crossref,
        Paper,
        "Moral Luck: Replies to My Critics",
    )
    .authors(&["Doe, Jane"])
    .year(2015)
    .doi("10.1111/phpr.22222")
    .native("10.1111/phpr.22222");
    assert_eq!(dedupe(vec![a, b]).len(), 2);
}
