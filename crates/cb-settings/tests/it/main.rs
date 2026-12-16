//! Integration tests of cb-settings (one test binary; DESIGN §12 "cb-settings" and the §13 `settings` acceptance).

mod edit_flow;
mod fsx_files;
mod project_url;
mod secrets;
mod session;
mod settings_file;

use std::path::Path;

use cb_settings::AppDirs;
use tempfile::TempDir;

/// App folders under a fresh temporary directory (config, data, library), nothing created yet.
pub fn temp_dirs() -> (TempDir, AppDirs) {
    let root = tempfile::tempdir().expect("tempdir");
    let dirs = dirs_under(root.path());
    (root, dirs)
}

pub fn dirs_under(root: &Path) -> AppDirs {
    let data = root.join("Local").join("CommonBook").join("data");
    AppDirs {
        config: root.join("Roaming").join("CommonBook").join("config"),
        logs: data.join("logs"),
        recovery: data.join("recovery"),
        capture: data.join("capture"),
        backups: data.join("backups"),
        cache: data.join("cache"),
        data,
        default_library: root.join("Documents").join("Common Book"),
    }
}

/// Names of the files in `dir`, sorted.
pub fn file_names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}
