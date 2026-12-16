//! The app-owned phase machine state and phase advancement.

use std::collections::BTreeMap;

use cb_prompts::dialogue::{Advance, ModeSpec};
use cb_types::{Challenge, DialogueMode};
use serde::{Deserialize, Serialize};

/// App-owned phase machine. Phases advance by user-turn count or explicit move, never by parsing model output.
///
/// Persisted as `dialogues.state_json` (`Dialogues::save_state`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModeState {
    pub mode: DialogueMode,
    /// Index into `ModeSpec::phases`.
    pub phase_ix: usize,
    pub user_turns_in_phase: u32,
    /// Number of completed user turns in the dialogue.
    pub turn: u32,
    /// Move ids in the order used (the planner skips the last two).
    pub moves_used: Vec<String>,
    /// Label and map lines parsed from replies ("Thesis", "Claim", ...), shown in the state card.
    pub card: BTreeMap<String, String>,
    pub challenge: Challenge,
    /// A mode switch happened; the next guide carries `Mode switch: {new MODE.system}` once.
    pub pending_mode_switch: bool,
    /// Lints from the last reply that tighten the next guide.
    pub lints_for_next: Vec<String>,
}

impl ModeState {
    /// The state of a new dialogue: first phase, turn 0, nothing used, no card, no pending switch, no lints.
    #[must_use]
    pub fn new(mode: DialogueMode, challenge: Challenge) -> Self {
        Self {
            mode,
            phase_ix: 0,
            user_turns_in_phase: 0,
            turn: 0,
            moves_used: Vec::new(),
            card: BTreeMap::new(),
            challenge,
            pending_mode_switch: false,
            lints_for_next: Vec::new(),
        }
    }
}

/// Pure. Called once per user turn with the move used for it, if any. Advances to the next phase when the current
/// phase's `Advance` rule is met (`UserTurns(n)`: n user turns in the phase; `OnMove(id)`: `chosen_move` is that move;
/// `Never`: stays). The last phase never advances further.
pub fn advance_phase(spec: &ModeSpec, state: &mut ModeState, chosen_move: Option<&str>) {
    state.turn += 1;
    state.user_turns_in_phase += 1;
    if let Some(m) = chosen_move {
        state.moves_used.push(m.to_owned());
    }
    let last = spec.phases.len().saturating_sub(1);
    state.phase_ix = state.phase_ix.min(last);
    if state.phase_ix >= last {
        return;
    }
    let advance = match spec.phases[state.phase_ix].advance {
        Advance::UserTurns(n) => state.user_turns_in_phase >= n,
        Advance::OnMove(id) => chosen_move == Some(id),
        Advance::Never => false,
    };
    if advance {
        state.phase_ix += 1;
        state.user_turns_in_phase = 0;
    }
}
