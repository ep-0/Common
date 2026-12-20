//! `cargo xtask check-dag`: the dependency rules of DESIGN §3.2.
//!
//! 1. A crate's internal `[dependencies]` (normal and build) are a subset of its row in [`ALLOWED_INTERNAL`]; its
//!    internal `[dev-dependencies]` may add [`DEV_ONLY`] crates, the crates of its row (with extra features) and the
//!    crate itself (the self dev-dependencies of cb-api, cb-llm, cb-store and cb-ollama-host switch on their test
//!    features for their own integration tests). Only `ui/*` and `app/*` crates are allowed to be missing from the
//!    table (their rules are 2 and 3).
//! 2. No crate outside `ui/*` and `app/*` depends on a GUI crate ([`GUI_CRATES`] and anything named `gpui-*` or
//!    `gpui_*`, see [`is_gui_crate`]) in any dependency kind.
//! 3. `ui/*` crates depend internally only on [`UI_ALLOWED_INTERNAL`] (never `cb-core`, `cb-store`, `cb-llm` or any
//!    tokio-using crate); they use `cb-api` with feature `fake` in dev-dependencies. Concretely: no internal dependency
//!    outside that list (itself excepted), no [`RUNTIME_CRATES`] in `[dependencies]` or `[build-dependencies]`, and
//!    none reached through the `[dependencies]` of the crates it depends on, internal or external (the GUI crates'
//!    own dependencies excepted: what gpui links is gpui's business).
//! 4. `cb-api` has no [`API_FORBIDDEN`] or GUI crate in `[dependencies]` (no tokio: its futures complete on any
//!    executor), directly or through the `[dependencies]` of the crates it depends on, internal or external.
//! 5. [`DEV_ONLY`] crates appear only in `[dev-dependencies]`.
//! 6. Test-only features ([`TEST_FEATURES`]: FakeCore, FakeAsker, paused tokio time, gpui test support) are enabled
//!    only in `[dev-dependencies]` (§3.3), except by [`DEV_ONLY`] crates, which only tests ever link: not in a
//!    `[dependencies]` or `[build-dependencies]` declaration, and not by a package's `default` features (directly,
//!    as `dep/feature` or `dep?/feature` of a non-dev dependency, or through the features `default` enables).
//!
//! [`check`] is pure and sees only what `cargo metadata --no-deps` lists (each member's direct dependencies);
//! [`run`] adds the external part of rules 3 and 4 from `cargo tree`.
//!
//! The `ui/*` and `app/*` rules apply as soon as such crates are workspace members (the non-UI build has none yet).

use std::collections::BTreeSet;
use std::fmt;
use std::path::Path;

use crate::metadata::{DepKind, Metadata, Package};

/// The internal normal/build dependencies each non-UI crate may have (DESIGN §3.2). `cb-eval` also lists `cb-types`,
/// which its manifest needs but the §3.2 line omits.
pub const ALLOWED_INTERNAL: &[(&str, &[&str])] = &[
    ("cb-types", &[]),
    ("cb-text", &["cb-types"]),
    ("cb-settings", &["cb-types"]),
    ("cb-faithful", &["cb-types", "cb-text"]),
    ("cb-prompts", &["cb-types", "cb-text", "cb-faithful"]),
    ("cb-store", &["cb-types", "cb-text", "cb-settings"]),
    ("cb-ollama", &[]),
    ("cb-ollama-host", &["cb-types", "cb-ollama"]),
    ("cb-llm", &["cb-types", "cb-settings", "cb-ollama"]),
    ("cb-scholar", &["cb-types", "cb-settings", "cb-text"]),
    ("cb-rank", &["cb-types", "cb-text"]),
    ("cb-semantic", &["cb-types", "cb-store", "cb-llm"]),
    (
        "cb-enrich",
        &[
            "cb-types",
            "cb-settings",
            "cb-text",
            "cb-store",
            "cb-llm",
            "cb-prompts",
            "cb-faithful",
            "cb-scholar",
            "cb-rank",
            "cb-semantic",
        ],
    ),
    (
        "cb-dialogue",
        &[
            "cb-types",
            "cb-settings",
            "cb-text",
            "cb-store",
            "cb-llm",
            "cb-prompts",
            "cb-faithful",
        ],
    ),
    ("cb-docs", &["cb-types", "cb-text", "cb-settings"]),
    ("cb-spell", &[]),
    ("cb-pdf", &[]),
    ("cb-epub", &[]),
    // cb-pdf only for its tests: a drawn page to read.
    ("cb-ocr", &["cb-pdf"]),
    ("cb-api", &["cb-types", "cb-text"]),
    (
        "cb-core",
        &[
            "cb-types",
            "cb-text",
            "cb-settings",
            "cb-faithful",
            "cb-prompts",
            "cb-store",
            "cb-ollama",
            "cb-ollama-host",
            "cb-llm",
            "cb-scholar",
            "cb-rank",
            "cb-semantic",
            "cb-enrich",
            "cb-dialogue",
            "cb-docs",
            "cb-spell",
            "cb-pdf",
            "cb-api",
        ],
    ),
    ("cb-testkit", &["cb-types"]),
    ("cb-richtext", &[]),
    (
        "cb-eval",
        &[
            "cb-types",
            "cb-text",
            "cb-settings",
            "cb-ollama",
            "cb-llm",
            "cb-prompts",
            "cb-faithful",
            "cb-scholar",
            "cb-rank",
        ],
    ),
    ("xtask", &[]),
];

