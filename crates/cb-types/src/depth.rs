//! How long the AI may take for an answer, in four steps. More time means more work on the same question, never a longer
//! answer.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Depth {
    #[default]
    RightAway,
    ThinkFirst,
    ThinkTwice,
    TakeYourTime,
}

impl Depth {
    pub const ALL: [Depth; 4] = [Depth::RightAway, Depth::ThinkFirst, Depth::ThinkTwice, Depth::TakeYourTime];

    /// What it is called in stored data; the same text serde writes.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Depth::RightAway => "right_away",
            Depth::ThinkFirst => "think_first",
            Depth::ThinkTwice => "think_twice",
            Depth::TakeYourTime => "take_your_time",
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Depth::RightAway => "Right away",
            Depth::ThinkFirst => "Think first",
            Depth::ThinkTwice => "Think twice",
            Depth::TakeYourTime => "Take your time",
        }
    }

    /// What the AI does with the time.
    #[must_use]
    pub const fn blurb(self) -> &'static str {
        match self {
            Depth::RightAway => "A direct answer.",
            Depth::ThinkFirst => "It thinks before it writes.",
            Depth::ThinkTwice => "It also looks for the weak point of its own answer, and writes it again.",
            Depth::TakeYourTime => "It weighs several lines of thought, follows the best one and tests it.",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_is_what_is_stored() {
        for d in Depth::ALL {
            assert_eq!(serde_json::to_value(d).expect("json"), serde_json::json!(d.key()));
        }
    }
}
