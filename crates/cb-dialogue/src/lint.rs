//! Reply lints and state-card parsing (§8.9).
#![expect(
    unused_variables,
    reason = "scaffold stub: bodies are todo!() until the dialogue unit implements them"
)]

use cb_prompts::dialogue::ModeSpec;

use crate::phase::ModeState;

/// Parses label lines and map lines into state.card; returns lints that tighten the NEXT guide (no auto-regeneration).
///
/// Lints: more than one `?` in Socratic or Clarify; a missing label line (Dialectic, Quaestio); missing map lines
/// (Toulmin); a reply more than 50% over the word cap; "great question"-style flattery.
pub fn lint_reply(spec: &ModeSpec, state: &mut ModeState, reply: &str) -> Vec<String> {
    todo!("dialogue")
}