/// Internal crates that may appear only in `[dev-dependencies]`.
pub const DEV_ONLY: &[&str] = &["cb-testkit"];

/// External GUI crates that only `ui/*` and `app/*` crates may depend on.
pub const GUI_CRATES: &[&str] = &[
    "gpui",
    "gpui-kit",
    "gpui_platform",
    "gpui-component",
    "gpui-base",
];

/// The internal crates a `ui/*` crate may depend on (§3.2 rule 2).
/// Prototype merge: the editor model (`cb-richtext`), the editor view and the screens are UI-side crates too.
pub const UI_ALLOWED_INTERNAL: &[&str] = &[
    "cb-api",
    "cb-types",
    "cb-text",
    "cb-spell",
    "cb-pdf",
    "cb-epub",
    "cb-ocr",
    "cb-ui-kit",
    "cb-richtext",
    "cb-ui-richtext",
];

/// External crates `cb-api` must not depend on (in `[dependencies]`).
pub const API_FORBIDDEN: &[&str] = &["tokio", "tokio-util", "reqwest", "gpui", "gpui-kit"];

/// The async runtime and its HTTP client: what makes a crate "tokio-using" for rule 3.
pub const RUNTIME_CRATES: &[&str] = &["tokio", "tokio-util", "reqwest"];

/// Features that exist only for tests (§3.3 dev features): cb-api `fake`/`conformance`, cb-llm `testing`, cb-store and
/// cb-ollama-host `test-util`, tokio `test-util`, gpui-kit/gpui `test-support`, gpui `bench-support`.
pub const TEST_FEATURES: &[&str] = &[
    "fake",
    "conformance",
    "testing",
    "test-util",
    "test-support",
    "bench-support",
];

/// Shown for a package that has no [`ALLOWED_INTERNAL`] row.
pub const NO_ROW: &str = "(no row in dag::ALLOWED_INTERNAL)";

/// Which rule a [`Violation`] broke.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Rule {
    /// An internal dependency not in the crate's [`ALLOWED_INTERNAL`] row (or a crate missing from the table).
    NotInDag,
    /// A [`GUI_CRATES`] dependency outside `ui/*` and `app/*`.
    GuiOutsideUi,
    /// A `ui/*` crate depending on an internal crate outside [`UI_ALLOWED_INTERNAL`], or on tokio (directly or
    /// through an internal crate).
    UiOnBackend,
    /// `cb-api` depending on an [`API_FORBIDDEN`] crate (directly or through an internal crate).
    RuntimeInApi,
    /// A [`DEV_ONLY`] crate in `[dependencies]` or `[build-dependencies]`.
    DevOnlyAsNormal,
    /// A [`TEST_FEATURES`] feature enabled outside `[dev-dependencies]`.
    TestFeatureOutsideDev,
}

