//! Pure data types shared by every Common Book crate (DESIGN §4.1): typed ids, entries and their refinements,
//! scholarly resources, faithfulness reports, LLM request data, validation traits, status and lifecycle views,
//! dialogue and document types, core events and the settings data model.
//!
//! This crate does no I/O. Every public enum that is stored in SQLite serializes with `rename_all = "snake_case"`;
//! those strings are the database values, so they are covered by round-trip tests and must never change. Enums whose
//! column carries a `CHECK (col IN (...))` constraint expose `pub const ALL: [Self; N]` (the CHECK-list rule, §4.1).
//!
//! Every module is public and also glob re-exported at the crate root, so `cb_types::EntryId` and
//! `cb_types::ids::EntryId` name the same type.

pub mod dialogue;
pub mod docs;
pub mod entry;
pub mod events;
pub mod faith;
pub mod ids;
pub mod llm;
pub mod resource;
pub mod settings;
pub mod status;
pub mod validate;

mod serde_util;

pub use dialogue::*;
pub use docs::*;
pub use entry::*;
pub use events::*;
pub use faith::*;
pub use ids::*;
pub use llm::*;
pub use resource::*;
pub use settings::*;
pub use status::*;
pub use validate::*;

#[cfg(test)]
mod test_util;
