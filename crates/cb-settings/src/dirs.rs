//! `AppDirs`: every folder the app uses (§5.2), from `directories::ProjectDirs::from("", "", APP_NAME)` and
//! `UserDirs::document_dir`, and the folders earlier product names used ([`AppDirs::previous`]).

use std::fs;
use std::path::{Path, PathBuf};

use cb_types::APP_NAME;
use directories::{ProjectDirs, UserDirs};

use crate::error::SettingsError;
use crate::json;

/// AppData folders used under earlier product names, newest first. `cb_core::adopt_previous` copies the notes from them
/// on the first start under the current name and never changes them.
const PREVIOUS_DATA_FOLDERS: [&str; 1] = ["CommonBook"];

/// Default library folders used under earlier product names, newest first. One that exists stays the default: the
/// essays are the user's own files, and recent files, drafts and recovery journals refer to them by full path.
const PREVIOUS_LIBRARY_FOLDERS: [&str; 1] = ["Common Book"];

/// The app's folders (§5.2). Constructed with [`AppDirs::resolve`] in the app, or field by field (for example under a
/// temporary directory) in tests.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AppDirs {
    /// `%APPDATA%\Common\config` (`ProjectDirs::config_dir`, roams): `settings.json`, `session.json`,
    /// `secrets.bin`, `user.dic` (the words the speller has learned).
    pub config: PathBuf,
    /// `%LOCALAPPDATA%\Common\data` (`ProjectDirs::data_local_dir`, not roamed): `commonbook.sqlite3`,
    /// `crash\` and the folders below.
    pub data: PathBuf,
    /// `data\logs`: daily app logs (7 kept) and the owned Ollama server's log.
    pub logs: PathBuf,
    /// `data\recovery`: `<doc-id>.md` journals and `<doc-id>.path` sidecars.
    pub recovery: PathBuf,
    /// `data\capture`: `journal.jsonl`, `draft.json`, `quarantine.jsonl`.
    pub capture: PathBuf,
    /// `data\backups`: daily, weekly and pre-migration database copies.
    pub backups: PathBuf,
    /// `data\cache`: what printing needs, and the words read from scanned books.
    pub cache: PathBuf,
    /// `%USERPROFILE%\Documents\Common`: the default user-visible library (configurable in Settings). It stays
    /// `Documents\Common Book` for people who have that folder from the product's earlier name.
    pub default_library: PathBuf,
}

impl AppDirs {
    /// Computes every path (the only I/O is a look for an earlier library folder). Fails with `SettingsError::Dirs` when
    /// Windows reports no profile folders.
    ///
    /// The Documents folder is the known folder (so a Documents folder redirected to OneDrive is honoured); if Windows
    /// reports none, `%USERPROFILE%\Documents` is used.
    pub fn resolve() -> Result<Self, SettingsError> {
        Self::for_folder(APP_NAME)
    }

    /// The folders this app used under its earlier names, newest first (they may not exist).
    pub fn previous() -> Result<Vec<Self>, SettingsError> {
        PREVIOUS_DATA_FOLDERS
            .into_iter()
            .map(Self::for_folder)
            .collect()
    }

    /// The same layout below `root` instead of the user's profile (`Roaming`, `Local` and `Documents` in it), for trying
    /// the app on a copy of someone's data: this app's folders, then the ones of its earlier names.
    #[must_use]
    pub fn under(root: &Path) -> (Self, Vec<Self>) {
        let at = |folder: &str| {
            Self::from_roots(
                &root.join("Roaming").join(folder).join("config"),
                &root.join("Local").join(folder).join("data"),
                &default_library_in(&root.join("Documents")),
            )
        };
        (
            at(APP_NAME),
            PREVIOUS_DATA_FOLDERS.into_iter().map(at).collect(),
        )
    }

    fn for_folder(folder: &str) -> Result<Self, SettingsError> {
        let project = ProjectDirs::from("", "", folder).ok_or_else(|| {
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
            &default_library_in(&documents),
        ))
    }

    /// Creates every folder that does not exist yet. Idempotent.
    ///
    /// The default library folder is created too, unless `settings.json` names another `library_dir`: a user who
    /// moved the library does not get an empty `Documents\Common` (possibly synced to OneDrive) back on every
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

/// `Documents\Common`, or the library folder of an earlier product name when there is one.
fn default_library_in(documents: &Path) -> PathBuf {
    PREVIOUS_LIBRARY_FOLDERS
        .into_iter()
        .map(|folder| documents.join(folder))
        .find(|dir| dir.is_dir())
        .unwrap_or_else(|| documents.join(APP_NAME))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_follows_the_on_disk_layout() {
        let dirs = AppDirs::resolve().expect("this test runs in a normal Windows user session");
        assert!(dirs.config.ends_with(r"Common\config"), "{dirs:?}");
        assert!(dirs.data.ends_with(r"Common\data"), "{dirs:?}");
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
        // "Common Book" on a PC that has that folder from the earlier name.
        assert!(
            dirs.default_library.ends_with("Common")
                || dirs.default_library.ends_with("Common Book")
        );
        assert!(dirs.default_library.is_absolute());
        assert_eq!(AppDirs::resolve().expect("resolve"), dirs);

        let previous = AppDirs::previous().expect("previous");
        assert_eq!(previous.len(), 1);
        assert!(previous[0].config.ends_with(r"CommonBook\config"));
        assert!(previous[0].data.ends_with(r"CommonBook\data"));
        assert_eq!(previous[0].default_library, dirs.default_library);
    }

    #[test]
    fn an_existing_library_of_the_earlier_name_stays_the_default() {
        let root = tempfile::tempdir().expect("tempdir");
        let documents = root.path().join("Documents");
        let (dirs, _) = AppDirs::under(root.path());
        assert_eq!(dirs.default_library, documents.join("Common"));

        fs::create_dir_all(documents.join("Common Book")).expect("mkdir");
        let (dirs, previous) = AppDirs::under(root.path());
        assert_eq!(dirs.default_library, documents.join("Common Book"));
        assert_eq!(previous[0].default_library, dirs.default_library);
        // ...even when someone also has a folder called "Common".
        fs::create_dir_all(documents.join("Common")).expect("mkdir");
        assert_eq!(
            AppDirs::under(root.path()).0.default_library,
            documents.join("Common Book")
        );
    }

    #[test]
    fn ensure_creates_every_folder_and_is_idempotent() {
        let root = tempfile::tempdir().expect("tempdir");
        let dirs = AppDirs::from_roots(
            &root.path().join("Roaming").join("config"),
            &root.path().join("Local").join("data"),
            &root.path().join("Documents").join("Common"),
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
            &root.path().join("Documents").join("Common"),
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