impl Rule {
    /// One line explaining the rule.
    pub fn explain(self) -> &'static str {
        match self {
            Self::NotInDag => {
                "internal dependency not allowed by DESIGN §3.2 (dag::ALLOWED_INTERNAL)"
            }
            Self::GuiOutsideUi => "only ui/* and app/* crates may depend on gpui",
            Self::UiOnBackend => "UI crates use cb-api and never the backend or tokio",
            Self::RuntimeInApi => {
                "cb-api has no async runtime: its futures complete on any executor"
            }
            Self::DevOnlyAsNormal => "dev-only crate outside [dev-dependencies]",
            Self::TestFeatureOutsideDev => {
                "test-only feature outside [dev-dependencies] (DESIGN §3.3)"
            }
        }
    }
}

/// One broken rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    /// The depending package.
    pub package: String,
    /// The dependency that breaks the rule.
    pub dependency: String,
    /// Which rule.
    pub rule: Rule,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} -> {}: {:?}",
            self.package, self.dependency, self.rule
        )
    }
}

/// Where a package lives, which decides the rules that apply to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Area {
    Ui,
    App,
    Other,
}

fn area(meta: &Metadata, pkg: &Package) -> Area {
    match meta.top_dir(pkg).as_deref() {
        Some("ui") => Area::Ui,
        Some("app") => Area::App,
        _ => Area::Other,
    }
}

fn row(name: &str) -> Option<&'static [&'static str]> {
    ALLOWED_INTERNAL
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, r)| *r)
}

/// True for a GUI crate: [`GUI_CRATES`], or any crate of the gpui family (`gpui`, `gpui-*`, `gpui_*`).
pub fn is_gui_crate(name: &str) -> bool {
    GUI_CRATES.contains(&name)
        || name == "gpui"
        || name.starts_with("gpui-")
        || name.starts_with("gpui_")
}

/// Which external crates a rule forbids.
type Forbidden = fn(&str) -> bool;

/// The external crates rule 3 (`ui/*`) or rule 4 (`cb-api`) forbids for `pkg`, with the rule; `None` for others.
fn forbidden_for(area: Area, name: &str) -> Option<(Forbidden, Rule)> {
    fn runtime(n: &str) -> bool {
        RUNTIME_CRATES.contains(&n)
    }
    fn api(n: &str) -> bool {
        API_FORBIDDEN.contains(&n) || is_gui_crate(n)
    }
    match (area, name) {
        (Area::Ui, _) => Some((runtime, Rule::UiOnBackend)),
        (_, "cb-api") => Some((api, Rule::RuntimeInApi)),
        _ => None,
    }
}

/// The chain `start -> .. -> <forbidden crate>` through the normal dependencies of workspace members, if any (build
/// and dev dependencies are not linked into dependents).
fn forbidden_chain(
    meta: &Metadata,
    start: &str,
    forbidden: Forbidden,
    seen: &mut BTreeSet<String>,
) -> Option<Vec<String>> {
    let pkg = meta.package(start)?;
    if let Some(d) = pkg
        .dependencies
        .iter()
        .find(|d| d.is_normal() && !d.is_internal() && forbidden(&d.name))
    {
        return Some(vec![start.to_string(), d.name.clone()]);
    }
    for d in pkg
        .dependencies
        .iter()
        .filter(|d| d.is_normal() && d.is_internal())
    {
        if seen.insert(d.name.clone())
            && let Some(mut chain) = forbidden_chain(meta, &d.name, forbidden, seen)
        {
            chain.insert(0, start.to_string());
            return Some(chain);
        }
    }
    None
}

