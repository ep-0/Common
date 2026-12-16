//! The deterministic move planner (§8.9).
#![expect(
    unused_variables,
    reason = "scaffold stub: bodies are todo!() until the dialogue unit implements them"
)]

use cb_prompts::dialogue::ModeSpec;
use cb_types::LengthHint;

use crate::phase::ModeState;

/// What the next `<guide>` asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MovePlan {
    /// The move whose one-line guide goes into the next `<guide>` (`None`: the phase rule alone).
    pub move_id: Option<&'static str>,
    /// Extra guide sentences (e.g. the steer text).
    pub extra: Vec<String>,
    /// The word cap for the reply (the mode's `max_words` scaled by `LengthHint`).
    pub max_words: u32,
}

/// Pure and deterministic. `chosen` (the author's pick, Alt+1..4) wins. Otherwise: turn 1 uses the mode's opening
/// move; a reply under 12 words or one matching "not sure / don't know / no idea" triggers the phase's scaffold move;
/// every 6th turn is `consolidate`; else it rotates through the phase's moves, skipping the last two used.
#[must_use]
pub fn plan_move(
    spec: &ModeSpec,
    state: &ModeState,
    last_user: &str,
    chosen: Option<&str>,
    length: LengthHint,
) -> MovePlan {
    todo!("dialogue")
}
