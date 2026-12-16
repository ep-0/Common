//! The cb-docs error type (frozen in DESIGN §4.1). I/O-only helpers (library, journal) return `io::Result` (§11).

use std::io;

/// An export that failed. cb-core maps it to `CoreError`.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ExportError {
    #[error("export I/O failed: {0}")]
    Io(String),
    #[error("DOCX export failed: {0}")]
    Docx(String),
    #[error("rendering the document failed: {0}")]
    Render(String),
}

impl From<io::Error> for ExportError {
    fn from(e: io::Error) -> Self {
        ExportError::Io(e.to_string())
    }
}
