//! Typed identifiers (time-ordered UUIDv7) and the timestamp alias.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Every timestamp in the app (serialized as RFC 3339).
pub type Timestamp = jiff::Timestamp;

macro_rules! id {
    ($($(#[$meta:meta])* $n:ident),* $(,)?) => {$(
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $n(pub Uuid);

        // A `Default` that mints a fresh random id would surprise callers, so `new` stays the only constructor.
        #[allow(clippy::new_without_default)]
        impl $n {
            /// Mints a new time-ordered (UUIDv7) id.
            #[must_use]
            pub fn new() -> Self {
                Self(Uuid::now_v7())
            }

            /// Wraps an existing UUID (for example one read from the database or a `cb://entry/<uuid>` link).
            #[must_use]
            pub const fn from_uuid(u: Uuid) -> Self {
                Self(u)
            }

            /// The underlying UUID.
            #[must_use]
            pub const fn as_uuid(self) -> Uuid {
                self.0
            }
        }

        /// Lowercase hyphenated UUID, the same text serde writes.
        impl fmt::Display for $n {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Display::fmt(&self.0, f)
            }
        }

        impl FromStr for $n {
            type Err = uuid::Error;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                Uuid::parse_str(s).map(Self)
            }
        }

        impl From<Uuid> for $n {
            fn from(u: Uuid) -> Self {
                Self(u)
            }
        }
    )*};
}

id!(
    /// A commonplace-book entry.
    EntryId,
    /// One immutable refinement (rephrase, gloss, user edit or distilled statement) of an entry.
    RefinementId,
    /// A scholarly resource (deduplicated across sources).
    ResourceId,
    /// A dialogue.
    DialogueId,
    /// One turn of a dialogue.
    TurnId,
    /// The lessons for one book.
    CourseId,
    /// A document (essay) in the library; it survives rename, move and Save As.
    DocId,
    /// A scheduled or transient job (enrichment, pull, search, ...); also the handle for `NoticeAction::Retry`.
    JobId,
    /// One enrichment run (a retrieval and ranking pass).
    RunId,
    /// A collection (manual, smart or folio).
    CollectionId,
    /// A question core asked the user (`CoreEvent::Question`).
    QuestionId,
    /// A passage put aside with an essay.
    CuttingId,
    /// A remark, an objection or a step of the argument beside an essay.
    BesideId,
    /// A PDF file that is read beside an essay.
    BookId,
    /// A passage marked in such a book.
    BookMarkId,
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_ids_are_unique_and_v7() {
        let a = EntryId::new();
        let b = EntryId::new();
        assert_ne!(a, b);
        assert_eq!(a.as_uuid().get_version_num(), 7);
        // UUIDv7 ids minted later never sort before earlier ones.
        assert!(a <= b);
    }

    #[test]
    fn ids_serialize_as_plain_uuid_strings() {
        let id = DocId::new();
        let json = serde_json::to_value(id).expect("serialize");
        assert_eq!(json, serde_json::Value::String(id.to_string()));
        let back: DocId = serde_json::from_value(json).expect("deserialize");
        assert_eq!(back, id);
    }

    #[test]
    fn display_and_from_str_round_trip() {
        let id = TurnId::new();
        let text = id.to_string();
        assert_eq!(text.len(), 36);
        assert_eq!(text, text.to_lowercase());
        assert_eq!(text.parse::<TurnId>().expect("parse"), id);
        assert!("not-a-uuid".parse::<TurnId>().is_err());
    }

    #[test]
    fn from_uuid_wraps_without_change() {
        let u = Uuid::now_v7();
        assert_eq!(JobId::from_uuid(u).as_uuid(), u);
        assert_eq!(JobId::from(u), JobId(u));
    }
}
