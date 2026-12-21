//! The repositories: borrowed views of a [`Store`](crate::Store), one per table group (DESIGN §4.4). Every mutating
//! method is sent to the single writer thread as one `WriteOp` (one transaction); every read runs on a reader thread.
//! All futures are `Send`, so callers can await them inside tokio tasks.

mod audit;
mod beside;
mod books;
mod cache;
mod catalog;
mod collections;
mod cuttings;
mod dialogues;
mod docs;
mod earlier;
mod entries;
mod entry_query;
mod gathered;
mod kept;
mod lessons;
mod maint;
mod meta;
mod query_log;
mod reading_list;
mod resources;
mod search;
pub(crate) mod shared;
mod shelf;
mod stages;
mod stopped;
mod vectors;
mod versions;
mod written;

/// The links query of `Entries::links` (tests check its query plan).
#[cfg(test)]
pub(crate) fn entries_links_sql() -> &'static str {
    entries::LINKS_SQL
}

#[cfg(test)]
pub(crate) use collections::members as collection_members;

pub(crate) use docs::backfill_path_keys;
pub(crate) use resources::recompute_dedupe_keys;

pub use audit::Audit;
pub use books::Books;
pub use cache::SourceCacheRepo;
pub use catalog::Catalog;
pub use collections::Collections;
pub use dialogues::{DialogueMetaPatch, DialogueRecord, Dialogues, NewDialogue};
pub use docs::{CitationRef, Docs};
pub use entries::Entries;
pub use lessons::{CourseRow, Lessons, StoredWork};
pub use maint::Maintenance;
pub use meta::AppMeta;
pub use query_log::QueryLogRepo;
pub use reading_list::ReadingList;
pub use resources::Resources;
pub use search::{Search, Shared};
pub use shelf::{FoundDoc, ListedDoc};
pub use stages::Stages;
pub use vectors::{VecOwner, VecOwnerKind, Vectors};
