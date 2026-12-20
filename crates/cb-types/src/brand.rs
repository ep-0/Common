//! The product's name, in one place. Everything a person reads, the data folders and the User-Agent use these.
//!
//! "Common Book" in the UI is not the product: it is the notes section inside the app (a commonplace book).
//!
//! Renaming the product again: change [`app_name!`](crate::app_name) here, add the old folder names to
//! `cb_settings::dirs` (`PREVIOUS_DATA_FOLDERS`, `PREVIOUS_LIBRARY_FOLDERS`) so existing notes are brought over, add
//! the old program to `EARLIER_NAMES` in `xtask/src/install.rs` so it is removed, and update
//! the build-time copies that cannot use this crate: `app/common/build.rs`, `app/common/Cargo.toml` and
//! `xtask/src/{dist,install}.rs`.

/// The product's name as a literal, for `concat!` and other constant strings.
#[macro_export]
macro_rules! app_name {
    () => {
        "Common"
    };
}

/// The product's name.
pub const APP_NAME: &str = app_name!();
