//! The MSVC linker check (DESIGN §3.3 linker note, §13): in Git Bash, `/usr/bin/link` (GNU coreutils) shadows MSVC's
//! `link.exe` and builds fail with `link: extra operand`.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// The first `link.exe` (or `link`) found on `path_var` (a `PATH` value), if any.
pub fn first_link_on_path(path_var: &OsStr) -> Option<PathBuf> {
    std::env::split_paths(path_var)
        .filter(|dir| !dir.as_os_str().is_empty())
        .find_map(|dir| {
            ["link.exe", "link"]
                .iter()
                .map(|name| dir.join(name))
                .find(|candidate| candidate.is_file())
        })
}

/// True when `link` looks like MSVC's linker (it lives under a Visual Studio `VC\Tools\MSVC` folder).
pub fn is_msvc_link(link: &Path) -> bool {
    let parts: Vec<String> = link
        .components()
        .map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase())
        .collect();
    parts
        .windows(3)
        .any(|w| w[0] == "vc" && w[1] == "tools" && w[2] == "msvc")
}

/// A warning to print when the first `link.exe` on the current `PATH` is not MSVC's; `None` when it is, or when there
/// is none (rustc then finds MSVC's through vswhere).
pub fn warning() -> Option<String> {
    if !cfg!(windows) {
        // Only the MSVC toolchain links with `link.exe`.
        return None;
    }
    let path = std::env::var_os("PATH")?;
    warning_for(&path)
}

fn warning_for(path_var: &OsStr) -> Option<String> {
    let link = first_link_on_path(path_var)?;
    if is_msvc_link(&link) {
        return None;
    }
    Some(format!(
        "warning: the first link.exe on PATH is {}, not MSVC's linker. If a build fails with `link: extra operand`, \
         build from PowerShell or a Developer PowerShell for VS, or put the MSVC tools first on PATH (DESIGN §3.3).",
        link.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::TempTree;

    #[test]
    fn recognises_msvc_paths() {
        assert!(is_msvc_link(Path::new(
            r"C:\Program Files\Microsoft Visual Studio\2022\BuildTools\VC\Tools\MSVC\14.44.35207\bin\Hostx64\x64\link.exe"
        )));
        assert!(is_msvc_link(Path::new(
            r"C:\Program Files (x86)\Microsoft Visual Studio\2019\Community\vc\tools\msvc\14.29\bin\HostX64\x64\link.exe"
        )));
        assert!(!is_msvc_link(Path::new(
            r"C:\Program Files\Git\usr\bin\link.exe"
        )));
        assert!(!is_msvc_link(Path::new("/usr/bin/link")));
    }

    #[test]
    fn finds_the_first_link_on_path_and_warns() {
        let t = TempTree::new(
            "linker",
            &[
                ("empty/readme.txt", ""),
                ("git/usr/bin/link.exe", ""),
                ("VS/VC/Tools/MSVC/14.44/bin/Hostx64/x64/link.exe", ""),
            ],
        );
        let gnu = t.0.join("git/usr/bin");
        let msvc = t.0.join("VS/VC/Tools/MSVC/14.44/bin/Hostx64/x64");
        let empty = t.0.join("empty");

        let shadowed = std::env::join_paths([&empty, &gnu, &msvc]).unwrap();
        assert_eq!(first_link_on_path(&shadowed), Some(gnu.join("link.exe")));
        let w = warning_for(&shadowed).unwrap();
        assert!(w.contains("not MSVC's linker"), "{w}");

        let good = std::env::join_paths([&msvc, &gnu]).unwrap();
        assert_eq!(first_link_on_path(&good), Some(msvc.join("link.exe")));
        assert_eq!(warning_for(&good), None);

        let none = std::env::join_paths([&empty]).unwrap();
        assert_eq!(first_link_on_path(&none), None);
        assert_eq!(warning_for(&none), None);
    }
}
