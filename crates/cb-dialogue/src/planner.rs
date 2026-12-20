//! The deterministic move planner (§8.9).

use cb_prompts::dialogue::{
    CONSOLIDATE_MOVE, EXAMPLE_MOVE, LESSON_GAP_MOVE, LESSON_STUCK_MOVE, LESSON_WORDS_MOVE, LESSON_WRITE_MOVE, ModeSpec,
    MoveSpec, OPENING_MOVE, TAKE_UP_MOVE, scaffold_move,
};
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

/// Pure and deterministic. `chosen` (the author's pick, Alt+1..4) wins. An author who says they do not know gets the
/// phase's scaffold move. Otherwise no move is made for them: the phase's rule and the mode say enough, and a move
/// nobody asked for (a summary, a change of sides) pulls the reply away from what was just said.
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
    plan((does_not_know(last_user) && state.turn > 0).then(|| scaffold_move(phase)))
}

/// Whether somebody says that they do not know, and little else. In a longer message the words are part of a thought,
/// not the whole answer.
fn does_not_know(said: &str) -> bool {
    let said = said.to_lowercase().replace('’', "'");
    let unsure = ["not sure", "don't know", "dont know", "do not know", "no idea", "no clue"];
    said.split_whitespace().count() < 20
        && (unsure.iter().any(|p| said.contains(p))
            || said.split(|c: char| !c.is_alphanumeric()).any(|w| matches!(w, "idk" | "dunno")))
}

/// The move with id `id` in any phase of `spec` (or one of the shared moves).
pub(crate) fn find_move(spec: &ModeSpec, id: &str) -> Option<&'static MoveSpec> {
    spec.phases
        .iter()
        .flat_map(|p| p.moves.iter())
        .find(|m| m.id == id)
        .or_else(|| {
            [
                &CONSOLIDATE_MOVE,
                &EXAMPLE_MOVE,
                &OPENING_MOVE,
                &TAKE_UP_MOVE,
                &LESSON_GAP_MOVE,
                &LESSON_STUCK_MOVE,
                &LESSON_WORDS_MOVE,
                &LESSON_WRITE_MOVE,
            ]
            .into_iter()
            .find(|m| m.id == id)
        })
}
