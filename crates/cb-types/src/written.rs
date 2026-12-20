//! What somebody wrote earlier about the paragraph they are in.

use serde::{Deserialize, Serialize};

use crate::ids::DocId;

/// A paragraph of another essay that is about the same.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EarlierPassage {
    pub doc: DocId,
    pub title: String,
    /// The whole paragraph, without Markdown's marks.
    pub words: String,
}
