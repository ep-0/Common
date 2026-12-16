//! `AppDirs`: every folder the app uses (§5.2), from `directories::ProjectDirs::from("", "", "CommonBook")` and
//! `UserDirs::document_dir`.

use std::fs;
use std::path::{Path, PathBuf};

use directories::{ProjectDirs, UserDirs};

use crate::error::SettingsError;
use crate::json;

/// Name of the default library folder inside the user's Documents folder.
const LIBRARY_FOLDER: &str = "Common Book";

/// The app's folders (§5.2). Constructed with [`AppDirs::resolve`] in the app, or field by field (for example under a
/// temporary directory) in tests.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AppDirs {
    /// `%APPDATA%\CommonBook\config` (`ProjectDirs::config_dir`, roams): `settings.json`, `session.json`,
    /// `secrets.bin`, optional user `themes\` and `dict\`.
    pub config: PathBuf,
    /// `%LOCALAPPDATA%\CommonBook\data` (`ProjectDirs::data_local_dir`, not roamed): `commonbook.sqlite3`,
    /// `dict\user.dic`, `handoff\`, `crash\`.
    pub data: PathBuf,
    /// `data\logs`: daily app logs (7 kept) and the owned Ollama server's log.
    pub logs: PathBuf,
    /// `data\recovery`: `<doc-id>.md` journals and `<doc-id>.path` sidecars.
    pub recovery: PathBuf,
    /// `data\capture`: `journal.jsonl`, `draft.json`, `quarantine.jsonl`.
    pub capture: PathBuf,
    /// `data\backups`: daily, weekly and pre-migration database copies.
    pub backups: PathBuf,
    /// `data\cache`: the opt-in Gutenberg catalog.
    pub cache: PathBuf,
    /// `%USERPROFILE%\Documents\Common Book`: the default user-visible library (configurable in Settings).
    pub default_library: PathBuf,
}

impl AppDirs {
    /// Computes every path (no I/O). Fails with `SettingsError::Dirs` when Windows reports no profile folders.
    ///
    /// The Documents folder is the known folder (so a Documents folder redirected to OneDrive is honoured); if Windows
    /// reports none, `%USERPROFILE%\Documents` is used.
    pub fn resolve() -> Result<Self, SettingsError> {
        let project = ProjectDirs::from("", "", "CommonBook").ok_or_else(|| {
            SettingsError::Dirs("Windows reported no AppData folders for this user".into())
        })?;
        let user = UserDirs::new().ok_or_else(|| {
            SettingsError::Dirs("Windows reported no profile folder for this user".into())
        })?;
        let documents = match user.document_dir() {
            Some(dir) => dir.to_path_buf(),
            None => {
                let fallback = user.home_dir().join("Documents");
                tracing::warn!(
                    fallback = %fallback.display(),
                    "Windows reported no Documents folder; using the profile's Documents folder"
                );
                fallback
            }
        };
        Ok(Self::from_roots(
            project.config_dir(),
            project.data_local_dir(),
            &documents.join(LIBRARY_FOLDER),
        ))
    }

    /// Creates every folder that does not exist yet. Idempotent.
    ///
    /// The default library folder is created too, unless `settings.json` names another `library_dir`: a user who
    /// moved the library does not get an empty `Documents\Common Book` (possibly synced to OneDrive) back on every
    /// start. A configured library elsewhere is never created here (a missing drive or share must not be papered over
    /// with an empty folder); whoever opens the library reports it missing.
    pub fn ensure(&self) -> Result<(), SettingsError> {
        let library = (!self.library_is_elsewhere()).then_some(&self.default_library);
        for dir in [
            &self.config,
            &self.data,
            &self.logs,
            &self.recovery,
            &self.capture,
            &self.backups,
            &self.cache,
        ]
        .into_iter()
        .chain(library)
        {
            fs::create_dir_all(dir).map_err(|e| {
                SettingsError::Io(format!(
                    "could not create the folder {}: {e}",
                    dir.display()
                ))
            })?;
        }
        Ok(())
    }

    /// True when `config\settings.json` can be read and names a non-empty `library_dir` other than
    /// `default_library` (compared without regard to case or a trailing separator). Any doubt means false.
    fn library_is_elsewhere(&self) -> bool {
        let Ok(bytes) = fs::read(self.config.join("settings.json")) else {
            return false;
        };
        let Ok((value, _)) = json::parse_versioned(&bytes, "version") else {
            return false;
        };
        let Some(dir) = value.get("library_dir").and_then(|v| v.as_str()) else {
            return false;
        };
        let normalize = |p: &str| p.trim_end_matches(['\\', '/']).to_lowercase();
        !dir.is_empty() && normalize(dir) != normalize(&self.default_library.to_string_lossy())
    }

