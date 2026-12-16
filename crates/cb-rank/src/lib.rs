//! Merging, deduplication, scoring and MMR diversification of scholarly resources (DESIGN §4.11, §8.7).
//!
//! Pure functions, no I/O. Modules: `dedupe` (keys and the exact + fuzzy merge), `features` (lexical, authority, RRF),
//! `score` (weighted fusion with renormalization for missing features), `mmr` (diversification with a per-source cap).
//! Everything public is re-exported at the crate root.

mod dedupe;
mod features;
mod mmr;
mod score;

pub use dedupe::{Candidate, dedupe, dedupe_key, normalize_doi, title_key};
pub use features::{authority_prior, lexical_similarity, rrf};
pub use mmr::mmr;
pub use score::{RankInput, RankWeights, score};
