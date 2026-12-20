//! Every prompt, JSON schema, output validator, sampling preset and dialogue `ModeSpec` (DESIGN §4.8, §8.4, §8.9).
//!
//! Each prompt module (`analyze`, `rephrase`, `gloss`, `verify`, `annotate`, `bears`, `harvest`, `ledger`, `critic`,
//! `seed_brief`) exposes a `build` function that returns a fully rendered [`cb_types::PromptRequest`] (messages,
//! sampling preset, `think`, and the [`cb_types::ValidationCtx`] its validator needs), plus the wire type the model
//! answers with. Wire types implement [`cb_types::Validate`] and [`cb_types::StructuredOutput`]: the schema is sent
//! as `format`, and the validator turns empty strings into `Option`, free strings into enums and model-copied text
//! into exact substrings of the input before anything leaves this crate.
//!
//! Prompt rules (§8.2): one narrow task per call; a JSON Schema `format` with `think:false`; evidence-like fields
//! before decisions (schema property order is generation order); a byte-identical system prompt and few-shot prefix
//! per family with the variable data last; user text inside tags and labelled as data; every array bounded with
//! `maxItems`; `presence_penalty` 0 for every extraction and rewrite task.
//!
//! The crate is pure: no I/O, no model calls. cb-llm executes the requests; cb-enrich and cb-dialogue drive them.

pub mod analyze;
pub mod annotate;
pub mod bears;
pub mod catalog;
pub mod critic;
pub mod dialogue;
pub mod gloss;
pub mod harvest;
pub mod ledger;
pub mod note;
pub mod out;
pub mod rephrase;
pub mod seed_brief;
pub mod verify;

mod presets;
mod schema;
mod util;

pub use out::{CommentOut, EntityOut, InsightOut, QuoteOut};
pub use presets::sampling;

/// Version of the prompt set as a whole. Each prompt also carries its own version in
/// [`cb_types::PromptRequest::version`], which is what `ModelProvenance::prompt_version` and the stage idempotency
/// keys record (§8.1); model-output schemas evolve through those versions, never through migrations (§5).
pub const PROMPT_SET_VERSION: u32 = 1;
