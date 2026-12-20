//! Back to where a dialogue stood before one of its messages, for when that message is changed.

use cb_prompts::dialogue::{OPENING_MOVE, TAKE_UP_MOVE, spec};
use cb_types::{Turn, TurnRole, TurnStatus};

use crate::engine::switch_mode;
use crate::lint::lint_reply;
use crate::phase::{ModeState, advance_phase};

/// The state before `changed` was said, worked out again from the turns that stand. What was chosen since stays chosen:
/// the way to talk, and how hard the AI presses.
pub(crate) fn before<'a>(
    changed: &Turn,
    turns: impl Iterator<Item = &'a Turn>,
    now: &ModeState,
) -> ModeState {
    let earlier: Vec<&Turn> = turns
        .filter(|t| t.n < changed.n && t.status != TurnStatus::Superseded)
        .collect();
    let first = earlier.first().map_or(changed.mode, |t| t.mode);
    let mut state = ModeState::new(first, now.challenge);
    for t in earlier {
        switch_mode(&mut state, t.mode);
        match t.role {
            TurnRole::User => {
                // What the lesson answered itself never went to the model, which has not heard of another way to talk then.
                state.pending_mode_switch &= !t.content.is_empty() && t.sent_content == t.content;
                state.lints_for_next.clear();
                if !asks_to_begin(t) {
                    advance_phase(spec(state.mode), &mut state, t.move_id.as_deref());
                }
            }
            // Ready-made first words were not written by the model, and a reply that broke off was not looked at.
            TurnRole::Assistant
                if t.model.is_some()
                    && matches!(t.status, TurnStatus::Complete | TurnStatus::Partial) =>
            {
                lint_reply(spec(state.mode), &mut state, &t.content);
            }
            TurnRole::Assistant | TurnRole::Note => {}
        }
    }
    switch_mode(&mut state, now.mode);
    state
}

/// The AI spoke first there: the author said nothing, and the dialogue did not move on.
fn asks_to_begin(t: &Turn) -> bool {
    let opening = [OPENING_MOVE.id, TAKE_UP_MOVE.id];
    t.content.trim().is_empty() && t.move_id.as_deref().is_none_or(|m| opening.contains(&m))
}

#[cfg(test)]
mod tests {
    use cb_types::{Challenge, DialogueMode, Timestamp, TurnId};

    use super::*;

    fn turn(n: u32, role: TurnRole, content: &str, mode: DialogueMode) -> Turn {
        Turn {
            id: TurnId::new(),
            n,
            role,
            content: content.into(),
            sent_content: String::new(),
            thinking: None,
            mode,
            move_id: None,
            status: TurnStatus::Complete,
            model: (role == TurnRole::Assistant).then(|| "qwen".into()),
            metrics: None,
            problem: None,
            created_at: Timestamp::now(),
        }
    }

    /// What the engine does to the state while `turns` are said.
    fn lived(turns: &[Turn]) -> ModeState {
        let mut state = ModeState::new(turns[0].mode, Challenge::Firm);
        for t in turns {
            switch_mode(&mut state, t.mode);
            if t.role == TurnRole::User {
                state.lints_for_next.clear();
                if !t.content.is_empty() {
                    advance_phase(spec(state.mode), &mut state, None);
                }
                state.pending_mode_switch = false;
            } else {
                lint_reply(spec(state.mode), &mut state, &t.content);
            }
        }
        state
    }

    #[test]
    fn the_state_is_the_one_there_was() {
        use DialogueMode::Socratic;
        use TurnRole::{Assistant, User};
        let mut turns = vec![
            turn(1, User, "", Socratic),
            turn(2, Assistant, "Which belief shall we test?", Socratic),
            turn(3, User, "That holes exist.", Socratic),
            turn(4, Assistant, "What is a hole? And what is it made of?", Socratic),
        ];
        let expected = lived(&turns);
        turns.push(turn(5, User, "An absence.", Socratic));
        turns.push(turn(6, Assistant, "Of what?", Socratic));
        let now = lived(&turns);
        assert_ne!(now, expected);
        assert_eq!(before(&turns[4], turns.iter(), &now), expected);

        // Of two versions of a message only the one that stands counts.
        turns[2].status = TurnStatus::Superseded;
        let without = before(&turns[4], turns.iter(), &now);
        assert_eq!(without.turn, expected.turn - 1);
    }

    #[test]
    fn a_way_to_talk_chosen_since_stays_chosen() {
        let turns = [
            turn(1, TurnRole::User, "Holes exist.", DialogueMode::Open),
            turn(2, TurnRole::Assistant, "Do they?", DialogueMode::Open),
        ];
        let mut now = lived(&turns);
        switch_mode(&mut now, DialogueMode::Steelman);
        let state = before(&turns[0], turns.iter(), &now);
        assert_eq!((state.mode, state.phase_ix, state.turn), (DialogueMode::Steelman, 0, 0));
        assert!(state.pending_mode_switch, "the model is told of it with the next message");
    }

    #[test]
    fn what_the_lesson_answered_itself_was_not_sent() {
        let mut turns = vec![
            turn(1, TurnRole::User, "Holes exist.", DialogueMode::Open),
            turn(2, TurnRole::Assistant, "Do they?", DialogueMode::Open),
            turn(3, TurnRole::User, "What is the answer?", DialogueMode::Steelman),
            turn(4, TurnRole::Assistant, "A good answer has these points.", DialogueMode::Steelman),
            turn(5, TurnRole::User, "I see.", DialogueMode::Steelman),
        ];
        let now = ModeState::new(DialogueMode::Steelman, Challenge::Firm);
        assert!(!before(&turns[4], turns.iter(), &now).pending_mode_switch);
        (turns[2].sent_content, turns[3].model) = (turns[2].content.clone(), None);
        assert!(before(&turns[4], turns.iter(), &now).pending_mode_switch);
    }
}
