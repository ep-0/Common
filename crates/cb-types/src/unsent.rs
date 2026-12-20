//! What was typed in a dialogue and neither sent nor kept. It waits in the session until the dialogue is open again.

use serde::{Deserialize, Serialize};

use crate::dialogue::InsightCandidate;
use crate::ids::DialogueId;

/// What a dialogue's page would lose.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Unsent {
    /// `None`: the dialogue has not begun.
    pub dialogue: Option<DialogueId>,
    pub text: String,
    /// Points of "Keep what you worked out" that were put in other words.
    pub points: Vec<RewordedPoint>,
}

/// A point that was found, and what the person made of its words.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RewordedPoint {
    pub point: InsightCandidate,
    pub text: String,
    pub ticked: bool,
}

impl Unsent {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty() && self.points.is_empty()
    }

    /// Takes a message out that was said by now: the app may have ended right after it went out, before this was
    /// written again. It stands alone or after another draft.
    pub fn leave_out(&mut self, said: &str) {
        let said = said.trim();
        let Some(before) = self.text.trim_end().strip_suffix(said).filter(|_| !said.is_empty()) else { return };
        if before.trim().is_empty() || before.ends_with("\n\n") {
            self.text = before.trim_end().to_owned();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_was_said_is_left_out() {
        let left = |text: &str, said: &str| {
            let mut u = Unsent { text: text.into(), ..Unsent::default() };
            u.leave_out(said);
            u.text
        };
        assert_eq!(left("Is a hole a thing?\n", "Is a hole a thing?"), "");
        assert_eq!(left("And a size.\n\nIt has a shape.", "It has a shape."), "And a size.");
        for draft in ["So it has a shape.", "It has a shape. Or not.", ""] {
            assert_eq!(left(draft, "has a shape."), draft, "another text that ends like it");
            assert_eq!(left(draft, " "), draft);
        }
    }
}
