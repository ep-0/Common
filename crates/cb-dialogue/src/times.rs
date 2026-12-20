//! How long answers take on this PC: what the last few took, and how fast each model writes. Until there are enough, a
//! guess from the number of tokens fills in.

use std::collections::BTreeMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Where this stands in the store's small facts.
pub(crate) const KEY: &str = "ai.times";
/// What keeping what a dialogue worked out is called there. A reply goes by the key of its depth.
pub(crate) const KEEP: &str = "keep";
/// How many times of a kind are remembered.
const KEPT: usize = 7;
/// With this many the guess is not needed any more.
const ENOUGH: usize = 3;
/// A reply shorter than this says nothing about the speed.
const MIN_TOKENS: u32 = 20;
/// How much the last reply changes the speed that is remembered.
const NEWS: f32 = 0.3;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Times {
    /// Milliseconds of work, newest last, by what was done and the model: `think_first|qwen3.5:9b`.
    took: BTreeMap<String, Vec<u32>>,
    /// Tokens a second, by model.
    speed: BTreeMap<String, f32>,
}

impl Times {
    /// What was stored; nothing, if that is damaged.
    pub(crate) fn read(stored: Option<&str>) -> Self {
        stored.and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default()
    }

    pub(crate) fn json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    pub(crate) fn note_time(&mut self, what: &str, model: &str, took: Duration) {
        let all = self.took.entry(key(what, model)).or_default();
        all.push(u32::try_from(took.as_millis()).unwrap_or(u32::MAX));
        all.drain(..all.len().saturating_sub(KEPT));
    }

    pub(crate) fn note_speed(&mut self, model: &str, tokens: u32, per_second: f32) {
        if tokens < MIN_TOKENS || !per_second.is_finite() || per_second <= 0.0 {
            return;
        }
        let old = self.speed.get(model).copied().filter(|s| *s > 0.0).unwrap_or(per_second);
        self.speed.insert(model.to_owned(), old * (1.0 - NEWS) + per_second * NEWS);
    }

    /// Tokens a second: as remembered, else as just `measured`, else what is usual for a model of its size.
    pub(crate) fn speed(&self, model: &str, measured: Option<f32>) -> f32 {
        let known = self.speed.get(model).copied().or(measured);
        known.filter(|s| s.is_finite() && *s > 0.5).unwrap_or_else(|| usual_speed(model))
    }

    pub(crate) fn knows(&self, what: &str, model: &str) -> bool {
        self.took.get(&key(what, model)).is_some_and(|t| !t.is_empty())
    }

    /// How long this will take, in milliseconds: the middle of the last few, and of the `guess` too while they are few.
    pub(crate) fn expected(&self, what: &str, model: &str, guess: u32) -> u32 {
        let mut all = self.took.get(&key(what, model)).cloned().unwrap_or_default();
        if all.len() < ENOUGH {
            all.push(guess);
        }
        all.sort_unstable();
        let mid = all.len() / 2;
        if all.len() % 2 == 1 { all[mid] } else { all[mid - 1].midpoint(all[mid]) }
    }
}

fn key(what: &str, model: &str) -> String {
    format!("{what}|{model}")
}

/// What a model of this size does on an ordinary graphics card, from the number in its name (`qwen3.5:9b`).
fn usual_speed(model: &str) -> f32 {
    let tag = model.rsplit(':').next().unwrap_or_default().to_lowercase();
    let size = tag.split('-').next().and_then(|t| t.strip_suffix('b')).and_then(|n| n.parse::<f32>().ok());
    match size {
        Some(b) if b <= 4.0 => 65.0,
        Some(b) if b > 9.0 => 12.0,
        _ => 36.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const M: &str = "qwen3.5:9b";

    fn after(times: &[u64]) -> Times {
        let mut t = Times::default();
        for s in times {
            t.note_time("think_first", M, Duration::from_secs(*s));
        }
        t
    }

    #[test]
    fn a_guess_gives_way_to_what_was_measured() {
        let expected = |times: &[u64]| after(times).expected("think_first", M, 40_000);
        assert_eq!(expected(&[]), 40_000);
        assert_eq!(expected(&[20]), 30_000, "between the two");
        assert_eq!(expected(&[20, 22]), 22_000);
        assert_eq!(expected(&[20, 22, 90]), 22_000, "one odd time changes nothing");
        assert_eq!(expected(&[900, 900, 900, 1, 2, 3, 4, 5, 6, 7]), 4_000, "only the last seven");
        assert_eq!(after(&[20]).expected("think_first", "qwen3.5:4b", 9_000), 9_000, "each model has its own");
        assert!(after(&[20]).knows("think_first", M) && !after(&[20]).knows("think_twice", M));
    }

    #[test]
    fn the_speed_follows_the_last_replies() {
        let mut t = Times::default();
        assert_eq!((t.speed(M, None), t.speed(M, Some(33.0))), (36.0, 33.0));
        assert_eq!((t.speed("qwen3.5:4b", None), t.speed("qwen3.6:35b-a3b", None)), (65.0, 12.0));
        assert_eq!((t.speed("mine", None), t.speed(M, Some(f32::NAN))), (36.0, 36.0));
        t.note_speed(M, 500, 30.0);
        t.note_speed(M, 500, 40.0);
        t.note_speed(M, 3, 900.0);
        t.note_speed(M, 500, 0.0);
        assert!((t.speed(M, Some(99.0)) - 33.0).abs() < 0.01);
    }

    #[test]
    fn what_is_damaged_counts_as_nothing() {
        let t = after(&[20, 30]);
        assert_eq!(Times::read(Some(&t.json())), t);
        for bad in [None, Some(""), Some("[1,2]"), Some(r#"{"took":{"a":"b"}}"#)] {
            assert_eq!(Times::read(bad), Times::default());
        }
        assert_eq!(Times::read(Some(r#"{"later":1}"#)), Times::default());
    }
}
