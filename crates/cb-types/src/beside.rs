//! What stands beside an essay and is no part of it: remarks to oneself, objections to answer, and the steps of its
//! argument.

use serde::{Deserialize, Serialize};

use crate::ids::{BesideId, DocId, Timestamp};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BesideKind {
    /// Something the writer says to themself about a passage.
    Remark,
    Objection,
    /// A premise of the argument, or something that follows.
    Step,
}

/// What became of an objection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Standing {
    #[default]
    Open,
    Answered,
    Granted,
    SetAside,
}

/// A passage of the essay, by its words.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quoted {
    pub words: String,
    /// How far from the start of the text they stood when they were last seen. The same words may be there twice.
    pub at: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Beside {
    pub id: BesideId,
    pub doc: DocId,
    pub kind: BesideKind,
    pub text: String,
    /// What it is about: for a step, where the essay says it.
    pub about: Option<Quoted>,
    pub standing: Standing,
    /// Where the essay answers an objection.
    pub answer: Option<Quoted>,
    /// A step that follows from the ones above it.
    pub follows: bool,
    /// The order among others of its kind.
    pub place: i64,
    pub created_at: Timestamp,
}

impl Beside {
    #[must_use]
    pub fn new(doc: DocId, kind: BesideKind, text: String, about: Option<Quoted>, place: i64) -> Self {
        Beside {
            id: BesideId::new(),
            doc,
            kind,
            text,
            about,
            standing: Standing::Open,
            answer: None,
            follows: false,
            place,
            created_at: Timestamp::now(),
        }
    }
}
