//! Reviewer fuzzing: no public function panics on arbitrary (network-shaped) strings, and scores stay in [0, 1].

mod common;

use cb_rank::{
    Candidate, RankInput, RankWeights, dedupe, dedupe_key, lexical_similarity, mmr, normalize_doi,
    score, title_key,
};
use cb_types::{Resource, ResourceKind, SourceId};
use common::res;
use proptest::prelude::*;

fn arb_text() -> impl Strategy<Value = String> {
    prop_oneof![
        any::<String>(),
        "[ -~]{0,40}",
        "(https?://)?(doi\\.org/|dx\\.doi\\.org/)?(10\\.[0-9.]{0,6}/)?[%a-zA-Z0-9:/ ]{0,20}",
        "(The |A )?[A-Za-zÀ-ÿ ]{0,20}(: [A-Za-z ]{0,10})?( Volume [IVX0-9]{1,4})?",
    ]
}

fn arb_res() -> impl Strategy<Value = Resource> {
    (
        arb_text(),
        prop::collection::vec(arb_text(), 0..3),
        prop::option::of(any::<i32>()),
        prop::option::of(arb_text()),
        arb_text(),
        prop::sample::select(SourceId::ALL.to_vec()),
        any::<u32>(),
    )
        .prop_map(|(t, authors, year, doi, url, s, rank)| {
            let mut r = res(s, ResourceKind::Paper, &t);
            r.authors = authors;
            r.year = year;
            r.doi = doi;
            r.url = url;
            r.hits[0].rank = rank;
            r
        })
}

proptest! {
    #[test]
    fn review_no_panics_on_arbitrary_strings(s in arb_text(), t in arb_text()) {
        let _ = normalize_doi(&s);
        let _ = title_key(&s);
        let l = lexical_similarity(&s, &t);
        prop_assert!((0.0..=1.0).contains(&l));
    }

    #[test]
    fn review_pipeline_never_panics(rs in prop::collection::vec(arb_res(), 0..20), note in arb_text()) {
        for r in &rs {
            let _ = dedupe_key(r);
        }
        let cands: Vec<Candidate> = dedupe(rs);
        let n = cands.len();
        let out = score(
            RankInput { candidates: cands, note_text: &note, note_vec: None, rewrite_vec: None, cand_vecs: None, judgments: None },
            &RankWeights::default(),
        );
        prop_assert_eq!(out.len(), n);
        prop_assert!(out.iter().all(|r| (0.0..=1.0).contains(&r.score)));
        // mmr keeps the whole list (the diversified top 8 first), as `review_mmr_keeps_the_tail` requires.
        let picked = mmr(out, None, 0.7, 8, 3);
        prop_assert_eq!(picked.len(), n);
    }
}