/// Checks every rule over `meta` (pure; table-tested on synthetic metadata).
pub fn check(meta: &Metadata) -> Vec<Violation> {
    let mut out: Vec<Violation> = Vec::new();
    let mut push = |package: &str, dependency: &str, rule: Rule| {
        let v = Violation {
            package: package.to_string(),
            dependency: dependency.to_string(),
            rule,
        };
        if !out.contains(&v) {
            out.push(v);
        }
    };
    for pkg in &meta.packages {
        let name = pkg.name.as_str();
        let area = area(meta, pkg);
        let is_dev_only = DEV_ONLY.contains(&name);
        // Rule 1.
        if area == Area::Other {
            match row(name) {
                None => push(name, NO_ROW, Rule::NotInDag),
                Some(allowed) => {
                    for d in pkg.dependencies.iter().filter(|d| d.is_internal()) {
                        let ok = allowed.contains(&d.name.as_str())
                            || (d.kind == Some(DepKind::Dev)
                                && (DEV_ONLY.contains(&d.name.as_str()) || d.name == name));
                        if !ok {
                            push(name, &d.name, Rule::NotInDag);
                        }
                    }
                }
            }
        }
        let forbidden = forbidden_for(area, name);
        for d in &pkg.dependencies {
            let dep = d.name.as_str();
            let runtime = d.kind != Some(DepKind::Dev);
            // Rule 2.
            if area == Area::Other && is_gui_crate(dep) {
                push(name, dep, Rule::GuiOutsideUi);
            }
            // Rule 3 (direct).
            if area == Area::Ui {
                let internal_bad =
                    d.is_internal() && dep != name && !UI_ALLOWED_INTERNAL.contains(&dep);
                let runtime_bad = runtime && !d.is_internal() && RUNTIME_CRATES.contains(&dep);
                if internal_bad || runtime_bad {
                    push(name, dep, Rule::UiOnBackend);
                }
            }
            // Rule 4 (direct).
            if name == "cb-api"
                && d.is_normal()
                && let Some((forbidden, rule)) = forbidden
                && forbidden(dep)
            {
                push(name, dep, rule);
            }
            // Rule 5.
            if runtime && DEV_ONLY.contains(&dep) {
                push(name, dep, Rule::DevOnlyAsNormal);
            }
            // Rule 6.
            if runtime && !is_dev_only {
                for f in d
                    .features
                    .iter()
                    .filter(|f| TEST_FEATURES.contains(&f.as_str()))
                {
                    push(
                        name,
                        &format!("{dep} (feature `{f}`)"),
                        Rule::TestFeatureOutsideDev,
                    );
                }
            }
        }
        // Rule 6 through the package's own `default` features.
        if !is_dev_only {
            for (dep, f) in default_test_features(pkg) {
                push(
                    name,
                    &format!("{dep} (feature `{f}` via [features] default)"),
                    Rule::TestFeatureOutsideDev,
                );
            }
        }
        // Rules 3 and 4 through internal crates.
        if let Some((forbidden, rule)) = forbidden {
            let mut seen = BTreeSet::from([name.to_string()]);
            for d in pkg
                .dependencies
                .iter()
                .filter(|d| d.is_normal() && d.is_internal() && d.name != name)
            {
                if seen.insert(d.name.clone())
                    && let Some(chain) = forbidden_chain(meta, &d.name, forbidden, &mut seen)
                {
                    push(name, &chain.join(" -> "), rule);
                }
            }
        }
    }
    out
}

