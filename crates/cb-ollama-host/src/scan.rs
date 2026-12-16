//! [`SystemScan`]: the real [`ProcessScan`] (sysinfo process list, registry, PATH, the tray's `db.sqlite` read-only,
//! loopback port checks). It never starts anything.

use std::ffi::{OsStr, OsString};
use std::fmt::Write as _;
use std::net::TcpListener;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};

use crate::spawn::OLLAMA_EXE;
use crate::{ModelsDirHint, ProcessScan};

/// The Ollama tray app (its reapServers kills other `serve` processes).
const TRAY_EXE: &str = "ollama app.exe";
/// The Ollama installer (an update in progress).
const INSTALLER_EXE: &str = "OllamaSetup.exe";
/// At most this many values per column are looked at in the tray's database.
const TRAY_DB_ROW_LIMIT: usize = 1000;

/// The real [`ProcessScan`].
///
/// Additive (not in §4.6, which names it only as `HostDeps::real`'s scanner): public for the gated Windows
/// integration test and for diagnostics.
#[derive(Debug, Default)]
pub struct SystemScan {
    _priv: (),
}

impl SystemScan {
    pub fn new() -> Self {
        Self::default()
    }
}

impl ProcessScan for SystemScan {
    fn tray_running(&self) -> bool {
        process_running(TRAY_EXE)
    }

    fn tray_installed(&self) -> bool {
        self.locate_exe(None)
            .is_some_and(|exe| exe.with_file_name(TRAY_EXE).is_file())
    }

    fn installer_running(&self) -> bool {
        process_running(INSTALLER_EXE)
    }

    fn locate_exe(&self, override_: Option<&Path>) -> Option<PathBuf> {
        if let Some(path) = override_ {
            let candidate = if path.is_dir() {
                path.join(OLLAMA_EXE)
            } else {
                path.to_path_buf()
            };
            if candidate.is_file() {
                return Some(candidate);
            }
            tracing::warn!(
                path = %path.display(),
                "the configured ollama.exe does not exist; looking in the usual places"
            );
        }
        let local = std::env::var_os("LOCALAPPDATA").map(|dir| {
            PathBuf::from(dir)
                .join("Programs")
                .join("Ollama")
                .join(OLLAMA_EXE)
        });
        let registry = install_location().map(|dir| dir.join(OLLAMA_EXE));
        let on_path = std::env::var_os("PATH").and_then(|path| find_on_path(&path));
        [local, registry, on_path]
            .into_iter()
            .flatten()
            .find(|candidate| candidate.is_file())
    }

    fn models_dir_hint(&self) -> ModelsDirHint {
        let tray_db = std::env::var_os("LOCALAPPDATA")
            .map(|dir| PathBuf::from(dir).join("Ollama").join("db.sqlite"));
        let default_models = std::env::var_os("USERPROFILE")
            .map(|home| PathBuf::from(home).join(".ollama").join("models"));
        models_dir_hint_from(
            std::env::var_os("OLLAMA_MODELS"),
            tray_db.as_deref(),
            default_models.as_deref(),
        )
    }

    fn port_free(&self, bind: &str) -> bool {
        TcpListener::bind(bind).is_ok()
    }

    fn free_loopback_port(&self) -> Option<u16> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).ok()?;
        listener.local_addr().ok().map(|addr| addr.port())
    }
}

/// Whether a process with this executable name (any case) is running.
fn process_running(exe_name: &str) -> bool {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};

    let Ok(mut system) = System::new() else {
        tracing::warn!("cannot list processes; assuming {exe_name} is not running");
        return false;
    };
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    system
        .processes()
        .values()
        .any(|p| same_name(p.name(), exe_name))
}

fn same_name(name: &OsStr, wanted: &str) -> bool {
    name.to_str()
        .is_some_and(|n| n.eq_ignore_ascii_case(wanted))
}

