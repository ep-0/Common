//! `cargo xtask dist` (DESIGN §3.1): `cargo build --release --locked -p common`, then stage the exe as
//! `dist\Common\Common.exe` (one self-contained file: themes, dictionaries and icons are embedded).
//! The app package arrives with the UI redesign; until then `dist` reports that it does not exist.

use std::path::{Path, PathBuf};

use anyhow::{Context, bail};

use crate::metadata::{Metadata, Package};

/// The app package.
pub const APP_PACKAGE: &str = "common";
/// The staged file name.
pub const EXE_NAME: &str = "Common.exe";
/// The staging folder, relative to the workspace root.
pub const DIST_DIR: &str = "dist/Common";

/// The staged exe, `<root>\dist\Common\Common.exe`.
pub fn staged_exe(root: &Path) -> PathBuf {
    root.join(DIST_DIR).join(EXE_NAME)
}

/// The app's binary target: the one named like the package, else the only one.
fn app_bin(pkg: &Package) -> anyhow::Result<String> {
    let bins: Vec<&str> = pkg.bin_targets().map(|t| t.name.as_str()).collect();
    if let Some(named) = bins.iter().find(|b| **b == pkg.name) {
        return Ok((*named).to_string());
    }
    match bins.as_slice() {
        [only] => Ok((*only).to_string()),
        [] => bail!("package `{}` has no binary target", pkg.name),
        many => bail!(
            "package `{}` has several binaries ({}); expected one named `{}`",
            pkg.name,
            many.join(", "),
            pkg.name
        ),
    }
}

/// Where cargo puts the release build of binary `bin`: `<target dir>[\<CARGO_BUILD_TARGET>]\release\<bin>.exe`.
fn built_exe(meta: &Metadata, root: &Path, bin: &str) -> PathBuf {
    let mut dir = meta
        .target_directory
        .clone()
        .unwrap_or_else(|| root.join("target"));
    if let Some(triple) = std::env::var_os("CARGO_BUILD_TARGET").filter(|t| !t.is_empty()) {
        dir.push(triple);
    }
    dir.join("release")
        .join(format!("{bin}{}", std::env::consts::EXE_SUFFIX))
}

/// Copies `exe` to `<dist_dir>\Common.exe`, creating the folder; returns the staged path.
fn stage(exe: &Path, dist_dir: &Path) -> anyhow::Result<PathBuf> {
    std::fs::create_dir_all(dist_dir)
        .with_context(|| format!("creating {}", dist_dir.display()))?;
    let staged = dist_dir.join(EXE_NAME);
    std::fs::copy(exe, &staged)
        .with_context(|| format!("copying {} to {}", exe.display(), staged.display()))?;
    Ok(staged)
}

/// Builds and stages the release exe; returns the staged path, or `None` (after saying so) while the app package
/// does not exist.
///
/// # Errors
///
/// The build failed or the exe could not be copied.
pub fn run(root: &Path) -> anyhow::Result<Option<PathBuf>> {
    let meta = crate::metadata::load(root)?;
    let Some(pkg) = meta.package(APP_PACKAGE) else {
        println!(
            "dist: nothing to build: the app package `{APP_PACKAGE}` does not exist yet (it arrives with the UI \
             redesign, DESIGN §3.1)"
        );
        return Ok(None);
    };
    let bin = app_bin(pkg)?;
    crate::cmd::cargo(
        root,
        &[
            "build",
            "--release",
            "--locked",
            "-p",
            APP_PACKAGE,
            "--bin",
            &bin,
        ],
    )?;
    let exe = built_exe(&meta, root, &bin);
    if !exe.is_file() {
        bail!("the release build did not produce {}", exe.display());
    }
    let staged = stage(&exe, &root.join(DIST_DIR))?;
    println!("dist: staged {}", staged.display());
    Ok(Some(staged))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metadata::Target;
    use crate::scan::TempTree;

    fn app(bins: &[&str]) -> Package {
        Package {
            name: APP_PACKAGE.to_string(),
            id: "app".into(),
            manifest_path: PathBuf::from("/w/app/common/Cargo.toml"),
            dependencies: vec![],
            features: Default::default(),
            targets: bins
                .iter()
                .map(|b| Target {
                    name: b.to_string(),
                    kind: vec!["bin".to_string()],
                    src_path: PathBuf::from(format!("/w/app/common/src/bin/{b}.rs")),
                })
                .collect(),
        }
    }

    #[test]
    fn picks_the_app_binary() {
        assert_eq!(app_bin(&app(&["common"])).unwrap(), "common");
        assert_eq!(app_bin(&app(&["Common"])).unwrap(), "Common");
        assert_eq!(
            app_bin(&app(&["helper", "common"])).unwrap(),
            "common"
        );
        assert!(app_bin(&app(&[])).is_err());
        assert!(app_bin(&app(&["a", "b"])).is_err());
    }

    #[test]
    fn stages_the_exe_idempotently() {
        let t = TempTree::new("dist", &[("target/release/common.exe", "v1")]);
        let exe = t.0.join("target/release/common.exe");
        let dist = t.0.join(DIST_DIR);
        let staged = stage(&exe, &dist).unwrap();
        assert_eq!(staged, staged_exe(&t.0));
        assert_eq!(std::fs::read_to_string(&staged).unwrap(), "v1");
        std::fs::write(&exe, "v2").unwrap();
        stage(&exe, &dist).unwrap();
        assert_eq!(std::fs::read_to_string(&staged).unwrap(), "v2");
        assert!(stage(&t.0.join("missing.exe"), &dist).is_err());
    }

    #[test]
    fn built_exe_lives_in_the_release_folder() {
        let meta = Metadata {
            packages: vec![],
            workspace_members: vec![],
            workspace_root: PathBuf::from("/w"),
            target_directory: Some(PathBuf::from("/w/target/p1")),
        };
        let exe = built_exe(&meta, Path::new("/w"), "common");
        if std::env::var_os("CARGO_BUILD_TARGET").is_none() {
            assert_eq!(
                exe,
                PathBuf::from(format!(
                    "/w/target/p1/release/common{}",
                    std::env::consts::EXE_SUFFIX
                ))
            );
        }
    }

    #[test]
    fn the_workspace_has_no_app_yet() {
        // Until the app package exists, `dist` builds nothing and succeeds.
        let root = crate::workspace_root();
        let meta = crate::metadata::load(&root).unwrap();
        if meta.package(APP_PACKAGE).is_none() {
            assert_eq!(run(&root).unwrap(), None);
        }
    }
}
