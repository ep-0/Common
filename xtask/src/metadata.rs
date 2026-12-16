//! The subset of `cargo metadata --format-version 1 --no-deps` that the checks need (§3.2: no cargo_metadata crate).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;

/// Workspace metadata. With `--no-deps`, `packages` holds exactly the workspace members, each with its declared
/// (direct) dependencies, internal and external.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Metadata {
    /// The workspace members.
    pub packages: Vec<Package>,
    /// Package ids of the members.
    pub workspace_members: Vec<String>,
    /// Absolute path of the workspace root.
    pub workspace_root: PathBuf,
    /// The build output directory (honours `CARGO_TARGET_DIR` and `build.target-dir`).
    #[serde(default)]
    pub target_directory: Option<PathBuf>,
}

/// One workspace member.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Package {
    /// Package name (`cb-core`, `xtask`, ...).
    pub name: String,
    /// Opaque package id.
    pub id: String,
    /// Absolute path of its `Cargo.toml`.
    pub manifest_path: PathBuf,
    /// Declared dependencies of every kind.
    pub dependencies: Vec<Dependency>,
    /// The `[features]` table: feature -> what it enables (own features, `dep:x`, `x/feat`, `x?/feat`).
    #[serde(default)]
    pub features: BTreeMap<String, Vec<String>>,
    /// Build targets (lib, bins, tests, benches, ...).
    #[serde(default)]
    pub targets: Vec<Target>,
}

/// One build target of a package.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Target {
    /// Target name (for a bin, the executable's file stem).
    pub name: String,
    /// `lib`, `rlib`, `bin`, `test`, `bench`, `example`, `custom-build`, ...
    pub kind: Vec<String>,
    /// The target's root source file.
    pub src_path: PathBuf,
}

/// One declared dependency.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Dependency {
    /// The dependency's package name (`cb-types`, `tokio`, ...).
    pub name: String,
    /// `None` = a normal `[dependencies]` entry.
    pub kind: Option<DepKind>,
    /// Declared `optional = true`.
    pub optional: bool,
    /// Features enabled by this declaration.
    pub features: Vec<String>,
    /// Set for path dependencies (the internal crates).
    #[serde(default)]
    pub path: Option<PathBuf>,
    /// The name the manifest gives the dependency (`package = `..), when renamed.
    #[serde(default)]
    pub rename: Option<String>,
}

/// The non-normal dependency kinds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DepKind {
    /// `[dev-dependencies]`.
    Dev,
    /// `[build-dependencies]`.
    Build,
}

impl Dependency {
    /// True for a `[dependencies]` entry.
    pub fn is_normal(&self) -> bool {
        self.kind.is_none()
    }

    /// True for an internal (path) dependency.
    pub fn is_internal(&self) -> bool {
        self.path.is_some()
    }

    /// The name features refer to it by (`<name>/feat`): its rename, else its package name.
    pub fn manifest_name(&self) -> &str {
        self.rename.as_deref().unwrap_or(&self.name)
    }
}

impl Package {
    /// The library target (`lib`, `rlib`, `dylib`, `proc-macro`, ...), if the package has one.
    pub fn lib_target(&self) -> Option<&Target> {
        self.targets.iter().find(|t| {
            t.kind.iter().any(|k| {
                matches!(
                    k.as_str(),
                    "lib" | "rlib" | "dylib" | "cdylib" | "staticlib" | "proc-macro"
                )
            })
        })
    }

    /// The binary targets.
    pub fn bin_targets(&self) -> impl Iterator<Item = &Target> {
        self.targets
            .iter()
            .filter(|t| t.kind.iter().any(|k| k == "bin"))
    }

    /// The package directory (the parent of its manifest).
    pub fn dir(&self) -> &Path {
        self.manifest_path.parent().unwrap_or(&self.manifest_path)
    }
}

impl Metadata {
    /// The member named `name`.
    pub fn package(&self, name: &str) -> Option<&Package> {
        self.packages.iter().find(|p| p.name == name)
    }

    /// The first directory of `pkg`'s path below the workspace root (`crates`, `ui`, `app`, `tools`, `xtask`).
    pub fn top_dir(&self, pkg: &Package) -> Option<String> {
        let dir = pkg.dir();
        let rel = dir.strip_prefix(&self.workspace_root).ok()?;
        match rel.components().next()? {
            std::path::Component::Normal(first) => Some(first.to_string_lossy().into_owned()),
            _ => None,
        }
    }
}

/// Runs `cargo metadata --format-version 1 --no-deps --locked` in `root` and parses it.
///
/// # Errors
///
/// `cargo metadata` failed or its output does not parse.
pub fn load(root: &Path) -> anyhow::Result<Metadata> {
    let json = crate::cmd::cargo_stdout(
        root,
        &["metadata", "--format-version", "1", "--no-deps", "--locked"],
    )?;
    parse(&json)
}

/// Parses `cargo metadata --format-version 1` JSON.
///
/// # Errors
///
/// The JSON does not match [`Metadata`].
pub fn parse(json: &str) -> anyhow::Result<Metadata> {
    Ok(serde_json::from_str(json)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cargo_metadata_json() {
        let json = r#"{
            "packages": [{
                "name": "cb-api", "version": "0.1.0", "id": "path+file:///w/crates/cb-api#0.1.0",
                "manifest_path": "/w/crates/cb-api/Cargo.toml",
                "dependencies": [
                    {"name": "cb-types", "source": null, "req": "*", "kind": null, "rename": null, "optional": false,
                     "uses_default_features": true, "features": [], "target": null, "path": "/w/crates/cb-types"},
                    {"name": "serde_json", "kind": null, "optional": true, "features": [], "rename": "json"},
                    {"name": "cb-api", "kind": "dev", "optional": false, "features": ["fake"], "path": "/w/crates/cb-api"},
                    {"name": "embed-resource", "kind": "build", "optional": false, "features": []}
                ],
                "features": {"default": ["json"], "json": ["dep:serde_json"]},
                "targets": [
                    {"kind": ["lib"], "crate_types": ["lib"], "name": "cb_api", "src_path": "/w/crates/cb-api/src/lib.rs"},
                    {"kind": ["bin"], "crate_types": ["bin"], "name": "tool", "src_path": "/w/crates/cb-api/src/main.rs"}
                ]
            }],
            "workspace_members": ["path+file:///w/crates/cb-api#0.1.0"],
            "workspace_root": "/w",
            "target_directory": "/w/target",
            "version": 1
        }"#;
        let m = parse(json).unwrap();
        let p = m.package("cb-api").unwrap();
        assert_eq!(p.dependencies.len(), 4);
        assert!(p.dependencies[0].is_normal() && p.dependencies[0].is_internal());
        assert_eq!(p.dependencies[0].manifest_name(), "cb-types");
        assert_eq!(p.dependencies[1].manifest_name(), "json");
        assert_eq!(p.dependencies[2].kind, Some(DepKind::Dev));
        assert_eq!(p.dependencies[3].kind, Some(DepKind::Build));
        assert!(!p.dependencies[3].is_internal());
        assert_eq!(p.features["default"], ["json"]);
        assert_eq!(p.lib_target().unwrap().name, "cb_api");
        assert_eq!(
            p.bin_targets().map(|t| t.name.as_str()).collect::<Vec<_>>(),
            ["tool"]
        );
        assert_eq!(p.dir(), Path::new("/w/crates/cb-api"));
        assert_eq!(m.target_directory.as_deref(), Some(Path::new("/w/target")));
        assert_eq!(m.top_dir(p).as_deref(), Some("crates"));
        assert!(m.package("nope").is_none());
    }
}
