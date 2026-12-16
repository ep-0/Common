//! Adversarial review tests for the devtools unit (xtask): the lifecycle guard and `#[path]` modules.
//!
//! Each test asserts the behaviour the design asks for (DESIGN §12/§13: "`.unload(` / `.load(` on `OllamaClient` in
//! non-test code outside `crates/cb-llm/src/gate.rs` fails"). A failing test here is a finding of the review.

use std::path::{Path, PathBuf};

use xtask::contracts::{extract, lifecycle_guard};

/// A temp tree removed on drop.
struct Temp(PathBuf);

impl Temp {
    fn new(tag: &str, files: &[(&str, &str)]) -> Self {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "cb-xtask-review-{tag}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        for (rel, content) in files {
            let p = dir.join(rel);
            std::fs::create_dir_all(p.parent().expect("a file path has a parent"))
                .expect("create the temp dirs");
            std::fs::write(&p, content).expect("write the temp file");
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

fn findings_in(src: &str) -> usize {
    let t = Temp::new("lifecycle", &[("crates/cb-core/src/lib.rs", src)]);
    let f = lifecycle_guard(t.path()).expect("lifecycle_guard reads the temp tree");
    f.len()
}

/// A `#[cfg(test)]` match arm without braces makes `strip_test_code` skip to the end of the match body
/// (`end_at_body` finds no `;` or brace group), so the NON-test arm that unloads is never scanned.
#[test]
fn review_cfg_test_match_arm_hides_a_later_unload() {
    let src = r#"
pub enum Cmd { Probe, Quit }
pub async fn quit(client: &OllamaClient, cmd: Cmd) {
    match cmd {
        #[cfg(test)]
        Cmd::Probe => probe(),
        Cmd::Quit => client.unload("qwen3.5:9b", T).await,
    }
}
"#;
    assert_eq!(
        findings_in(src),
        1,
        "the unload in the non-test match arm must be reported"
    );
}

/// An import alias hides the client type from the name-based heuristic.
#[test]
fn review_aliased_client_type_is_still_guarded() {
    let src = r#"
use cb_ollama::OllamaClient as Ollama;
pub async fn release(o: &Ollama) {
    o.unload("qwen3.5:9b", T).await;
}
"#;
    assert_eq!(
        findings_in(src),
        1,
        "`use OllamaClient as Ollama` must not hide an unload"
    );
}

/// `Option<OllamaClient>` unwrapped with `if let`: the bound name is never collected.
#[test]
fn review_if_let_bound_client_is_still_guarded() {
    let src = r#"
pub struct Core { maybe: Option<OllamaClient> }
impl Core {
    pub async fn quit(&self) {
        if let Some(o) = &self.maybe {
            o.unload("qwen3.5:9b", T).await;
        }
    }
}
"#;
    assert_eq!(
        findings_in(src),
        1,
        "an unload on an `if let`-bound client must be reported"
    );
}

/// A newtype around the client: the receiver `self.0` has no identifier, so `receiver_name` returns None.
#[test]
fn review_tuple_field_client_is_still_guarded() {
    let src = r#"
pub struct Ours(OllamaClient);
impl Ours {
    pub async fn drop_model(&self, m: &str) {
        self.0.unload(m, T).await;
    }
}
"#;
    assert_eq!(
        findings_in(src),
        1,
        "an unload through a tuple field must be reported"
    );
}

/// False positive: any receiver whose declared type merely mentions `OllamaClient` is treated as a client, so
/// `ArcSwap::load()` (zero arguments, not `OllamaClient::load(model, &opts, keep_alive)`) fails the build.
#[test]
fn review_arc_swap_load_is_not_a_client_load() {
    let src = r#"
pub struct Core { ollama: arc_swap::ArcSwap<OllamaClient> }
impl Core {
    pub fn current(&self) -> OllamaClient {
        (**self.ollama.load()).clone()
    }
}
"#;
    assert_eq!(
        findings_in(src),
        0,
        "`ArcSwap<OllamaClient>::load()` is not a model load"
    );
}

/// `#[path]` on a `mod` in `lib.rs` is relative to `src/` (the directory of lib.rs), but `module_file` resolves it
/// against the crate directory (`children_dir.parent()`), so extraction fails or reads the wrong file.
#[test]
fn review_path_attribute_in_lib_rs_resolves_next_to_lib_rs() {
    let t = Temp::new(
        "path-attr",
        &[
            ("Cargo.toml", "[package]\nname = \"cb-p\"\n"),
            ("src/lib.rs", "#[path = \"impls/real.rs\"]\npub mod m;\n"),
            ("src/impls/real.rs", "pub fn f() {}\n"),
        ],
    );
    let listing = extract(t.path()).expect("`#[path]` relative to src/ must resolve");
    assert!(
        listing.items.iter().any(|i| i == "[m] pub fn f();"),
        "{:?}",
        listing.items
    );
}
