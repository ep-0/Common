//! cb-prompts integration tests (§12 and the §13 acceptance row): golden renders of every prompt, schema checks and
//! few-shot validation, wire-type schema-to-struct tests, adversarial validator outputs, the 15 dialogue mode specs,
//! sampling presets per family, system prompt budgets, and property tests of the validators and data blocks.
//!
//! Golden files live in `tests/golden/`; run with `CB_BLESS_GOLDEN=1` to rewrite them after an intended change.

mod budgets;
mod dialogue;
mod golden;
mod props;
mod schemas;
mod support;
mod validators;
