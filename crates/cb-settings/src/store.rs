//! `SettingsStore`: `settings.json`, `secrets.bin` and `session.json` in `AppDirs::config` (§4.3, §5.2).
//!
//! File rules shared by the three files:
//! - Every write goes through `fsx::atomic_write`, under one process-wide lock (writes are rare; the lock makes each
//!   read-check-backup-write sequence atomic within the process).
//! - Reads retry the transient sharing errors that `fsx` retries for writes (a scanner or sync client holding a file
//!   for a moment never turns into a failed load).
//! - A file from a newer app is never overwritten: `save` refuses with `NewerVersion`, and `save_session` and
//!   `save_secrets` with an error saying the file is left untouched.
//! - A save keeps what it does not understand: members of a same-version `settings.json` (or `secrets.bin`) that this
//!   build does not know, written by a newer build that added optional fields without a version bump, are carried
//!   over into the new file.
//! - A file that cannot be read is never silently destroyed: before a save replaces it, its bytes are copied to
//!   `<name>.unreadable.<ext>.bak` beside it. An older `settings.json` is copied to `settings.v{N}.json.bak` before it
//!   is first replaced, and a `settings.json` that the last `load_or_default` could not read (an I/O error) to
//!   `settings.unloaded.json.bak`, since the settings being saved then probably did not come from it.
//! - A backup never overwrites an earlier one: when the name is taken by different bytes, `-2`, `-3`, ... is added
//!   before the extension (`settings.unreadable-2.json.bak`); identical bytes are not copied twice.
//! - Reading repairs instead of discarding: a value that does not fit the model (wrong type, unknown enum variant from
//!   a newer app) or fails validation takes its recommended value, and the rest of the file is kept.

use std::cmp::Ordering;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{self, AtomicBool};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use cb_types::settings::{NetworkSettings, SETTINGS_VERSION, Secrets, SessionState, Settings};

use crate::dirs::AppDirs;
use crate::dpapi::{self, Wiped};
use crate::edit;
use crate::error::SettingsError;
use crate::fsx::{self, Retry};
use crate::json;
use crate::migrations::{self, session::SESSION_VERSION};
use crate::recommended;
use crate::validate;

const SETTINGS_FILE: &str = "settings.json";
const SESSION_FILE: &str = "session.json";
const SECRETS_FILE: &str = "secrets.bin";

/// Format of the JSON inside `secrets.bin` (`{"v": 1, "openalex_key": .., ..}`, then DPAPI-encrypted).
const SECRETS_VERSION: u32 = 1;

/// How many numbered backups of one kind are kept before a save refuses to go on (`name`, `name-2` .. `name-100`).
const MAX_BACKUPS: u32 = 100;

/// Serializes this process's writes to the config folder.
static WRITE_LOCK: Mutex<()> = Mutex::new(());

/// Reads and writes the files of `AppDirs::config`. Every write goes through `fsx::atomic_write`; never used on the UI
/// thread.
#[derive(Clone, Debug)]
pub struct SettingsStore {
    /// The app folders: `config` holds the files; `default_library` fills `recommended()`.
    dirs: AppDirs,
    /// Set when the last `load_or_default` found `settings.json` but could not read it (an I/O error, after retries);
    /// the next `save` then backs up the file it replaces. Shared by clones of the store.
    unread: Arc<AtomicBool>,
}

