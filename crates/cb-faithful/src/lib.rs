//! The faithfulness gate for model rewrites (protected terms, negations, hedges, length bounds, retention, novelty),
//! `align_verbatim` and the unified and word diffs (DESIGN §4.9, §8.5).
//!
//! Every check is deterministic and runs in microseconds; the verifier model (cb-enrich) runs on top of it when
//! [`is_borderline`] says so, and its answer is folded in with [`merge_verifier`]. No I/O.

mod align;
mod diff;
mod gate;
mod lexicon;
mod norm;
mod numbers;
mod terms;

pub use crate::align::{align_verbatim, fuzzy_contains};
pub use crate::diff::{DiffSpan, change_ratio, unified_diff, word_diff};
pub use crate::gate::{FaithOptions, check, is_borderline, merge_verifier, status_of};
pub use crate::lexicon::{Lexicon, hedges, lexicon, negations};
pub use crate::terms::protected_terms;
