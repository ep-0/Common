//! The cb-spell error type (frozen in DESIGN §4.1).

use std::io;

/// Loading a dictionary failed. cb-core maps it to `CoreError`; the editor shows a calm notice and runs without
/// spell check.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SpellError {
    /// Reading a dictionary failed. (A user dictionary that cannot be read does not fail a load: the speller starts
    /// without the user's words, and `Speller::learn` reports the error.)
    #[error("reading a spelling dictionary failed: {0}")]
    Io(String),
    /// The .aff/.dic contents could not be parsed.
    #[error("the spelling dictionary is invalid: {0}")]
    Dictionary(String),
}

impl From<io::Error> for SpellError {
    fn from(e: io::Error) -> Self {
        SpellError::Io(e.to_string())
    }
}
