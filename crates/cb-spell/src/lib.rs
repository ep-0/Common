//! The spell checker: Hunspell dictionaries through `spellbook`, a paragraph-hash cache and the user dictionary
//! (DESIGN §4.15). Pure and synchronous; no gpui. cb-ui-editor calls it from gpui's background executor, and all file
//! access the UI needs for spelling (dictionaries, the user dictionary) happens inside this crate (§3.2).
//!
//! Layout (all owned by the `spell` unit):
//! - `speller`: [`Speller`], [`MAX_SUGGESTIONS`], [`BUNDLED_LANGUAGE`]
//! - `error`: [`SpellError`]
//! - `words`: word segmentation and the skip rules (code spans, URLs, `[@keys]`, `#tags`, words with digits)
//! - `user_dict`: reading and appending the user dictionary (`<data>\dict\user.dic`, §5.2)
//! - `cache`: the bounded paragraph cache (xxh3-128 of the paragraph -> misspelled ranges)
//! - `decode`: text decoding of on-disk dictionaries (the `.aff` `SET` encoding)
//!
//! The embedded en_US dictionary lives in `assets/dict` (source and license in its README).

mod cache;
mod decode;
mod error;
mod speller;
mod user_dict;
mod words;

pub use error::SpellError;
pub use speller::{BUNDLED_LANGUAGE, MAX_SUGGESTIONS, Speller};