/// The test features `pkg`'s `default` features switch on for every build (rule 6), as `(crate, feature)`: its own
/// test features (`default = ["fake"]`), and `dep/feature` or `dep?/feature` of a non-dev dependency, followed
/// through the own features `default` enables.
fn default_test_features(pkg: &Package) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    let mut stack = vec!["default"];
    while let Some(feature) = stack.pop() {
        if !seen.insert(feature) {
            continue;
        }
        for entry in pkg.features.get(feature).into_iter().flatten() {
            if let Some((dep, f)) = entry.split_once('/') {
                let dep = dep.trim_end_matches('?');
                let declared = pkg
                    .dependencies
                    .iter()
                    .any(|d| d.manifest_name() == dep && d.kind != Some(DepKind::Dev));
                if declared && TEST_FEATURES.contains(&f) {
                    out.push((dep.to_string(), f.to_string()));
                }
            } else if entry.starts_with("dep:") {
                continue;
            } else if TEST_FEATURES.contains(&entry.as_str()) {
                out.push((pkg.name.clone(), entry.clone()));
            } else {
                stack.push(entry);
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// The package names in `cargo tree --prefix none --format {p}` output (the first word of each line).
fn tree_names(tree: &str) -> BTreeSet<String> {
    tree.lines()
        .filter_map(|l| l.split_whitespace().next())
        .map(str::to_string)
        .collect()
}

/// Rules 3 and 4 through external crates: the forbidden crates in the normal dependency tree (`cargo tree -e normal`,
/// host target) of `cb-api` and of each `ui/*` crate that `known` does not already report. A `ui/*` crate's tree is
/// pruned at its GUI dependencies.
///
/// # Errors
///
/// `cargo tree` failed.
fn external_violations(
    root: &Path,
    meta: &Metadata,
    known: &[Violation],
) -> anyhow::Result<Vec<Violation>> {
    let mut out = Vec::new();
    for pkg in &meta.packages {
        let area = area(meta, pkg);
        let Some((forbidden, rule)) = forbidden_for(area, &pkg.name) else {
            continue;
        };
        let mut args = vec![
            "tree",
            "--locked",
            "-p",
            pkg.name.as_str(),
            "-e",
            "normal",
            "--prefix",
            "none",
            "--format",
            "{p}",
        ];
        if area == Area::Ui {
            for d in pkg
                .dependencies
                .iter()
                .filter(|d| d.is_normal() && is_gui_crate(&d.name))
            {
                args.extend(["--prune", d.name.as_str()]);
            }
        }
        let tree = crate::cmd::cargo_stdout(root, &args)?;
        for dep in tree_names(&tree).into_iter().filter(|n| forbidden(n)) {
            let reported = known.iter().any(|v| {
                v.package == pkg.name
                    && v.rule == rule
                    && (v.dependency == dep || v.dependency.ends_with(&format!(" -> {dep}")))
            });
            if !reported {
                out.push(Violation {
                    package: pkg.name.clone(),
                    dependency: format!(
                        "{dep} (through external crates; see `cargo tree -p {} -e normal -i {dep}`)",
                        pkg.name
                    ),
                    rule,
                });
            }
        }
    }
    Ok(out)
}

/// `cargo xtask check-dag`: loads the metadata of `root`, checks the rules ([`check`], plus the external part of rules
/// 3 and 4 from `cargo tree`), prints each violation, and returns whether there were none.
///
/// # Errors
///
/// `cargo metadata` or `cargo tree` failed.
pub fn run(root: &Path) -> anyhow::Result<bool> {
    let meta = crate::metadata::load(root)?;
    let mut violations = check(&meta);
    let external = external_violations(root, &meta, &violations)?;
    violations.extend(external);
    if violations.is_empty() {
        println!(
            "check-dag: ok ({} workspace members follow DESIGN §3.2)",
            meta.packages.len()
        );
        return Ok(true);
    }
    eprintln!(
        "check-dag: {} violation(s) of DESIGN §3.2:",
        violations.len()
    );
    for v in &violations {
        eprintln!("  {v}  ({})", v.rule.explain());
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    use super::*;
    use crate::metadata::{Dependency, Target};

    /// `(name, kind, internal, features)`; kind `"n"`, `"dev"` or `"build"`.
    type Dep<'a> = (&'a str, &'a str, bool, &'a [&'a str]);
    /// `(package, dependency, rule)`.
    type Found = (String, String, Rule);

    fn pkg(dir: &str, name: &str, deps: &[Dep<'_>]) -> Package {
        Package {
            name: name.to_string(),
            id: format!("path+file:///w/{dir}#0.1.0"),
            manifest_path: PathBuf::from(format!("/w/{dir}/Cargo.toml")),
            dependencies: deps
                .iter()
                .map(|(n, kind, internal, features)| Dependency {
                    name: n.to_string(),
                    kind: match *kind {
                        "dev" => Some(DepKind::Dev),
                        "build" => Some(DepKind::Build),
                        _ => None,
                    },
                    optional: false,
                    features: features.iter().map(|f| f.to_string()).collect(),
                    path: internal.then(|| PathBuf::from(format!("/w/crates/{n}"))),
                    rename: None,
                })
                .collect(),
            features: BTreeMap::new(),
            targets: vec![Target {
                name: name.replace('-', "_"),
                kind: vec!["lib".to_string()],
                src_path: PathBuf::from(format!("/w/{dir}/src/lib.rs")),
            }],
        }
    }

    fn meta(packages: Vec<Package>) -> Metadata {
        Metadata {
            workspace_members: packages.iter().map(|p| p.id.clone()).collect(),
            packages,
            workspace_root: PathBuf::from("/w"),
            target_directory: None,
        }
    }

    /// A small workspace that follows every rule.
    fn base() -> Vec<Package> {
        vec![
            pkg(
                "crates/cb-types",
                "cb-types",
                &[("serde", "n", false, &["derive"])],
            ),
            pkg(
                "crates/cb-text",
                "cb-text",
                &[
                    ("cb-types", "n", true, &[]),
                    ("proptest", "dev", false, &[]),
                ],
            ),
            pkg(
                "crates/cb-api",
                "cb-api",
                &[
                    ("cb-types", "n", true, &[]),
                    ("cb-text", "n", true, &[]),
                    ("futures", "n", false, &[]),
                    ("cb-api", "dev", true, &["fake", "conformance"]),
                ],
            ),
            pkg(
                "crates/cb-testkit",
                "cb-testkit",
                &[
                    ("cb-types", "n", true, &[]),
                    ("tokio", "n", false, &["test-util"]),
                ],
            ),
            pkg(
                "crates/cb-llm",
                "cb-llm",
                &[
                    ("cb-types", "n", true, &[]),
                    ("tokio", "n", false, &["rt-multi-thread"]),
                    ("cb-testkit", "dev", true, &[]),
                    ("cb-llm", "dev", true, &["testing"]),
                    ("tokio", "dev", false, &["test-util"]),
                ],
            ),
            pkg(
                "ui/cb-ui-kit",
                "cb-ui-kit",
                &[
                    ("cb-api", "n", true, &[]),
                    ("cb-types", "n", true, &[]),
                    ("gpui-kit", "n", false, &[]),
                    ("cb-api", "dev", true, &["fake"]),
                    ("gpui-kit", "dev", false, &["test-support"]),
                ],
            ),
            pkg(
                "app/common",
                "common",
                &[
                    ("cb-core", "n", true, &[]),
                    ("cb-ui-kit", "n", true, &[]),
                    ("gpui-kit", "n", false, &[]),
                    ("embed-resource", "build", false, &[]),
                ],
            ),
            pkg("xtask", "xtask", &[("anyhow", "n", false, &[])]),
        ]
    }

    fn violations_with(extra: Vec<Package>, patch: impl FnOnce(&mut Vec<Package>)) -> Vec<Found> {
        let mut pkgs = base();
        patch(&mut pkgs);
        pkgs.extend(extra);
        check(&meta(pkgs))
            .into_iter()
            .map(|v| (v.package, v.dependency, v.rule))
            .collect()
    }

    fn v(p: &str, d: &str, r: Rule) -> Found {
        (p.to_string(), d.to_string(), r)
    }

    fn add_dep(pkgs: &mut [Package], name: &str, dep: Dep<'_>) {
        let extra = pkg("x", "x", &[dep]).dependencies;
        pkgs.iter_mut()
            .find(|p| p.name == name)
            .unwrap()
            .dependencies
            .extend(extra);
    }

    #[test]
    fn a_conforming_workspace_passes() {
        assert_eq!(violations_with(vec![], |_| {}), []);
    }

    #[test]
    fn rule_table() {
        let cases: &[(&str, Dep<'_>, Vec<Found>)] = &[
            (
                "cb-text",
                ("cb-llm", "n", true, &[]),
                vec![
                    v("cb-text", "cb-llm", Rule::NotInDag),
                    v("cb-api", "cb-text -> cb-llm -> tokio", Rule::RuntimeInApi),
                    v(
                        "cb-ui-kit",
                        "cb-api -> cb-text -> cb-llm -> tokio",
                        Rule::UiOnBackend,
                    ),
                ],
            ),
            (
                "cb-text",
                ("cb-llm", "build", true, &[]),
                vec![v("cb-text", "cb-llm", Rule::NotInDag)],
            ),
            (
                "cb-text",
                ("cb-llm", "dev", true, &[]),
                vec![v("cb-text", "cb-llm", Rule::NotInDag)],
            ),
            ("cb-text", ("cb-testkit", "dev", true, &[]), vec![]),
            ("cb-text", ("cb-text", "dev", true, &["x"]), vec![]),
            ("cb-text", ("cb-types", "dev", true, &["extra"]), vec![]),
            (
                "cb-llm",
                ("cb-testkit", "n", true, &[]),
                vec![
                    v("cb-llm", "cb-testkit", Rule::NotInDag),
                    v("cb-llm", "cb-testkit", Rule::DevOnlyAsNormal),
                ],
            ),
            (
                "cb-llm",
                ("gpui", "dev", false, &[]),
                vec![v("cb-llm", "gpui", Rule::GuiOutsideUi)],
            ),
            (
                "cb-llm",
                ("gpui-kit", "n", false, &[]),
                vec![v("cb-llm", "gpui-kit", Rule::GuiOutsideUi)],
            ),
            (
                "cb-api",
                ("tokio", "n", false, &[]),
                vec![
                    v("cb-api", "tokio", Rule::RuntimeInApi),
                    v("cb-ui-kit", "cb-api -> tokio", Rule::UiOnBackend),
                ],
            ),
            ("cb-api", ("tokio", "dev", false, &[]), vec![]),
            ("cb-api", ("tokio", "build", false, &[]), vec![]),
            ("cb-ui-kit", ("tokio", "dev", false, &[]), vec![]),
            (
                "cb-ui-kit",
                ("cb-llm", "n", true, &[]),
                vec![
                    v("cb-ui-kit", "cb-llm", Rule::UiOnBackend),
                    v("cb-ui-kit", "cb-llm -> tokio", Rule::UiOnBackend),
                ],
            ),
            (
                "cb-ui-kit",
                ("cb-core", "dev", true, &[]),
                vec![v("cb-ui-kit", "cb-core", Rule::UiOnBackend)],
            ),
            (
                "cb-ui-kit",
                ("tokio", "n", false, &[]),
                vec![v("cb-ui-kit", "tokio", Rule::UiOnBackend)],
            ),
            ("cb-ui-kit", ("cb-spell", "n", true, &[]), vec![]),
            (
                "cb-ui-kit",
                ("gpui", "dev", false, &["test-support"]),
                vec![],
            ),
            (
                "cb-ui-kit",
                ("cb-api", "n", true, &["fake"]),
                vec![v(
                    "cb-ui-kit",
                    "cb-api (feature `fake`)",
                    Rule::TestFeatureOutsideDev,
                )],
            ),
            (
                "cb-llm",
                ("tokio", "n", false, &["test-util"]),
                vec![v(
                    "cb-llm",
                    "tokio (feature `test-util`)",
                    Rule::TestFeatureOutsideDev,
                )],
            ),
            ("common", ("cb-store", "n", true, &[]), vec![]),
            (
                "common",
                ("cb-testkit", "n", true, &[]),
                vec![v("common", "cb-testkit", Rule::DevOnlyAsNormal)],
            ),
        ];
        for (name, dep, want) in cases {
            let got = violations_with(vec![], |p| add_dep(p, name, *dep));
            assert_eq!(&got, want, "{name} + {dep:?}");
        }
    }

    #[test]
    fn unknown_crates_need_a_row_unless_ui_or_app() {
        let got = violations_with(
            vec![
                pkg("crates/cb-new", "cb-new", &[]),
                pkg(
                    "ui/cb-ui-new",
                    "cb-ui-new",
                    &[("cb-ui-kit", "n", true, &[])],
                ),
                pkg("app/other", "other", &[("cb-core", "n", true, &[])]),
            ],
            |_| {},
        );
        assert_eq!(got, [v("cb-new", NO_ROW, Rule::NotInDag)]);
    }

    #[test]
    fn runtime_reached_through_internal_crates() {
        let got = violations_with(vec![], |p| {
            add_dep(p, "cb-types", ("tokio", "n", false, &[]));
        });
        assert_eq!(
            got,
            [
                v("cb-api", "cb-types -> tokio", Rule::RuntimeInApi),
                v(
                    "cb-ui-kit",
                    "cb-api -> cb-types -> tokio",
                    Rule::UiOnBackend
                ),
            ]
        );
        // A dev-dependency of an internal crate is not linked into its dependents.
        let dev_only = violations_with(vec![], |p| {
            add_dep(p, "cb-text", ("tokio", "dev", false, &[]))
        });
        assert_eq!(dev_only, []);
    }

    #[test]
    fn test_features_switched_on_by_default_features() {
        let features = |pairs: &[(&str, &[&str])]| -> BTreeMap<String, Vec<String>> {
            pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.iter().map(|s| s.to_string()).collect()))
                .collect()
        };
        let got = violations_with(vec![], |p| {
            for pkg in p.iter_mut() {
                pkg.features = match pkg.name.as_str() {
                    // Through another own feature, and with `?`.
                    "cb-ui-kit" => {
                        features(&[("default", &["demo"]), ("demo", &["cb-api?/fake", "dep:x"])])
                    }
                    // Its own test feature by default.
                    "cb-api" => features(&[
                        ("default", &["fake"]),
                        ("fake", &[]),
                        ("conformance", &["fake"]),
                    ]),
                    // Fine: a test feature outside `default`; a dev-only dependency; cb-testkit is dev-only.
                    "cb-llm" => features(&[
                        ("default", &["cb-testkit/test-util", "cycle"]),
                        ("cycle", &["default"]),
                        ("testing", &["tokio/test-util"]),
                    ]),
                    "cb-testkit" => features(&[("default", &["tokio/test-util"])]),
                    _ => BTreeMap::new(),
                };
            }
        });
        assert_eq!(
            got,
            [
                v(
                    "cb-api",
                    "cb-api (feature `fake` via [features] default)",
                    Rule::TestFeatureOutsideDev
                ),
                v(
                    "cb-ui-kit",
                    "cb-api (feature `fake` via [features] default)",
                    Rule::TestFeatureOutsideDev
                ),
            ]
        );
    }

    #[test]
    fn the_gpui_family_is_gui() {
        for n in [
            "gpui",
            "gpui-kit",
            "gpui_platform",
            "gpui-macros",
            "gpui_util",
        ] {
            assert!(is_gui_crate(n), "{n}");
        }
        for n in ["gpu-alloc", "wgpu", "cb-ui-kit"] {
            assert!(!is_gui_crate(n), "{n}");
        }
        let got = violations_with(vec![], |p| {
            add_dep(p, "cb-llm", ("gpui_macros", "n", false, &[]));
            add_dep(p, "cb-api", ("gpui-util", "n", false, &[]));
        });
        assert_eq!(
            got,
            [
                v("cb-api", "gpui-util", Rule::GuiOutsideUi),
                v("cb-api", "gpui-util", Rule::RuntimeInApi),
                v("cb-llm", "gpui_macros", Rule::GuiOutsideUi),
            ]
        );
    }

    #[test]
    fn tree_output_names() {
        let tree = "cb-api v0.1.0 (C:\\w\\crates\\cb-api)\nfutures v0.3.31\ntokio v1.47.0\nfutures v0.3.31 (*)\n\n";
        assert_eq!(
            tree_names(tree).into_iter().collect::<Vec<_>>(),
            ["cb-api", "futures", "tokio"]
        );
    }

    #[test]
    fn violations_display() {
        let v = Violation {
            package: "cb-text".into(),
            dependency: "cb-llm".into(),
            rule: Rule::NotInDag,
        };
        assert_eq!(v.to_string(), "cb-text -> cb-llm: NotInDag");
    }

    #[test]
    fn the_workspace_follows_the_dag() {
        let root = crate::workspace_root();
        let meta = crate::metadata::load(&root).unwrap();
        assert!(meta.package("xtask").is_some());
        let violations = check(&meta);
        assert!(violations.is_empty(), "{violations:#?}");
        // cb-api reaches no runtime through its external dependencies either (`cargo tree`, no build).
        let external = external_violations(&root, &meta, &violations).unwrap();
        assert!(external.is_empty(), "{external:#?}");
    }
}
