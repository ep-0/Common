//! Pure text logic shared by core and UI: the capture grammar, the Book query language, citation-key bases, Markdown
//! helpers and tokenization (DESIGN §4.2). No I/O, no async, no logging: every function is a pure function of its
//! arguments, so the UI can call it on every keystroke.
//!
//! Every byte range (`Range<usize>`) in this crate indexes the `&str` the function was given and always falls on
//! `char` boundaries.

pub mod capture;
pub mod cite;
pub mod foreign;
pub mod lessons;
pub mod md;
pub mod pair;
pub mod passage;
pub mod premises;
pub mod query;
pub mod quotation;
pub mod tokens;
pub mod written;

mod fold;
mod lang;
