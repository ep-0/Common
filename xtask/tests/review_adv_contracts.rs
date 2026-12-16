//! Adversarial review tests (round 2) for the devtools unit (xtask): public API extraction for `check-contracts`.
//! A failing test here is a finding of the review.

use std::path::{Path, PathBuf};

use xtask::contracts::{ApiListing, diff, extract};

/// A temp crate removed on drop.
struct Temp(PathBuf);

impl Temp {
    fn new(tag: &str, files: &[(&str, &str)]) -> Self {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "cb-xtask-review-adv-{tag}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        for (rel, content) in files {
            let p = dir.join(rel);
            std::fs::create_dir_all(p.parent().expect("file has a parent")).expect("create dir");
            std::fs::write(&p, content).expect("write file");
        }
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const MANIFEST: &str = "[package]\nname = \"cb-demo\"\n";

fn api(files: &[(&str, &str)]) -> ApiListing {
    let t = Temp::new("api", files);
    extract(t.path()).expect("extract")
}

/// A private-module item re-exported under another name (`pub use imp::Settings as AppSettings;`) is listed only as
/// the `use` line: its fields and methods are not in the listing, so changing them is not reported.
#[test]
fn review_adv_renamed_reexport_keeps_the_item_api_under_contract() {
    let lib = "mod imp;\npub use imp::Settings as AppSettings;\n";
    let v1 = api(&[
        ("Cargo.toml", MANIFEST),
        ("src/lib.rs", lib),
        (
            "src/imp.rs",
            "pub struct Settings { pub width: u32 }\nimpl Settings { pub fn load() -> Self { todo!() } }\n",
        ),
    ]);
    let v2 = api(&[
        ("Cargo.toml", MANIFEST),
        ("src/lib.rs", lib),
        (
            "src/imp.rs",
            "pub struct Settings { pub width: u64 }\nimpl Settings { pub fn load(path: &Path) -> Self { todo!() } }\n",
        ),
    ]);
    assert!(
        !diff(std::slice::from_ref(&v1), std::slice::from_ref(&v2)).is_empty(),
        "a field type and a method signature changed, but the listings are identical:\n{:?}\n{:?}",
        v1.items,
        v2.items
    );
}

/// A trait impl for a PRIVATE type is listed as public API when the trait is exported (`by_type` finds nothing, then
/// `by_trait` matches). In the real workspace this lists `impl Source for Disabled {}` for cb-scholar's private stub
/// structs, so replacing a private stub with a private real source fails check-contracts.
#[test]
fn review_adv_trait_impl_for_a_private_type_is_not_api() {
    let listing = api(&[
        ("Cargo.toml", MANIFEST),
        ("src/lib.rs", "pub trait Source {}\npub mod sources;\n"),
        (
            "src/sources.rs",
            "use crate::Source;\nstruct Disabled;\nimpl Source for Disabled {}\npub fn source() -> Box<dyn Source> { Box::new(Disabled) }\n",
        ),
    ]);
    let leaked: Vec<&String> = listing
        .items
        .iter()
        .filter(|i| i.contains("Disabled"))
        .collect();
    assert!(
        leaked.is_empty(),
        "a private type's trait impl is listed as public API: {leaked:?}"
    );
}