impl SettingsStore {
    /// A store over `dirs.config`. Does no I/O.
    #[must_use]
    pub fn new(dirs: &AppDirs) -> Self {
        Self {
            dirs: dirs.clone(),
            unread: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Reads settings.json as serde_json::Value; if "version" < SETTINGS_VERSION, copies the file to
    /// settings.v{N}.json.bak, applies migrations::step_{N}_to_{N+1} in order (pure Value -> Value functions, each with a
    /// fixture test), then deserializes with #[serde(default)] and saves. A newer version than supported loads read-only
    /// (Err(NewerVersion) is reported as a notice; save() refuses to overwrite it). Missing file -> recommended().
    ///
    /// Details:
    /// - A file with no `"version"` member is version 0 (written before the format was versioned).
    /// - A newer file loads read-only: the result holds the file's known fields and keeps the file's `version`
    ///   (greater than `SETTINGS_VERSION`), which is how the caller tells it is read-only and builds the notice
    ///   (`SettingsError::NewerVersion { found: s.version, supported: SETTINGS_VERSION }`); `save` refuses such
    ///   settings with that same error, and never overwrites a newer file on disk whatever it is given.
    /// - Values that do not fit (wrong type, unknown variant) or fail validation take their recommended values; the
    ///   rest of the file is kept. An empty `library_dir` becomes `default_library`; sources missing from
    ///   `network.sources` are added with their defaults.
    /// - If saving the migrated file fails, the migrated settings are still returned (the original file is intact and
    ///   is migrated again next time).
    /// - Reading retries sharing violations like `fsx` writes do (about 1.6 s at most).
    /// - Errors: `Parse` for a file that is not a JSON object with a numeric version (it is left as it is; the next
    ///   `save` first copies it to `settings.unreadable.json.bak`), `Migration`, `Io` (the file exists but could not be
    ///   read; the next `save` first copies it to `settings.unloaded.json.bak`, so settings saved in its place, such as
    ///   a fallback to `recommended()`, never destroy it).
    pub fn load_or_default(&self) -> Result<Settings, SettingsError> {
        self.unread.store(false, atomic::Ordering::SeqCst);
        let result = self.load_settings();
        if matches!(result, Err(SettingsError::Io(_))) {
            self.unread.store(true, atomic::Ordering::SeqCst);
        }
        result
    }

    /// `load_or_default` without the bookkeeping of a failed read.
    fn load_settings(&self) -> Result<Settings, SettingsError> {
        let path = self.path(SETTINGS_FILE);
        let Some(bytes) = read_if_exists(&path)? else {
            tracing::info!(file = %path.display(), "no settings file yet; using the recommended settings");
            return Ok(recommended(&self.dirs));
        };
        let (value, version) = json::parse_versioned(&bytes, "version")
            .map_err(|reason| SettingsError::Parse(format!("{SETTINGS_FILE} is {reason}")))?;
        match version.cmp(&SETTINGS_VERSION) {
            Ordering::Equal => self.settings_from(&value),
            Ordering::Greater => {
                tracing::warn!(
                    found = version,
                    supported = SETTINGS_VERSION,
                    "settings.json was written by a newer version of the app; it is used read-only"
                );
                self.settings_from(&value)
            }
            Ordering::Less => {
                let migrated = migrations::migrate_settings(value, version)?;
                let settings = self.settings_from(&migrated)?;
                match self.save(&settings) {
                    Ok(()) => tracing::info!(
                        from = version,
                        to = SETTINGS_VERSION,
                        "migrated settings.json; the original is kept as settings.v{version}.json.bak"
                    ),
                    Err(e) => tracing::warn!(
                        from = version,
                        error = %e,
                        "migrated settings.json in memory but could not save it; it will be migrated again next time"
                    ),
                }
                Ok(settings)
            }
        }
    }

    /// Writes settings.json with `fsx::atomic_write`. Refuses (`NewerVersion`) to overwrite a file from a newer app.
    ///
    /// Also refuses settings that were loaded read-only from a newer file (`s.version > SETTINGS_VERSION`). The file
    /// is written with `"version": SETTINGS_VERSION`, pretty-printed. Members of the file being replaced that this
    /// build does not know are kept when that file has the current version (not when it is older: a migration may have
    /// dropped them on purpose). An older file on disk is first copied to `settings.v{N}.json.bak`, an unreadable one
    /// to `settings.unreadable.json.bak`, and one that the last `load_or_default` failed to read (I/O error) to
    /// `settings.unloaded.json.bak`; backups are never overwritten (see the module docs).
    pub fn save(&self, s: &Settings) -> Result<(), SettingsError> {
        if s.version > SETTINGS_VERSION {
            return Err(SettingsError::NewerVersion {
                found: s.version,
                supported: SETTINGS_VERSION,
            });
        }
        let mut value = serde_json::to_value(s).map_err(|e| {
            SettingsError::Parse(format!("the settings could not be serialized: {e}"))
        })?;
        if let Some(root) = value.as_object_mut() {
            root.insert("version".into(), Value::from(SETTINGS_VERSION));
        }

        let path = self.path(SETTINGS_FILE);
        let _guard = write_lock();
        self.ensure_config_dir()?;
        if let Some(existing) = read_if_exists(&path)? {
            match json::parse_versioned(&existing, "version") {
                Ok((_, found)) if found > SETTINGS_VERSION => {
                    return Err(SettingsError::NewerVersion {
                        found,
                        supported: SETTINGS_VERSION,
                    });
                }
                Ok((_, found)) if found < SETTINGS_VERSION => {
                    self.write_backup(&format!("settings.v{found}"), ".json.bak", &existing)?;
                }
                Ok((old, _)) => {
                    if self.unread.load(atomic::Ordering::SeqCst) {
                        tracing::warn!(
                            "replacing a settings.json that could not be loaded; its bytes are kept in \
                             settings.unloaded.json.bak"
                        );
                        self.write_backup("settings.unloaded", ".json.bak", &existing)?;
                    }
                    let known = serde_json::to_value(edit::filled_recommended(&self.dirs))
                        .map_err(|e| {
                            SettingsError::Parse(format!(
                                "the settings could not be serialized: {e}"
                            ))
                        })?;
                    json::keep_unknown_members(&mut value, &old, &known);
                }
                Err(reason) => {
                    tracing::warn!(
                        %reason,
                        "replacing an unreadable settings.json; its bytes are kept in settings.unreadable.json.bak"
                    );
                    self.write_backup("settings.unreadable", ".json.bak", &existing)?;
                }
            }
        }
        let mut bytes = serde_json::to_vec_pretty(&value).map_err(|e| {
            SettingsError::Parse(format!("the settings could not be serialized: {e}"))
        })?;
        bytes.push(b'\n');
        write_file(&path, &bytes)?;
        self.unread.store(false, atomic::Ordering::SeqCst);
        Ok(())
    }

    /// Reads secrets.bin (DPAPI `CryptUnprotectData`, current user). A missing file gives empty `Secrets`.
    ///
    /// Errors: `Dpapi` when the blob cannot be decrypted (another Windows user or machine, or a damaged file), `Parse`
    /// when it decrypts to something else than the keys (the message never quotes the content). The file is left as
    /// it is; the next `save_secrets` first copies it to `secrets.unreadable.bin.bak`. Blank keys read as unset. A file
    /// from a newer app gives the keys this version knows, and `save_secrets` will not replace it.
    pub fn load_secrets(&self) -> Result<Secrets, SettingsError> {
        let path = self.path(SECRETS_FILE);
        let Some(cipher) = read_if_exists(&path)? else {
            return Ok(Secrets::default());
        };
        let plain = dpapi::unprotect(&cipher)?;
        let file = secrets_from_plain(&plain)?;
        if file.v > SECRETS_VERSION {
            tracing::info!(
                found = file.v,
                supported = SECRETS_VERSION,
                "secrets.bin was written by a newer version of the app; reading the keys this version knows"
            );
        }
        Ok(trimmed(file.keys))
    }

    /// Writes secrets.bin (DPAPI `CryptProtectData`, current user) with `fsx::atomic_write`.
    ///
    /// The plaintext (`{"v": 1, ...}`) only exists in a buffer that is wiped after encryption. Key values are never
    /// logged. A secrets.bin from a newer app is left untouched (`SettingsError::Io` says so); members of a
    /// same-version file that this build does not know (keys added by a newer build) are kept; an unreadable file is
    /// first copied to `secrets.unreadable.bin.bak`.
    pub fn save_secrets(&self, s: &Secrets) -> Result<(), SettingsError> {
        let path = self.path(SECRETS_FILE);
        let _guard = write_lock();
        self.ensure_config_dir()?;
        let mut unknown = Map::new();
        if let Some(existing) = read_if_exists(&path)? {
            match inspect_secrets(&existing) {
                OldSecrets::Readable { v, .. } if v > SECRETS_VERSION => {
                    return Err(SettingsError::Io(format!(
                        "{SECRETS_FILE} is version {v}, newer than this app supports (version \
                         {SECRETS_VERSION}); it is left untouched"
                    )));
                }
                OldSecrets::Readable { v, unknown: kept } if v == SECRETS_VERSION => unknown = kept,
                OldSecrets::Readable { .. } => {}
                OldSecrets::Unreadable => {
                    tracing::warn!(
                        "replacing an unreadable secrets.bin; its bytes are kept in secrets.unreadable.bin.bak"
                    );
                    self.write_backup("secrets.unreadable", ".bin.bak", &existing)?;
                }
            }
        }

        let plain = {
            // Sized up front so the serializer never reallocates (and leaves unwiped copies behind) for normal keys.
            let mut buf = Wiped(Vec::with_capacity(4096));
            serde_json::to_writer(
                &mut buf.0,
                &SecretsOut {
                    v: SECRETS_VERSION,
                    keys: s,
                    unknown: &unknown,
                },
            )
            .map_err(|_| SettingsError::Parse("the API keys could not be serialized".into()))?;
            buf
        };
        drop(unknown);
        let cipher = dpapi::protect(&plain.0)?;
        drop(plain);
        write_file(&path, &cipher)
    }

    /// Reads session.json (`{"v": 1, ...}`; see "Versioned files", §4.3). Older versions are migrated; a newer or
    /// unreadable file is left untouched and the default session is used.
    ///
    /// Only an I/O error other than "not found" is returned as an error; every other problem is logged and gives the
    /// default session (or, for single bad values, the default for that value). The result is consistent: `active` is
    /// a valid tab index (0 with no tabs), the sides are in order, `closed_stack` holds at most
    /// `SessionState::MAX_CLOSED` entries (the most recent, at the end), and non-finite sizes and scroll offsets are
    /// dropped.
    pub fn load_session(&self) -> Result<SessionState, SettingsError> {
        let path = self.path(SESSION_FILE);
        let Some(bytes) = read_if_exists(&path)? else {
            return Ok(SessionState::default());
        };
        let (value, version) = match json::parse_versioned(&bytes, "v") {
            Ok(parsed) => parsed,
            Err(reason) => {
                tracing::warn!(%reason, "session.json could not be read; starting with the default session");
                return Ok(SessionState::default());
            }
        };
        if version > SESSION_VERSION {
            tracing::warn!(
                found = version,
                supported = SESSION_VERSION,
                "session.json was written by a newer version of the app; it is left untouched and the default \
                 session is used"
            );
            return Ok(SessionState::default());
        }
        let mut value = match migrations::migrate_session(value, version) {
            Ok(value) => value,
            Err(e) => {
                tracing::warn!(error = %e, "session.json could not be migrated; starting with the default session");
                return Ok(SessionState::default());
            }
        };
        if let Some(root) = value.as_object_mut() {
            root.remove("v");
        }
        match json::lenient(&value, &SessionState::default()) {
            Ok((state, replaced)) => {
                if !replaced.is_empty() {
                    tracing::warn!(fields = ?replaced, "parts of session.json could not be read and were reset");
                }
                Ok(consistent(state))
            }
            Err(reason) => {
                tracing::warn!(%reason, "session.json could not be read; starting with the default session");
                Ok(SessionState::default())
            }
        }
    }

    /// Writes session.json (`{"v": 1, ...}`) with `fsx::atomic_write`.
    ///
    /// The state is written in the consistent form `load_session` returns. A session.json from a newer app is left
    /// untouched (`SettingsError::Io` says so), and an unreadable one is first copied to
    /// `session.unreadable.json.bak`.
    pub fn save_session(&self, s: &SessionState) -> Result<(), SettingsError> {
        let mut value = serde_json::to_value(consistent(s.clone())).map_err(|e| {
            SettingsError::Parse(format!("the session could not be serialized: {e}"))
        })?;
        if let Some(root) = value.as_object_mut() {
            root.insert("v".into(), Value::from(SESSION_VERSION));
        }
        let mut bytes = serde_json::to_vec(&value).map_err(|e| {
            SettingsError::Parse(format!("the session could not be serialized: {e}"))
        })?;
        bytes.push(b'\n');

        let path = self.path(SESSION_FILE);
        let _guard = write_lock();
        self.ensure_config_dir()?;
        if let Some(existing) = read_if_exists(&path)? {
            match json::parse_versioned(&existing, "v") {
                Ok((_, found)) if found > SESSION_VERSION => {
                    return Err(SettingsError::Io(format!(
                        "{SESSION_FILE} is version {found}, newer than this app supports (version \
                         {SESSION_VERSION}); it is left untouched"
                    )));
                }
                Ok(_) => {}
                Err(reason) => {
                    tracing::warn!(
                        %reason,
                        "replacing an unreadable session.json; its bytes are kept in session.unreadable.json.bak"
                    );
                    self.write_backup("session.unreadable", ".json.bak", &existing)?;
                }
            }
        }
        write_file(&path, &bytes)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dirs.config.join(name)
    }

    fn ensure_config_dir(&self) -> Result<(), SettingsError> {
        fs::create_dir_all(&self.dirs.config).map_err(|e| {
            SettingsError::Io(format!(
                "could not create the folder {}: {e}",
                self.dirs.config.display()
            ))
        })
    }

    /// Copies `bytes` (a file about to be replaced) to `<stem><ext>` in the config folder, never overwriting an earlier
    /// backup: when that name holds other bytes, the first free name of `<stem>-2<ext>` .. `<stem>-100<ext>` is used.
    /// Bytes already kept under one of those names are not copied again. Fails (and the caller does not replace the
    /// file) when every name is taken.
    fn write_backup(&self, stem: &str, ext: &str, bytes: &[u8]) -> Result<(), SettingsError> {
        for n in 1..=MAX_BACKUPS {
            let name = if n == 1 {
                format!("{stem}{ext}")
            } else {
                format!("{stem}-{n}{ext}")
            };
            let path = self.path(&name);
            match fs::read(&path) {
                Ok(kept) if kept == bytes => return Ok(()),
                // Taken by an earlier backup (or unreadable right now): never overwritten.
                Ok(_) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => return write_file(&path, bytes),
                Err(_) => {}
            }
        }
        Err(SettingsError::Io(format!(
            "{MAX_BACKUPS} backups named {stem}{ext} already exist in {}; remove old ones to save again",
            self.dirs.config.display()
        )))
    }

    /// Settings from a parsed file of the current (or a newer) format: lenient deserialization, then repairs.
    fn settings_from(&self, value: &Value) -> Result<Settings, SettingsError> {
        let base = recommended(&self.dirs);
        let (mut s, replaced) = json::lenient(value, &base)
            .map_err(|reason| SettingsError::Parse(format!("{SETTINGS_FILE} is {reason}")))?;
        if !replaced.is_empty() {
            tracing::warn!(
                fields = ?replaced,
                "some settings could not be read and use their recommended values"
            );
        }
        if s.library_dir.as_os_str().is_empty() {
            s.library_dir.clone_from(&self.dirs.default_library);
        }
        for (source, toggle) in NetworkSettings::default_sources() {
            s.network.sources.entry(source).or_insert(toggle);
        }
        let problems = validate::problems(&s);
        if problems.is_empty() {
            return Ok(s);
        }
        tracing::warn!(
            problems = %validate::describe(&problems),
            "some settings were invalid and use their recommended values"
        );
        let pointers: Vec<String> = problems.into_iter().map(|p| p.pointer).collect();
        Ok(match edit::reset_pointers(&s, &pointers, &self.dirs) {
            Some(repaired) => repaired,
            None => {
                tracing::warn!(
                    "the settings could not be repaired; using the recommended settings"
                );
                Settings {
                    version: s.version,
                    ..base
                }
            }
        })
    }
}

/// The JSON inside `secrets.bin`, as written.
#[derive(Serialize)]
struct SecretsOut<'a> {
    v: u32,
    #[serde(flatten)]
    keys: &'a Secrets,
    /// Members of the replaced file that this build does not know (never a name of `Secrets` or `v`).
    #[serde(flatten)]
    unknown: &'a Map<String, Value>,
}

/// What `save_secrets` finds in the `secrets.bin` it is about to replace.
enum OldSecrets {
    /// Decrypts to the keys JSON: its version and the members this build does not know.
    Readable { v: u32, unknown: Map<String, Value> },
    /// Cannot be decrypted (another Windows user, a damaged file) or holds something else.
    Unreadable,
}

/// Decrypts an existing `secrets.bin` to see whether it may be replaced and what must be carried over.
fn inspect_secrets(cipher: &[u8]) -> OldSecrets {
    let Ok(plain) = dpapi::unprotect(cipher) else {
        return OldSecrets::Unreadable;
    };
    let Ok(file) = secrets_from_plain(&plain) else {
        return OldSecrets::Unreadable;
    };
    let mut unknown: Map<String, Value> = serde_json::from_slice(&plain.0).unwrap_or_default();
    // The names `Secrets` serializes (every field: none is skipped) plus "v". If they cannot be listed, nothing is
    // carried over rather than risking a member written twice.
    match serde_json::to_value(Secrets::default()) {
        Ok(Value::Object(known)) => {
            unknown.remove("v");
            unknown.retain(|name, _| !known.contains_key(name));
        }
        _ => unknown.clear(),
    }
    OldSecrets::Readable { v: file.v, unknown }
}

/// The JSON inside `secrets.bin`, as read.
#[derive(Deserialize)]
struct SecretsIn {
    #[serde(default)]
    v: u32,
    #[serde(flatten)]
    keys: Secrets,
}

/// Parses decrypted `secrets.bin` content. The error never quotes the content (it may hold key values).
fn secrets_from_plain(plain: &Wiped) -> Result<SecretsIn, SettingsError> {
    serde_json::from_slice(&plain.0).map_err(|e| {
        SettingsError::Parse(format!(
            "{SECRETS_FILE} holds data this app cannot read (line {}, column {})",
            e.line(),
            e.column()
        ))
    })
}

/// Keys with surrounding blanks trimmed; blank keys unset (as `Secrets::apply` stores them).
fn trimmed(keys: Secrets) -> Secrets {
    let clean = |k: Option<String>| k.map(|k| k.trim().to_owned()).filter(|k| !k.is_empty());
    Secrets {
        openalex_key: clean(keys.openalex_key),
        semantic_scholar_key: clean(keys.semantic_scholar_key),
        core_key: clean(keys.core_key),
    }
}

/// `s` with sides that are in order and pages in front that there are (`SessionState::keep_tabs`), at most `MAX_CLOSED`
/// closed tabs (the most recent ones, at the end of the stack) and only finite, non-negative sizes and scroll offsets.
fn consistent(mut s: SessionState) -> SessionState {
    let excess = s
        .closed_stack
        .len()
        .saturating_sub(SessionState::MAX_CLOSED);
    s.closed_stack.drain(..excess);
    s.keep_tabs(|_| true);
    if s.panel_sizes.iter().any(|w| !w.is_finite() || *w < 0.0) {
        s.panel_sizes.clear();
    }
    for tab in s.tabs.iter_mut().chain(s.closed_stack.iter_mut()) {
        if !tab.scroll_y.is_finite() || tab.scroll_y < 0.0 {
            tab.scroll_y = 0.0;
        }
    }
    s
}

/// The file's bytes, or `None` if it does not exist. Sharing violations are retried as `fsx` retries them for writes.
fn read_if_exists(path: &Path) -> Result<Option<Vec<u8>>, SettingsError> {
    match fsx::read_with_retry(path, Retry::Standard) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(SettingsError::Io(format!(
            "could not read {}: {e}",
            path.display()
        ))),
    }
}

