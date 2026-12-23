//! Pure data types shared by every Common crate (DESIGN §4.1): typed ids, entries and their refinements,
//! scholarly resources, faithfulness reports, LLM request data, validation traits, status and lifecycle views,
//! dialogue and document types, core events and the settings data model.
//!
//! This crate does no I/O. Every public enum that is stored in SQLite serializes with `rename_all = "snake_case"`;
//! those strings are the database values, so they are covered by round-trip tests and must never change. Enums whose
//! column carries a `CHECK (col IN (...))` constraint expose `pub const ALL: [Self; N]` (the CHECK-list rule, §4.1).
//!
//! Every module is public and also glob re-exported at the crate root, so `cb_types::EntryId` and
//! `cb_types::ids::EntryId` name the same type.

pub mod backup;
pub mod beside;
pub mod books;
pub mod brand;
pub mod depth;
pub mod dialogue;
pub mod docs;
pub mod entry;
pub mod essays_folder;
pub mod events;
pub mod faith;
pub mod ids;
pub mod lessons;
pub mod links;
pub mod llm;
pub mod opening;
pub mod reading;
pub mod resource;
pub mod settings;
pub mod shelf;
pub mod shortcut;
pub mod status;
pub mod title;
pub mod trash;
pub mod unsent;
pub mod validate;
pub mod versions;
pub mod working;
pub mod written;
pub mod youtube;

mod serde_util;

pub use backup::*;
pub use beside::*;
pub use books::*;
pub use brand::*;
pub use depth::*;
pub use dialogue::*;
pub use docs::*;
pub use entry::*;
pub use essays_folder::*;
pub use events::*;
pub use faith::*;
pub use ids::*;
pub use lessons::*;
pub use llm::*;
pub use opening::*;
pub use reading::*;
pub use resource::*;
pub use settings::*;
pub use shelf::*;
pub use shortcut::Shortcut;
pub use status::*;
pub use trash::*;
pub use title::{UNTITLED, file_stem_for, title_for_file, title_from_line};
pub use unsent::*;
pub use validate::*;
pub use versions::{Cutting, kept};
pub use working::*;
pub use written::*;

#[cfg(test)]
mod test_util;
