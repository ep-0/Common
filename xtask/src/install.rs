//! `cargo xtask install [--uninstall]` (DESIGN §3.1): builds and stages the exe (`dist`), copies it to
//! `%LOCALAPPDATA%\Programs\Common Desktop\Common.exe` and creates the per-user Start Menu shortcut
//! `%APPDATA%\Microsoft\Windows\Start Menu\Programs\Common.lnk` (PowerShell `WScript.Shell`, run by xtask, never
//! by the app). No admin rights, no installer; idempotent. `--uninstall` removes both; data and the library stay. Both
//! also remove a copy installed under an earlier product name: notes written in it would not reach this one.

use std::io;
use std::path::{Path, PathBuf};

use anyhow::{Context, bail};

use crate::dist::{self, EXE_NAME};

/// The shortcut's file name.
pub const SHORTCUT_NAME: &str = "Common.lnk";

/// The app's folder in `%LOCALAPPDATA%\Programs`. Not plain `Common`: that one is Windows' shared folder for the parts
/// programs have in common (`FOLDERID_UserProgramFilesCommon`).
const INSTALL_FOLDER: &str = "Common Desktop";

/// What earlier product names installed: the folder in `Programs`, the exe in it and the shortcut.
const EARLIER_NAMES: [(&str, &str, &str); 1] =
    [("CommonBook", "CommonBook.exe", "Common Book.lnk")];

fn env_dir(var: &str) -> anyhow::Result<PathBuf> {
    match std::env::var_os(var) {
        Some(v) if !v.is_empty() => Ok(PathBuf::from(v)),
        _ => bail!("{var} is not set (install is per-user and Windows-only)"),
    }
}

/// `%LOCALAPPDATA%\Programs\Common Desktop`.
///
/// # Errors
///
/// `LOCALAPPDATA` is not set.
pub fn install_dir() -> anyhow::Result<PathBuf> {
    Ok(env_dir("LOCALAPPDATA")?
        .join("Programs")
        .join(INSTALL_FOLDER))
}

/// `%APPDATA%\Microsoft\Windows\Start Menu\Programs\Common.lnk`.
///
/// # Errors
///
/// `APPDATA` is not set.
pub fn shortcut_path() -> anyhow::Result<PathBuf> {
    Ok(env_dir("APPDATA")?
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs")
        .join(SHORTCUT_NAME))
}

/// Builds and stages the exe with `dist` (so what is installed is always the current source, never an older staged
/// build) and installs it, (re)creating the shortcut.
///
/// While the app package does not exist there is nothing to stage; that is reported, not an error. A `root` that is
/// not a cargo workspace (no `Cargo.toml`, for example an unpacked `dist` folder) installs the exe already staged there.
///
/// # Errors
///
/// Building, staging, copying or creating the shortcut failed.
pub fn install(root: &Path) -> anyhow::Result<()> {
    let staged = if root.join("Cargo.toml").is_file() {
        match dist::run(root)? {
            Some(path) => path,
            None => {
                println!("install: nothing to install");
                return Ok(());
            }
        }
    } else {
        let staged = dist::staged_exe(root);
        if !staged.is_file() {
            println!(
                "install: nothing to install ({} is not a cargo workspace and has no staged {})",
                root.display(),
                staged.display()
            );
            return Ok(());
        }
        println!("install: using the staged {}", staged.display());
        staged
    };
    let dir = install_dir()?;
    let shortcut = shortcut_path()?;
    let exe = install_files(&staged, &dir, &shortcut)?;
    println!("install: installed {}", exe.display());
    println!("install: Start Menu shortcut {}", shortcut.display());
    for path in uninstall_earlier_names(&dir, &shortcut)? {
        println!(
            "install: removed {} (the app's earlier name)",
            path.display()
        );
    }
    Ok(())
}

/// Removes the installed exe, its folder if empty, and the shortcut; a missing file is not an error.
///
/// # Errors
///
/// A file exists but cannot be removed (for example the app is running).
pub fn uninstall() -> anyhow::Result<()> {
    let (dir, shortcut) = (install_dir()?, shortcut_path()?);
    let mut removed = uninstall_files(&dir, EXE_NAME, &shortcut)?;
    removed.extend(uninstall_earlier_names(&dir, &shortcut)?);
    if removed.is_empty() {
        println!("install: nothing to remove (Common is not installed)");
    }
    for path in removed {
        println!("install: removed {}", path.display());
    }
    println!("install: settings, data and the library are kept");
    Ok(())
}