fn write_file(path: &Path, bytes: &[u8]) -> Result<(), SettingsError> {
    fsx::atomic_write(path, bytes)
        .map_err(|e| SettingsError::Io(format!("could not write {}: {e}", path.display())))
}

fn write_lock() -> MutexGuard<'static, ()> {
    WRITE_LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use cb_types::settings::TabState;

    use super::*;

    fn tab(n: usize) -> TabState {
        TabState {
            kind: "essay".into(),
            target: format!(r"C:\lib\{n}.md"),
            caret: n,
            scroll_y: 1.0,
            right: false,
        }
    }

    #[test]
    fn consistent_clamps_and_trims() {
        let s = consistent(SessionState {
            tabs: vec![
                tab(0),
                TabState {
                    scroll_y: f32::NAN,
                    ..tab(1)
                },
            ],
            active: 9,
            closed_stack: (0..25).map(tab).collect(),
            panel_sizes: vec![240.0, f32::INFINITY],
            ..SessionState::default()
        });
        assert_eq!(s.active, 1);
        assert_eq!(s.closed_stack.len(), SessionState::MAX_CLOSED);
        assert_eq!(
            s.closed_stack.first().map(|t| t.caret),
            Some(5),
            "the oldest are dropped"
        );
        assert_eq!(s.closed_stack.last().map(|t| t.caret), Some(24));
        assert!(s.panel_sizes.is_empty());
        assert!(s.tabs[1].scroll_y.abs() < f32::EPSILON);
        assert_eq!(consistent(SessionState::default()), SessionState::default());
        let s = consistent(SessionState {
            tabs: vec![
                TabState {
                    right: true,
                    ..tab(0)
                },
                tab(1),
            ],
            beside: Some(5),
            left_share: -2.0,
            ..SessionState::default()
        });
        assert_eq!(
            s.tabs.iter().map(|t| t.caret).collect::<Vec<_>>(),
            [1, 0],
            "the left side first"
        );
        assert_eq!((s.active, s.beside, s.left_share), (1, Some(0), 0.5));
    }

    fn temp_store() -> (tempfile::TempDir, SettingsStore, PathBuf) {
        let root = tempfile::tempdir().expect("tempdir");
        let dirs = AppDirs::from_roots(
            &root.path().join("config"),
            &root.path().join("data"),
            &root.path().join("Common"),
        );
        fs::create_dir_all(&dirs.config).expect("mkdir");
        let path = dirs.config.join(SECRETS_FILE);
        (root, SettingsStore::new(&dirs), path)
    }

    fn decrypted_json(path: &Path) -> Value {
        let plain = dpapi::unprotect(&fs::read(path).expect("read")).expect("unprotect");
        serde_json::from_slice(&plain.0).expect("json")
    }

    #[test]
    fn secrets_from_a_newer_app_are_read_but_never_replaced() {
        let (_root, store, path) = temp_store();
        let cipher = dpapi::protect(br#"{"v":2,"openalex_key":"oa-1","ncbi_key":"future-key"}"#)
            .expect("protect");
        fs::write(&path, &cipher).expect("write");

        let mut keys = store.load_secrets().expect("the known keys load");
        assert_eq!(keys.openalex_key.as_deref(), Some("oa-1"));
        keys.core_key = Some("core-1".into());
        let err = store.save_secrets(&keys).expect_err("refused");
        assert!(
            matches!(&err, SettingsError::Io(msg) if msg.contains("version 2") && msg.contains("left untouched")),
            "{err:?}"
        );
        assert!(!format!("{err:?}").contains("oa-1"), "no key in the error");
        assert_eq!(fs::read(&path).expect("read"), cipher);
    }

    #[test]
    fn same_version_secrets_keep_the_keys_this_build_does_not_know() {
        let (_root, store, path) = temp_store();
        let cipher = dpapi::protect(
            br#"{"v":1,"openalex_key":"oa-1","core_key":"old-core","ncbi_key":"future-key"}"#,
        )
        .expect("protect");
        fs::write(&path, &cipher).expect("write");

        let mut keys = store.load_secrets().expect("load");
        keys.core_key = Some("core-2".into());
        keys.openalex_key = None;
        store.save_secrets(&keys).expect("save");
        assert_eq!(
            decrypted_json(&path),
            serde_json::json!({
                "v": 1, "openalex_key": null, "semantic_scholar_key": null, "core_key": "core-2",
                "ncbi_key": "future-key"
            }),
            "known keys take the saved values (a cleared key stays cleared); the unknown key is kept"
        );
        assert_eq!(store.load_secrets().expect("reload"), keys);
    }

    #[test]
    fn backups_are_numbered_and_never_overwritten() {
        let (_root, store, _) = temp_store();
        let config = store.dirs.config.clone();
        store
            .write_backup("x.unreadable", ".json.bak", b"one")
            .expect("first");
        store
            .write_backup("x.unreadable", ".json.bak", b"two")
            .expect("second");
        store
            .write_backup("x.unreadable", ".json.bak", b"one")
            .expect("same bytes");
        store
            .write_backup("x.unreadable", ".json.bak", b"three")
            .expect("third");
        let read = |name: &str| fs::read(config.join(name)).expect(name);
        assert_eq!(read("x.unreadable.json.bak"), b"one");
        assert_eq!(read("x.unreadable-2.json.bak"), b"two");
        assert_eq!(read("x.unreadable-3.json.bak"), b"three");
        assert!(!config.join("x.unreadable-4.json.bak").exists());

        for n in 4..=MAX_BACKUPS {
            fs::write(
                config.join(format!("x.unreadable-{n}.json.bak")),
                n.to_string(),
            )
            .expect("fill");
        }
        let err = store
            .write_backup("x.unreadable", ".json.bak", b"one more")
            .expect_err("every name is taken");
        assert!(matches!(err, SettingsError::Io(_)), "{err:?}");
    }

    #[test]
    fn trimmed_unsets_blank_keys() {
        let keys = trimmed(Secrets {
            openalex_key: Some("  k ".into()),
            semantic_scholar_key: Some("   ".into()),
            core_key: None,
        });
        assert_eq!(keys.openalex_key.as_deref(), Some("k"));
        assert_eq!(keys.semantic_scholar_key, None);
    }
}
