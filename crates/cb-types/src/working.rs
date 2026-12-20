//! What the AI is doing right now, so that one can see that it is still at work.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkStep {
    #[default]
    Starting,
    /// Other work holds the model.
    WaitingForOther,
    /// The model is being loaded.
    Loading,
    /// The question is with the model, and nothing has come back yet.
    Reading,
    Thinking,
    Writing,
    /// It weighs what it could say.
    OtherLine,
    /// It looks for what can be said against its own answer.
    Testing,
    Rewriting,
    /// A call broke and is made once more.
    Again,
}

impl WorkStep {
    #[must_use]
    pub const fn words(self) -> &'static str {
        match self {
            WorkStep::Starting => "Starting…",
            WorkStep::WaitingForOther => "Waiting for another answer to be finished…",
            WorkStep::Loading => "Getting the AI ready…",
            WorkStep::Reading => "Reading…",
            WorkStep::Thinking => "Thinking…",
            WorkStep::Writing => "Writing…",
            WorkStep::OtherLine => "Weighing what to say…",
            WorkStep::Testing => "Looking for the weak point…",
            WorkStep::Rewriting => "Writing it again…",
            WorkStep::Again => "Starting again…",
        }
    }

    /// Time that says nothing about how long the answer takes.
    #[must_use]
    pub const fn is_waiting(self) -> bool {
        matches!(self, WorkStep::WaitingForOther | WorkStep::Loading)
    }
}

/// Where the AI is with a reply, or with another piece of work that takes a while.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Working {
    pub step: WorkStep,
    /// Since it was asked for.
    pub elapsed_ms: u32,
    /// The same without waiting and loading. This is what `expected_ms` is about.
    pub work_ms: u32,
    /// How long work like this has taken lately.
    pub expected_ms: Option<u32>,
    /// Grows with every piece that comes from the model. As long as it grows, the model is at work.
    pub signs: u32,
    /// Since the last piece.
    pub quiet_ms: u32,
    /// `CoreApi::hurry_turn` would do something now.
    pub can_hurry: bool,
}

/// A time as a person would say it: "a few seconds", "about 30 seconds", "about a minute", "about 4 minutes".
#[must_use]
pub fn roughly(ms: u32) -> String {
    match ms.div_ceil(1000) {
        0..8 => "a few seconds".into(),
        s @ 8..=50 => format!("about {} seconds", s.div_ceil(10) * 10),
        51..=75 => "about a minute".into(),
        76..=105 => "about a minute and a half".into(),
        s => format!("about {} minutes", (s + 30) / 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_in_words() {
        for (s, words) in [
            (1, "a few seconds"),
            (7, "a few seconds"),
            (8, "about 10 seconds"),
            (31, "about 40 seconds"),
            (50, "about 50 seconds"),
            (51, "about a minute"),
            (60, "about a minute"),
            (75, "about a minute"),
            (90, "about a minute and a half"),
            (106, "about 2 minutes"),
            (149, "about 2 minutes"),
            (150, "about 3 minutes"),
        ] {
            assert_eq!(roughly(s * 1000), words, "{s} s");
        }
    }
}
