//! How much of an original its rewrite changes (§8.5).

use similar::{Algorithm, DiffTag, capture_diff_slices};

use crate::norm::fold_words;

/// Share of words changed between `original` and `rewrite`, 0.0 to 1.0.
///
/// The words are compared folded (case, diacritics and typographic quotes do not count) and punctuation is
/// ignored: `1 - 2 * unchanged / (original words + rewrite words)`. Two texts without words give 0.0.
#[must_use]
pub fn change_ratio(original: &str, rewrite: &str) -> f32 {
    let old = fold_words(original);
    let new = fold_words(rewrite);
    let total = old.len() + new.len();
    if total == 0 {
        return 0.0;
    }
    let same: usize = capture_diff_slices(Algorithm::Myers, &old, &new)
        .iter()
        .filter(|op| op.tag() == DiffTag::Equal)
        .map(|op| op.old_range().len())
        .sum();
    (1.0 - (2 * same) as f32 / total as f32).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn change_ratio_bounds() {
        assert!(change_ratio("same words here", "Same words, here!").abs() < 1e-6);
        assert!((change_ratio("alpha beta", "gamma delta") - 1.0).abs() < 1e-6);
        assert!((change_ratio("a b c d", "a b x y") - 0.5).abs() < 1e-6);
        assert!(change_ratio("", "").abs() < 1e-6);
        assert!((change_ratio("", "new") - 1.0).abs() < 1e-6);
    }
}