#[cfg(windows)]
fn install_location() -> Option<PathBuf> {
    crate::registry::ollama_install_location()
}

#[cfg(not(windows))]
fn install_location() -> Option<PathBuf> {
    None
}

/// The first `ollama.exe` in a PATH-style list. Relative entries (`.`, `bin`) are skipped: they resolve against the
/// current folder, which for an app opened through a file association is the document's folder.
fn find_on_path(path: &OsStr) -> Option<PathBuf> {
    std::env::split_paths(path)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(OLLAMA_EXE))
        .find(|candidate| candidate.is_file())
}

/// The decision of [`ProcessScan::models_dir_hint`] from its inputs: the user-level `OLLAMA_MODELS`, the tray's
/// database and the default models folder (`%USERPROFILE%\.ollama\models`).
fn models_dir_hint_from(
    env_models: Option<OsString>,
    tray_db: Option<&Path>,
    default_models: Option<&Path>,
) -> ModelsDirHint {
    if let Some(dir) = env_models.filter(|v| !v.is_empty()) {
        return ModelsDirHint::EnvVar(PathBuf::from(dir));
    }
    if let Some(dir) = tray_db
        .filter(|db| db.is_file())
        .and_then(tray_db_models_dir)
    {
        let is_default = default_models.is_some_and(|d| same_dir(d, &dir));
        if !is_default {
            return ModelsDirHint::TrayCustom(dir);
        }
    }
    let has_models = default_models.is_some_and(|dir| {
        std::fs::read_dir(dir.join("manifests"))
            .map(|mut entries| entries.next().is_some())
            .unwrap_or(false)
    });
    ModelsDirHint::Default { has_models }
}

/// Two spellings of one folder (case and trailing separators ignored).
fn same_dir(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        p.to_string_lossy()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_lowercase()
    };
    norm(a) == norm(b)
}

/// The custom models folder the tray stores in its `db.sqlite`: opened read-only and immutable (never locks or
/// writes), schema-agnostic: every text value of every column whose name contains "model" is tried as a folder, and
/// the first existing one with a `manifests\` subfolder wins.
fn tray_db_models_dir(db: &Path) -> Option<PathBuf> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY
        | OpenFlags::SQLITE_OPEN_URI
        | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = match Connection::open_with_flags(sqlite_immutable_uri(db), flags) {
        Ok(conn) => conn,
        Err(err) => {
            tracing::debug!(%err, "cannot open the Ollama app's settings database");
            return None;
        }
    };
    let tables: Vec<String> =
        query_strings(&conn, "SELECT name FROM sqlite_master WHERE type = 'table'");
    for table in tables {
        let columns: Vec<String> = query_strings(
            &conn,
            &format!(
                "SELECT name FROM pragma_table_info({})",
                quote_literal(&table)
            ),
        );
        for column in columns
            .iter()
            .filter(|c| c.to_ascii_lowercase().contains("model"))
        {
            let sql = format!(
                "SELECT {col} FROM {table} WHERE typeof({col}) = 'text' LIMIT {TRAY_DB_ROW_LIMIT}",
                col = quote_ident(column),
                table = quote_ident(&table),
            );
            for value in query_strings(&conn, &sql) {
                let dir = PathBuf::from(value.trim());
                if !dir.as_os_str().is_empty() && dir.join("manifests").is_dir() {
                    return Some(dir);
                }
            }
        }
    }
    None
}

/// Runs a query whose first column is text; errors yield nothing.
fn query_strings(conn: &Connection, sql: &str) -> Vec<String> {
    let Ok(mut stmt) = conn.prepare(sql) else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map([], |row| row.get::<_, String>(0)) else {
        return Vec::new();
    };
    rows.filter_map(Result::ok).collect()
}

