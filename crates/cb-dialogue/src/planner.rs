//! The deterministic move planner (§8.9).

use cb_prompts::dialogue::{CONSOLIDATE_MOVE, EXAMPLE_MOVE, ModeSpec, MoveSpec, scaffold_move};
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
    let max_words = match length {
        LengthHint::Shorter => (spec.max_words * 3 / 5).max(20),
        LengthHint::Normal => spec.max_words,
        LengthHint::Longer => spec.max_words * 8 / 5,
    };
    let plan = |m: Option<&'static MoveSpec>| MovePlan {
        move_id: m.map(|m| m.id),
        extra: Vec::new(),
        max_words,
    };
    let Some(phase) = spec
        .phases
        .get(state.phase_ix)
        .or_else(|| spec.phases.last())
    else {
        return plan(None);
    };
    if let Some(id) = chosen {
        return plan(find_move(spec, id));
    }
    if state.turn == 0 {
        return plan(phase.moves.first());
    }
    let words = last_user.split_whitespace().count();
    let lower = last_user.to_lowercase();
    if words < 12
        || ["not sure", "don't know", "dont know", "do not know", "no idea"]
            .iter()
            .any(|p| lower.contains(p))
    {
        return plan(Some(scaffold_move(phase)));
    }
    if (state.turn + 1) % 6 == 0 {
        return plan(Some(&CONSOLIDATE_MOVE));
    }
    let recent: Vec<&str> = state
        .moves_used
        .iter()
        .rev()
        .take(2)
        .map(String::as_str)
        .collect();
    let candidates: Vec<&'static MoveSpec> = phase
        .moves
        .iter()
        .filter(|m| !recent.contains(&m.id))
        .collect();
    if candidates.is_empty() {
        return plan(phase.moves.first());
    }
    plan(Some(candidates[state.turn as usize % candidates.len()]))
}

/// The move with id `id` in any phase of `spec` (or one of the shared moves).
pub(crate) fn find_move(spec: &ModeSpec, id: &str) -> Option<&'static MoveSpec> {
    spec.phases
        .iter()
        .flat_map(|p| p.moves.iter())
        .find(|m| m.id == id)
        .or_else(|| [&CONSOLIDATE_MOVE, &EXAMPLE_MOVE].into_iter().find(|m| m.id == id))
}
