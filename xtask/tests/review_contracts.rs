//! Adversarial review tests for the devtools unit (xtask): `check-contracts` diffing, `contracts --write` rendering
//! and a `check-dag` rule. A failing test here is a finding of the review.

use xtask::contracts::{ApiListing, diff, parse_contracts, render};

fn listing(krate: &str, items: &[&str]) -> ApiListing {
    let mut items: Vec<String> = items.iter().map(|s| s.to_string()).collect();
    items.sort();
    ApiListing {
        krate: krate.to_string(),
        items,
    }
}

/// `comparison_key` reduces every type path to its last segment, so a signature change between two different types
/// that share a name (io::Result vs anyhow::Result, two `Receiver`s, two `Error`s) is not reported.
#[test]
fn review_diff_reports_a_change_between_same_named_types() {
    let cases = [
        (
            "pub fn save(&self) -> std::io::Result<()>;",
            "pub fn save(&self) -> anyhow::Result<()>;",
        ),
        (
            "pub fn events(&self) -> async_channel::Receiver<CoreEvent>;",
            "pub fn events(&self) -> tokio::sync::mpsc::Receiver<CoreEvent>;",
        ),
        (
            "impl From<std::io::Error> for StoreError {}",
            "impl From<rusqlite::Error> for StoreError {}",
        ),
    ];
    let mut missed = Vec::new();
    for (documented, code) in cases {
        let d = diff(
            &[listing("cb-a", &[documented])],
            &[listing("cb-a", &[code])],
        );
        if d.is_empty() {
            missed.push(format!("{documented}  ->  {code}"));
        }
    }
    assert!(
        missed.is_empty(),
        "contract changes not reported:\n{}",
        missed.join("\n")
    );
}

/// `contracts --write` replaces the whole first rust block of a section, so the hand-written annotations inside the
/// listing (`// T: impl ..`, `// implemented`, ...) are lost although nothing else in the section changes.
#[test]
fn review_render_keeps_annotations_inside_the_listing() {
    let md = "## cb-a\n\nProse.\n\n```rust\n// T: impl Display for A (hand-written)\npub fn a(); // returns the frozen value\n```\n";
    let act = [listing("cb-a", &["pub fn a();"])];
    // The listing already matches the code...
    assert!(diff(&parse_contracts(md), &act).is_empty());
    // ...so a rewrite should change nothing.
    let out = render(md, &act);
    assert_eq!(
        out, md,
        "contracts --write dropped the annotations of an up-to-date listing"
    );
}

/// The real docs/contracts.md: how many `//` annotation lines inside the listings `contracts --write` would delete
/// (read-only; prints the numbers). Ignored by default because it depends on the live workspace.
#[test]
#[ignore = "measures the live docs/contracts.md; run with --ignored"]
fn review_measure_annotation_loss_in_the_real_contracts_file() {
    let root = xtask::workspace_root();
    let md = std::fs::read_to_string(root.join("docs/contracts.md")).unwrap();
    let actual = xtask::contracts::workspace_listings(&root).unwrap();
    let out = render(&md, &actual);
    let count = |text: &str| {
        let mut inside = false;
        let mut n = 0;
        for line in text.lines() {
            if line.trim_end() == "```rust" {
                inside = true;
            } else if line.trim_end() == "```" {
                inside = false;
            } else if inside && (line.contains("//") || line.contains("/*")) {
                n += 1;
            }
        }
        n
    };
    let (before, after) = (count(&md), count(&out));
    eprintln!("annotation lines inside listings: before {before}, after --write {after}");
    assert_eq!(
        before, after,
        "contracts --write would delete annotation lines"
    );
}

/// Rule 6 (test-only features only in dev-dependencies) reads only the `features` of each dependency declaration;
/// a package can switch FakeCore on for every build through its own `[features] default = ["cb-api/fake"]`.
#[test]
fn review_test_feature_enabled_through_package_features_is_caught() {
    let json = r#"{
        "packages": [{
            "name": "cb-core", "version": "0.1.0", "id": "path+file:///w/crates/cb-core#0.1.0",
            "manifest_path": "/w/crates/cb-core/Cargo.toml",
            "dependencies": [
                {"name": "cb-api", "kind": null, "optional": false, "features": [], "path": "/w/crates/cb-api"}
            ],
            "features": {"default": ["cb-api/fake"]},
            "targets": []
        }],
        "workspace_members": ["path+file:///w/crates/cb-core#0.1.0"],
        "workspace_root": "/w",
        "target_directory": "/w/target",
        "version": 1
    }"#;
    let meta = xtask::metadata::parse(json).unwrap();
    let v = xtask::dag::check(&meta);
    assert!(
        v.iter()
            .any(|v| v.rule == xtask::dag::Rule::TestFeatureOutsideDev),
        "`default = [\"cb-api/fake\"]` links FakeCore into the release build but check-dag is silent: {v:?}"
    );
}