fn quote_ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn quote_literal(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

/// `file:///C:/path%20with%20spaces/db.sqlite?mode=ro&immutable=1`.
fn sqlite_immutable_uri(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    let mut encoded = String::with_capacity(raw.len() + 16);
    for byte in raw.bytes() {
        let keep =
            byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b':' | b'-' | b'_' | b'.' | b'~');
        if keep {
            encoded.push(char::from(byte));
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    let slash = if encoded.starts_with('/') { "" } else { "/" };
    format!("file://{slash}{encoded}?mode=ro&immutable=1")
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn models_folder(root: &Path, name: &str) -> PathBuf {
        let dir = root.join(name);
        fs::create_dir_all(dir.join("manifests")).unwrap();
        dir
    }

    fn tray_db(path: &Path, rows: &[(&str, &str)]) {
        let conn = Connection::open(path).unwrap();
        conn.execute_batch(
            "CREATE TABLE settings (id INTEGER PRIMARY KEY, expose INTEGER, models_dir TEXT, browser TEXT);
             CREATE TABLE other (\"Model Path\" TEXT, note TEXT);",
        )
        .unwrap();
        for (table, value) in rows {
            let sql = match *table {
                "settings" => {
                    "INSERT INTO settings (expose, models_dir, browser) VALUES (0, ?1, 'x')"
                }
                _ => "INSERT INTO other (\"Model Path\", note) VALUES (?1, 'n')",
            };
            conn.execute(sql, [value]).unwrap();
        }
    }

    #[test]
    fn env_var_wins() {
        let dir = tempfile::tempdir().unwrap();
        let hint = models_dir_hint_from(Some("D:\\models".into()), None, Some(dir.path()));
        assert_eq!(hint, ModelsDirHint::EnvVar(PathBuf::from("D:\\models")));
        // An empty variable counts as unset.
        let hint = models_dir_hint_from(Some(OsString::new()), None, None);
        assert_eq!(hint, ModelsDirHint::Default { has_models: false });
    }

    #[test]
    fn tray_custom_folder_is_found_schema_agnostically() {
        let root = tempfile::Builder::new()
            .prefix("tray db ")
            .tempdir()
            .unwrap();
        let custom = models_folder(root.path(), "My Models");
        let db = root.path().join("db.sqlite");
        tray_db(
            &db,
            &[
                ("settings", "C:\\does\\not\\exist"),
                ("other", custom.to_str().unwrap()),
            ],
        );
        assert_eq!(tray_db_models_dir(&db), Some(custom.clone()));
        let default = root.path().join("default-models");
        assert_eq!(
            models_dir_hint_from(None, Some(&db), Some(&default)),
            ModelsDirHint::TrayCustom(custom)
        );
    }

    #[test]
    fn a_folder_without_manifests_is_ignored() {
        let root = tempfile::tempdir().unwrap();
        let bare = root.path().join("bare");
        fs::create_dir_all(&bare).unwrap();
        let db = root.path().join("db.sqlite");
        tray_db(&db, &[("settings", bare.to_str().unwrap())]);
        assert_eq!(tray_db_models_dir(&db), None);
    }

    #[test]
    fn the_tray_naming_the_default_folder_is_not_custom() {
        let root = tempfile::tempdir().unwrap();
        let default = models_folder(root.path(), "models");
        fs::write(default.join("manifests").join("registry.ollama.ai"), b"").unwrap();
        let db = root.path().join("db.sqlite");
        let with_separator = format!("{}\\", default.display());
        tray_db(&db, &[("settings", with_separator.as_str())]);
        assert_eq!(
            models_dir_hint_from(None, Some(&db), Some(&default)),
            ModelsDirHint::Default { has_models: true }
        );
    }

    #[test]
    fn default_folder_reports_whether_it_has_models() {
        let root = tempfile::tempdir().unwrap();
        let default = models_folder(root.path(), "models");
        assert_eq!(
            models_dir_hint_from(None, None, Some(&default)),
            ModelsDirHint::Default { has_models: false }
        );
        fs::create_dir_all(default.join("manifests").join("registry.ollama.ai")).unwrap();
        assert_eq!(
            models_dir_hint_from(None, None, Some(&default)),
            ModelsDirHint::Default { has_models: true }
        );
        let missing = root.path().join("missing");
        assert_eq!(
            models_dir_hint_from(None, Some(&root.path().join("no.sqlite")), Some(&missing)),
            ModelsDirHint::Default { has_models: false }
        );
    }

    #[test]
    fn a_corrupt_tray_db_is_ignored() {
        let root = tempfile::tempdir().unwrap();
        let db = root.path().join("db.sqlite");
        fs::write(&db, b"not a database at all").unwrap();
        assert_eq!(tray_db_models_dir(&db), None);
    }

    #[test]
    fn immutable_uri_encodes_the_path() {
        assert_eq!(
            sqlite_immutable_uri(Path::new(r"C:\Users\Jo Doe\AppData\Local\Ollama\db.sqlite")),
            "file:///C:/Users/Jo%20Doe/AppData/Local/Ollama/db.sqlite?mode=ro&immutable=1"
        );
        assert_eq!(
            sqlite_immutable_uri(Path::new(r"C:\a#b?c%d\é.sqlite")),
            "file:///C:/a%23b%3Fc%25d/%C3%A9.sqlite?mode=ro&immutable=1"
        );
    }

    #[test]
    fn exe_on_path() {
        let root = tempfile::tempdir().unwrap();
        let empty = root.path().join("empty");
        let bin = root.path().join("bin");
        fs::create_dir_all(&empty).unwrap();
        fs::create_dir_all(&bin).unwrap();
        fs::write(bin.join(OLLAMA_EXE), b"").unwrap();
        let path = std::env::join_paths([empty.as_path(), bin.as_path()]).unwrap();
        assert_eq!(find_on_path(&path), Some(bin.join(OLLAMA_EXE)));
        let path = std::env::join_paths([empty.as_path()]).unwrap();
        assert_eq!(find_on_path(&path), None);
    }

    #[test]
    fn relative_path_entries_are_skipped() {
        let root = tempfile::tempdir().unwrap();
        let bin = root.path().join("bin");
        fs::create_dir_all(&bin).unwrap();
        fs::write(bin.join(OLLAMA_EXE), b"").unwrap();
        // "." and a relative folder would resolve against the current folder; only absolute entries count.
        let path = std::env::join_paths([Path::new("."), Path::new("bin")]).unwrap();
        assert_eq!(find_on_path(&path), None);
        let path = std::env::join_paths([Path::new("."), bin.as_path()]).unwrap();
        assert_eq!(find_on_path(&path), Some(bin.join(OLLAMA_EXE)));
    }

    #[test]
    fn override_is_used_when_it_exists() {
        let root = tempfile::tempdir().unwrap();
        let exe = root.path().join(OLLAMA_EXE);
        fs::write(&exe, b"").unwrap();
        let scan = SystemScan::new();
        assert_eq!(scan.locate_exe(Some(&exe)), Some(exe.clone()));
        assert_eq!(scan.locate_exe(Some(root.path())), Some(exe));
    }

    #[test]
    fn ports() {
        let scan = SystemScan::new();
        let held = TcpListener::bind("127.0.0.1:0").unwrap();
        let bind = held.local_addr().unwrap().to_string();
        assert!(!scan.port_free(&bind));
        drop(held);
        let port = scan.free_loopback_port().unwrap();
        assert_ne!(port, 0);
        assert!(scan.port_free(&format!("127.0.0.1:{port}")));
    }

    #[test]
    fn process_scan_never_panics() {
        let scan = SystemScan::new();
        let _ = scan.tray_running();
        let _ = scan.installer_running();
        let _ = scan.tray_installed();
        let _ = scan.models_dir_hint();
        assert!(!process_running(
            "certainly-not-running-commonbook-test.exe"
        ));
    }
}