/// Copies `staged` into `dir` as [`EXE_NAME`] and (re)creates the shortcut at `shortcut`; returns the installed exe.
fn install_files(staged: &Path, dir: &Path, shortcut: &Path) -> anyhow::Result<PathBuf> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let exe = dir.join(EXE_NAME);
    std::fs::copy(staged, &exe).with_context(|| {
        format!(
            "copying {} to {} (if Common is running, quit it and run install again)",
            staged.display(),
            exe.display()
        )
    })?;
    if let Some(parent) = shortcut.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating {}", parent.display()))?;
    }
    crate::cmd::run_env(
        dir,
        "powershell.exe",
        &[
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            SHORTCUT_SCRIPT,
        ],
        &[
            ("CB_SHORTCUT", shortcut.as_os_str()),
            ("CB_EXE", exe.as_os_str()),
            ("CB_DIR", dir.as_os_str()),
        ],
    )
    .context("creating the Start Menu shortcut with PowerShell (WScript.Shell)")?;
    if !shortcut.is_file() {
        bail!("PowerShell did not create {}", shortcut.display());
    }
    Ok(exe)
}

/// The PowerShell that (re)creates the shortcut (`CreateShortcut` + `Save` overwrites an existing one). The paths
/// arrive in environment variables (`CB_SHORTCUT`, `CB_EXE`, `CB_DIR`), never inside the script text, so no path can
/// end a string literal (PowerShell also treats the typographic quotes U+2018..U+201B as `'`) or inject code.
const SHORTCUT_SCRIPT: &str = "$ErrorActionPreference = 'Stop'; \
     $s = (New-Object -ComObject WScript.Shell).CreateShortcut($env:CB_SHORTCUT); \
     $s.TargetPath = $env:CB_EXE; $s.WorkingDirectory = $env:CB_DIR; $s.IconLocation = $env:CB_EXE + ',0'; \
     $s.Description = 'Common'; $s.Save()";

/// Removes what [`EARLIER_NAMES`] installed beside `dir` and `shortcut`; returns what was removed.
fn uninstall_earlier_names(dir: &Path, shortcut: &Path) -> anyhow::Result<Vec<PathBuf>> {
    let mut removed = Vec::new();
    for (folder, exe_name, link) in EARLIER_NAMES {
        removed.extend(uninstall_files(
            &dir.with_file_name(folder),
            exe_name,
            &shortcut.with_file_name(link),
        )?);
    }
    Ok(removed)
}

/// Removes `dir\<exe_name>`, `dir` if it is then empty, and `shortcut`; returns what was removed.
fn uninstall_files(dir: &Path, exe_name: &str, shortcut: &Path) -> anyhow::Result<Vec<PathBuf>> {
    let mut removed = Vec::new();
    let exe = dir.join(exe_name);
    if remove_file(&exe).with_context(|| {
        format!(
            "removing {} (if it is running, quit it and try again)",
            exe.display()
        )
    })? {
        removed.push(exe);
    }
    let empty = std::fs::read_dir(dir).is_ok_and(|mut entries| entries.next().is_none());
    if empty {
        std::fs::remove_dir(dir).with_context(|| format!("removing {}", dir.display()))?;
        removed.push(dir.to_path_buf());
    }
    if remove_file(shortcut).with_context(|| format!("removing {}", shortcut.display()))? {
        removed.push(shortcut.to_path_buf());
    }
    Ok(removed)
}

