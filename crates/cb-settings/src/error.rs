//! `SettingsError` (frozen in §4.1; cb-core maps it to `CoreError`).

/// Errors of the settings store, the app folders and DPAPI.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SettingsError {
    /// The Windows profile folders could not be determined.
    #[error("could not locate the app folders: {0}")]
    Dirs(String),
    #[error("settings file error: {0}")]
    Io(String),
    /// A settings, session or secrets file (or an edited value) did not deserialize or validate.
    #[error("settings could not be read: {0}")]
    Parse(String),
    #[error("could not protect or unprotect the API keys: {0}")]
    Dpapi(String),
    /// The file was written by a newer app. It is loaded read-only and never overwritten.
    #[error(
        "settings.json is version {found}, newer than this app supports (version {supported}); it is read-only"
    )]
    NewerVersion { found: u32, supported: u32 },
    #[error("could not migrate settings from version {from}: {msg}")]
    Migration { from: u32, msg: String },
}
