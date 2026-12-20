//! Documents on disk: the library tree (never opening files to list them), encoding-preserving reads and atomic writes,
//! the recovery journal, bibliographies and Markdown, HTML, print and DOCX export (DESIGN §4.15).
//!
//! Every function here is synchronous file or text work. cb-core runs the I/O ones on a blocking task, never on the UI
//! thread or an async worker thread. Markdown helpers (outline, counts, `paragraph_at`, cite keys) live in `cb_text::md`
//! so the UI can use them; citation keys are never generated here (see [`cite::BibItem`]).
//!
//! Layout (all owned by the `docs` unit):
//! - `library`: [`Library`], [`LibraryNode`], [`ReadText`], [`TRASH_DIR`], [`DOC_EXTENSIONS`]
//! - `encoding`: [`TextFormat`], [`detect_format`], [`encode`]
//! - `folders`: what a folder holds, making a vanished one again
//! - `journal`: [`RecoveryJournal`]
//! - `external`: [`external_change`], [`content_hash`]
//! - `error`: [`ExportError`]
//! - [`cite`]: [`cite::BibItem`] and inline citations, bibliographies, quote blocks
//! - [`export`]: Markdown-with-bibliography, HTML, print HTML, DOCX and entry Markdown

mod citations;
mod docx_out;
mod encoding;
mod error;
mod external;
mod folders;
mod front_matter;
mod fsutil;
mod journal;
mod library;
mod paper;
mod relocate;
mod rich;
mod trash;

pub mod cite;
pub mod export;

pub use encoding::{TextFormat, detect_format, encode};
pub use error::ExportError;
pub use external::{content_hash, external_change};
pub use fsutil::in_use;
pub use journal::RecoveryJournal;
pub use library::{DOC_EXTENSIONS, Library, LibraryNode, ReadText, TRASH_DIR};