/// Removes a file; `Ok(false)` when it did not exist.
fn remove_file(path: &Path) -> io::Result<bool> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::TempTree;

    #[test]
    fn per_user_locations() {
        if std::env::var_os("LOCALAPPDATA").is_some() {
            assert!(install_dir().unwrap().ends_with("Programs/Common Desktop"));
        }
        if std::env::var_os("APPDATA").is_some() {
            assert!(
                shortcut_path()
                    .unwrap()
                    .ends_with("Microsoft/Windows/Start Menu/Programs/Common.lnk")
            );
        }
    }

    #[test]
    fn shortcut_script_takes_paths_from_the_environment() {
        for var in ["$env:CB_SHORTCUT", "$env:CB_EXE", "$env:CB_DIR"] {
            assert!(SHORTCUT_SCRIPT.contains(var), "{var}");
        }
        assert!(SHORTCUT_SCRIPT.contains("$s.IconLocation = $env:CB_EXE + ',0';"));
        assert!(SHORTCUT_SCRIPT.ends_with("$s.Save()"));
    }

    #[test]
    fn a_folder_without_a_workspace_installs_nothing_when_nothing_is_staged() {
        let t = TempTree::new("install", &[("readme.txt", "x")]);
        install(&t.0).unwrap();
    }

    #[test]
    fn uninstall_of_nothing_is_fine() {
        let t = TempTree::new("install", &[]);
        let removed = uninstall_files(
            &t.0.join("Programs/Common Desktop"),
            EXE_NAME,
            &t.0.join("Common.lnk"),
        )
        .unwrap();
        assert!(removed.is_empty());
    }

    #[test]
    fn uninstall_keeps_other_files() {
        let t = TempTree::new(
            "install",
            &[
                ("Programs/Common Desktop/Common.exe", "x"),
                ("Programs/Common Desktop/notes.txt", "keep"),
            ],
        );
        let dir = t.0.join("Programs/Common Desktop");
        let removed = uninstall_files(&dir, EXE_NAME, &t.0.join("Common.lnk")).unwrap();
        assert_eq!(removed, [dir.join(EXE_NAME)]);
        assert!(dir.join("notes.txt").is_file());
    }

    #[test]
    fn a_copy_under_the_earlier_name_is_removed_and_the_new_one_stays() {
        let t = TempTree::new(
            "install",
            &[
                ("Programs/CommonBook/CommonBook.exe", "old"),
                ("Programs/Common Desktop/Common.exe", "new"),
                ("Start/Common Book.lnk", "old"),
                ("Start/Common.lnk", "new"),
            ],
        );
        let dir = t.0.join("Programs").join(INSTALL_FOLDER);
        let shortcut = t.0.join("Start").join(SHORTCUT_NAME);
        assert_eq!(uninstall_earlier_names(&dir, &shortcut).unwrap().len(), 3);
        assert!(!t.0.join("Programs/CommonBook").exists());
        assert!(!t.0.join("Start/Common Book.lnk").exists());
        assert!(dir.join(EXE_NAME).is_file() && shortcut.is_file());
        assert!(uninstall_earlier_names(&dir, &shortcut).unwrap().is_empty());
    }

    /// Runs PowerShell's WScript.Shell into a temp folder (never the real Start Menu), through folders whose names
    /// PowerShell would misread inside a script: `'`, a typographic apostrophe, `$`, a backtick and spaces.
    #[cfg(windows)]
    #[test]
    fn install_and_uninstall_round_trip_in_a_temp_folder() {
        let t = TempTree::new("install", &[("dist/Common/Common.exe", "fake exe")]);
        let staged = t.0.join("dist/Common/Common.exe");
        let odd = "O'Brien O\u{2019}Neil $(x) `n";
        let dir = t.0.join(odd).join("Local/Programs/Common Desktop");
        let shortcut = t.0.join(odd).join("Roaming/Start Menu/Programs/Common.lnk");

        let exe = install_files(&staged, &dir, &shortcut).unwrap();
        assert_eq!(exe, dir.join(EXE_NAME));
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "fake exe");
        assert!(shortcut.is_file());
        // Idempotent: a second install overwrites both.
        std::fs::write(&staged, "new exe").unwrap();
        install_files(&staged, &dir, &shortcut).unwrap();
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "new exe");
        assert!(shortcut.is_file());

        let removed = uninstall_files(&dir, EXE_NAME, &shortcut).unwrap();
        assert_eq!(removed, [exe, dir.clone(), shortcut.clone()]);
        assert!(t.0.join(odd).is_dir());
        assert!(!dir.exists() && !shortcut.exists());
        assert!(
            uninstall_files(&dir, EXE_NAME, &shortcut)
                .unwrap()
                .is_empty()
        );
    }
}
