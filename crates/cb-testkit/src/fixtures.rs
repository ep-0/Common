//! The fixtures loader: recorded HTTP bodies and other test data under the workspace's `testdata/`.

use std::path::{Path, PathBuf};

/// The bytes of `testdata/<rel>` (`rel` uses `/` separators). Panics with the full path if the file is missing.
#[track_caller]
#[must_use]
pub fn fixture(rel: &str) -> Vec<u8> {
    let path = testdata_dir().join(rel);
    std::fs::read(&path).unwrap_or_else(|e| panic!("fixture {}: {e}", path.display()))
}

/// `<workspace>/testdata` (this crate lives at `<workspace>/crates/cb-testkit`).
pub(crate) fn testdata_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("testdata")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn testdata_dir_is_at_the_workspace_root() {
        let root = testdata_dir().join("..");
        assert!(root.join("Cargo.toml").is_file());
        assert!(root.join("crates").join("cb-testkit").is_dir());
    }

    #[test]
    #[should_panic(expected = "fixture")]
    fn a_missing_fixture_panics_with_its_path() {
        let _ = fixture("does/not/exist.json");
    }
}
