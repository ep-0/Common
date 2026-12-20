//! Merging, deduplication, scoring and MMR diversification of scholarly resources (DESIGN §4.11, §8.7).
//!
//! Pure functions, no I/O. Modules: `dedupe` (keys and the exact + fuzzy merge), `features` (lexical, authority, RRF),
//! `published` (leaves out what people uploaded themselves), `score` (weighted fusion with renormalization for missing features), `mmr` (diversification with a per-source cap),
//! `topic` (drops hits that are not about the note's subject).
//! Everything public is re-exported at the crate root.

mod dedupe;
mod features;
mod mmr;
mod published;
mod score;
mod topic;

pub use dedupe::{Candidate, dedupe, dedupe_key, normalize_doi, title_key};
pub use features::{authority_prior, lexical_similarity, rrf};
pub use mmr::mmr;
pub use published::published;
pub use score::{RankInput, RankWeights, score};
pub use topic::{Fit, Topics};
