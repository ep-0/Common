//! The token estimator (DESIGN §4.7, §8.9).

use std::collections::HashMap;

use arc_swap::ArcSwap;

/// Weight of a new observation in the per-model moving average.
const ALPHA: f32 = 0.2;
/// Observations are clamped to this range of characters per token, so one odd reply (a prompt of emoji, an empty
/// template) cannot wreck the estimate.
const MIN_CHARS_PER_TOKEN: f32 = 1.0;
const MAX_CHARS_PER_TOKEN: f32 = 8.0;

/// Per-model EMA of characters per token, seeded at 3.2, updated only from cache-miss calls
/// (`prompt_eval_cached_count` == 0 or absent), so cached prefixes do not skew it. Lock-free reads.
#[derive(Debug, Default)]
pub struct TokenEstimator {
    /// Model name -> characters per token.
    chars_per_token: ArcSwap<HashMap<String, f32>>,
}

impl TokenEstimator {
    /// The ratio used for a model with no observation yet.
    pub const SEED_CHARS_PER_TOKEN: f32 = 3.2;

    /// Estimated tokens of `text` for `model`.
    #[must_use]
    pub fn estimate(&self, model: &str, text: &str) -> u32 {
        self.estimate_chars(model, text.chars().count())
    }

    /// Estimated tokens of a text of `chars` characters for `model`.
    #[must_use]
    pub fn estimate_chars(&self, model: &str, chars: usize) -> u32 {
        let ratio = self.ratio(model);
        let tokens = (chars as f64 / f64::from(ratio)).ceil();
        if tokens >= f64::from(u32::MAX) {
            u32::MAX
        } else {
            tokens as u32
        }
    }

    /// The current characters-per-token ratio of `model`.
    pub(crate) fn ratio(&self, model: &str) -> f32 {
        self.chars_per_token
            .load()
            .get(model)
            .copied()
            .unwrap_or(Self::SEED_CHARS_PER_TOKEN)
    }

    /// Feeds one call's counters; ignored unless `cached_tokens` is 0 (a cache-miss call).
    pub fn observe(
        &self,
        model: &str,
        prompt_chars: usize,
        prompt_tokens: u32,
        cached_tokens: u32,
    ) {
        if cached_tokens != 0 || prompt_tokens == 0 || prompt_chars == 0 {
            return;
        }
        let sample = (prompt_chars as f32 / prompt_tokens as f32)
            .clamp(MIN_CHARS_PER_TOKEN, MAX_CHARS_PER_TOKEN);
        self.chars_per_token.rcu(|map| {
            let mut next = HashMap::clone(map);
            let prev = next
                .get(model)
                .copied()
                .unwrap_or(Self::SEED_CHARS_PER_TOKEN);
            next.insert(model.to_owned(), prev + ALPHA * (sample - prev));
            next
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unseen_models_use_the_seed() {
        let e = TokenEstimator::default();
        assert_eq!(e.estimate("m", ""), 0);
        // 32 characters at 3.2 characters per token.
        assert_eq!(e.estimate("m", &"a".repeat(32)), 10);
        assert_eq!(e.estimate("m", &"a".repeat(33)), 11);
        // Characters, not bytes.
        assert_eq!(e.estimate("m", &"é".repeat(32)), 10);
    }

    #[test]
    fn cache_misses_move_the_average_and_cache_hits_are_ignored() {
        let e = TokenEstimator::default();
        // A cache hit (the cached prefix would make the ratio look huge) changes nothing.
        e.observe("m", 4000, 100, 900);
        assert!((e.ratio("m") - TokenEstimator::SEED_CHARS_PER_TOKEN).abs() < f32::EPSILON);
        // A cache miss at 4 characters per token moves the EMA by ALPHA toward 4.
        e.observe("m", 4000, 1000, 0);
        let expected = 3.2 + ALPHA * (4.0 - 3.2);
        assert!((e.ratio("m") - expected).abs() < 1e-4, "{}", e.ratio("m"));
        // Other models are unaffected.
        assert!((e.ratio("other") - 3.2).abs() < f32::EPSILON);
        // Repeated misses converge.
        for _ in 0..100 {
            e.observe("m", 4000, 1000, 0);
        }
        assert!((e.ratio("m") - 4.0).abs() < 1e-3);
        // ~4 characters per token (the EMA approaches 4 from below, so 398 rather than 400 characters).
        assert_eq!(e.estimate("m", &"x".repeat(398)), 100);
    }

    #[test]
    fn degenerate_observations_are_ignored_or_clamped() {
        let e = TokenEstimator::default();
        e.observe("m", 0, 10, 0);
        e.observe("m", 10, 0, 0);
        assert!((e.ratio("m") - 3.2).abs() < f32::EPSILON);
        // 1000 characters per token is clamped to 8.
        e.observe("m", 100_000, 100, 0);
        assert!((e.ratio("m") - (3.2 + ALPHA * (8.0 - 3.2))).abs() < 1e-4);
    }
}