    /// The layout of §5.2 below a config folder, a local data folder and a library folder.
    pub(crate) fn from_roots(config: &Path, data: &Path, default_library: &Path) -> Self {
        Self {
            config: config.to_path_buf(),
            data: data.to_path_buf(),
            logs: data.join("logs"),
            recovery: data.join("recovery"),
            capture: data.join("capture"),
            backups: data.join("backups"),
            cache: data.join("cache"),
            default_library: default_library.to_path_buf(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_follows_the_on_disk_layout() {
        let dirs = AppDirs::resolve().expect("this test runs in a normal Windows user session");
        assert!(dirs.config.ends_with(r"CommonBook\config"), "{dirs:?}");
        assert!(dirs.data.ends_with(r"CommonBook\data"), "{dirs:?}");
        // Config roams (AppData\Roaming); data stays local (AppData\Local).
        assert_ne!(dirs.config.parent(), dirs.data.parent());
        for (dir, name) in [
            (&dirs.logs, "logs"),
            (&dirs.recovery, "recovery"),
            (&dirs.capture, "capture"),
            (&dirs.backups, "backups"),
            (&dirs.cache, "cache"),
        ] {
            assert_eq!(dir, &dirs.data.join(name));
        }
        assert!(dirs.default_library.ends_with("Common Book"));
        assert!(dirs.default_library.is_absolute());
        // resolve() does no I/O, so calling it twice gives the same answer.
        assert_eq!(AppDirs::resolve().expect("resolve"), dirs);
    }

    #[test]
    fn ensure_creates_every_folder_and_is_idempotent() {
        let root = tempfile::tempdir().expect("tempdir");
        let dirs = AppDirs::from_roots(
            &root.path().join("Roaming").join("config"),
            &root.path().join("Local").join("data"),
            &root.path().join("Documents").join("Common Book"),
        );
        dirs.ensure().expect("first ensure");
        dirs.ensure().expect("second ensure");
        for dir in [
            &dirs.config,
            &dirs.data,
            &dirs.logs,
            &dirs.recovery,
            &dirs.capture,
            &dirs.backups,
            &dirs.cache,
            &dirs.default_library,
        ] {
            assert!(dir.is_dir(), "{} was not created", dir.display());
        }
    }

    #[test]
    fn ensure_skips_the_default_library_when_another_is_configured() {
        let root = tempfile::tempdir().expect("tempdir");
        let dirs = AppDirs::from_roots(
            &root.path().join("config"),
            &root.path().join("data"),
            &root.path().join("Documents").join("Common Book"),
        );
        fs::create_dir_all(&dirs.config).expect("mkdir");
        let settings = dirs.config.join("settings.json");
        let elsewhere = root.path().join("D-drive").join("Notes");
        let write = |library: &Path| {
            let json = serde_json::json!({"version": 1, "library_dir": library});
            fs::write(&settings, json.to_string()).expect("write");
        };

        write(&elsewhere);
        dirs.ensure().expect("ensure");
        assert!(dirs.data.is_dir() && dirs.cache.is_dir());
        assert!(
            !dirs.default_library.exists(),
            "the default library is not created"
        );
        assert!(
            !elsewhere.exists(),
            "a configured library is never created here"
        );

        // The default library (any case, trailing separator) or an unreadable file: created as before.
        let mut spelled = dirs.default_library.to_string_lossy().to_uppercase();
        spelled.push('\\');
        write(Path::new(&spelled));
        dirs.ensure().expect("ensure");
        assert!(dirs.default_library.is_dir());
        fs::remove_dir(&dirs.default_library).expect("rmdir");
        fs::write(&settings, b"{ not json").expect("write");
        dirs.ensure().expect("ensure");
        assert!(dirs.default_library.is_dir());
    }

    #[test]
    fn ensure_reports_a_folder_it_cannot_create() {
        let root = tempfile::tempdir().expect("tempdir");
        let blocker = root.path().join("file");
        fs::write(&blocker, b"x").expect("write");
        let dirs = AppDirs::from_roots(
            &blocker.join("config"),
            &root.path().join("data"),
            root.path(),
        );
        let err = dirs.ensure().expect_err("a file is in the way");
        assert!(
            matches!(&err, SettingsError::Io(msg) if msg.contains("config")),
            "{err:?}"
        );
    }
}
