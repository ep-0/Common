//! The dialogue engine: the app-owned phase machine, move planner, append-only prompt assembly, ledger folds, harvest
//! and critique (DESIGN §4.14, §8.9).
//!
//! The pure parts are free functions: [`plan_move`], [`advance_phase`] and [`lint_reply`] drive the phase machine
//! ([`ModeState`]) from a `cb_prompts::dialogue::ModeSpec`, and [`assemble`] builds each prompt append-only from the
//! byte-stable system message and the stored `sent_content` of every turn. [`DialogueEngine`] ties them to the store,
//! the scheduler and the event sink: one reply streams at a time per dialogue, folds run ahead on the CPU lane, and
//! harvest/critique are structured calls validated against the author's exact words.
//!
//! Every public item is re-exported at the crate root.

mod assemble;
mod book;
mod check;
mod engine;
mod error;
mod lesson;
mod lint;
mod passes;
mod phase;
mod planner;
mod progress;
mod reply;
mod rewind;
mod times;
mod writing;

pub use assemble::{ContextBudget, PromptPlan, StoredTurn, assemble};
pub use book::BookContext;
pub use engine::DialogueEngine;
pub use error::DialogueError;
pub use lint::lint_reply;
pub use phase::{ModeState, advance_phase};
pub use planner::{MovePlan, plan_move};

#[cfg(test)]
mod tests {
    use cb_types::{
        Challenge, DialogueControl, DialogueId, DialogueMode, InsightCandidate, JobId, Seed,
        StartDialogue, TurnId, TurnOptions,
    };

    use super::*;

    fn assert_send_sync<T: Send + Sync + 'static>() {}
    fn assert_send<T: Send>(_: &T) {}

    /// Type-checks only (never called): cb-core spawns these futures on its tokio runtime, so they must be `Send`.
    fn futures_are_send(
        e: &DialogueEngine,
        d: DialogueId,
        t: TurnId,
        s: StartDialogue,
        picks: Vec<InsightCandidate>,
    ) {
        assert_send(&e.start(s));
        assert_send(&e.view(d));
        assert_send(&e.send(d, String::new(), TurnOptions::default()));
        assert_send(&e.regenerate(d, TurnOptions::default()));
        assert_send(&e.edit_and_resend(d, t, String::new(), TurnOptions::default()));
        assert_send(&e.continue_reply(d));
        assert_send(&e.open_in_mode(d, DialogueMode::Open, TurnOptions::default()));
        assert_send(&e.lesson_say(d, cb_types::LessonSay::Hint));
        assert_send(&e.delete(d));
        assert_send(&e.restore(d));
        assert_send(&e.control(d, DialogueControl::NextPhase));
        assert_send(&e.harvest(d, JobId::new()));
        assert_send(&e.expected_times());
        assert_send(&e.save_insights(d, picks));
        assert_send(&e.critique(String::new(), 0, None, JobId::new()));
    }

    /// Type-checks only (never called): `BookContext` futures are `'static + Send`.
    fn book_future_is_send(b: &dyn BookContext) {
        assert_send(&b.context_block(&Seed::None));
    }

    #[test]
    fn public_types_are_thread_safe() {
        assert_send_sync::<DialogueEngine>();
        assert_send_sync::<DialogueError>();
        assert_send_sync::<ModeState>();
        assert_send_sync::<PromptPlan>();
        let _ = futures_are_send;
        let _ = book_future_is_send;
    }

    #[test]
    fn default_budget_matches_the_design() {
        let b = ContextBudget::default();
        assert_eq!(b, ContextBudget::new(16384, false));
        assert_eq!(
            (
                b.num_ctx,
                b.reserve_output,
                b.max_seed,
                b.max_context_block,
                b.max_record,
                b.min_verbatim_turns
            ),
            (16384, 1200, 2000, 600, 800, 6)
        );
        assert!((b.margin - 0.08).abs() < 1e-6);
        assert!((b.fold_trigger - 0.85).abs() < 1e-6);
        assert_eq!(ContextBudget::new(16384, true).reserve_output, 4096);
    }

    #[test]
    fn mode_state_round_trips_through_state_json() {
        let mut s = ModeState::new(DialogueMode::Dialectic, Challenge::Firm);
        assert_eq!((s.phase_ix, s.turn, s.user_turns_in_phase), (0, 0, 0));
        s.card.insert("Thesis".into(), "Habits beat goals.".into());
        s.moves_used.push("state_thesis".into());
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<ModeState>(&json).unwrap(), s);
    }

    #[test]
    fn socratic_planner_and_phases_advance() {
        let spec = cb_prompts::dialogue::spec(DialogueMode::Socratic);
        let mut st = ModeState::new(DialogueMode::Socratic, Challenge::Gentle);
        let plan = |st: &ModeState, said: &str, chosen: Option<&str>| {
            plan_move(spec, st, said, chosen, cb_types::LengthHint::Normal).move_id
        };
        assert_eq!(plan(&st, "I am not sure what a heap is.", None), None, "the first turn needs no move");
        st.turn = 5;
        assert_eq!(plan(&st, "Persistence is not identity.", None), None, "no move nobody asked for");
        assert_eq!(plan(&st, "I don't know.", None), Some("hint"));
        assert_eq!(plan(&st, "Yes.", Some("counterexample")), Some("counterexample"));
        st.turn = 0;
        for _ in 0..20 {
            let p = plan_move(
                spec,
                &st,
                "I think habits matter more than goals because they shape what we do every single day.",
                None,
                cb_types::LengthHint::Normal,
            );
            advance_phase(spec, &mut st, p.move_id);
        }
        assert_eq!(st.turn, 20);
        assert!(st.phase_ix < spec.phases.len());
    }

    #[test]
    fn assemble_appends_the_guide_and_drops_superseded_turns() {
        let turns = vec![
            StoredTurn {
                n: 1,
                role: cb_types::TurnRole::User,
                sent_content: "hi".into(),
                status: cb_types::TurnStatus::Complete,
                folded: false,
            },
            StoredTurn {
                n: 2,
                role: cb_types::TurnRole::Assistant,
                sent_content: "old".into(),
                status: cb_types::TurnStatus::Superseded,
                folded: false,
            },
        ];
        let est = |t: &str| u32::try_from(t.len()).unwrap_or(u32::MAX);
        let p = assemble("sys", &turns, "next", "<guide>g</guide>", &ContextBudget::default(), &est)
            .expect("fits");
        assert_eq!(p.history.len(), 1);
        assert_eq!(p.new_user.content, "next\n\n<guide>g</guide>");
        let tiny = ContextBudget::new(100, false);
        assert!(assemble("sys", &turns, "next", "", &tiny, &est).is_err());
    }
}
