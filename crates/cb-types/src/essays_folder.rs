//! Where the essays are kept, as Settings shows it.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EssaysFolder {
    pub now: PathBuf,
    /// Where they are kept after the next start.
    pub next: Option<PathBuf>,
    /// The essays go along then.
    pub moves: bool,
    /// The last move left some behind.
    pub left: Option<LeftBehind>,
}

/// Essays that could not be moved. They are still listed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeftBehind {
    pub folder: PathBuf,
    pub essays: u32,
}
