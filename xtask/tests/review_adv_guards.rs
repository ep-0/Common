//! Adversarial review tests (round 2) for the devtools unit (xtask): the lifecycle guard and the `InputEditsEvent`
//! grep check. Each test asserts what DESIGN §0.6/§12/§13 ask for; a failing test here is a finding of the review.

use std::path::{Path, PathBuf};

use xtask::bench_guard::input_edits_guard;
use xtask::contracts::lifecycle_guard;

/// A temp tree removed on drop.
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

fn lifecycle_findings(files: &[(&str, &str)]) -> Vec<String> {
    let t = Temp::new("lifecycle", files);
    lifecycle_guard(t.path())
        .expect("guard runs")
        .iter()
        .map(ToString::to_string)
        .collect()
}

/// `strip_test_code` drops a `#[cfg(test)]` struct field by skipping to the next `;` or brace group; inside a struct
/// body there is none, so every LATER field disappears too. The `ollama: OllamaClient` declaration is then never seen
/// and the unload outside the gate is not reported.
#[test]
fn review_adv_cfg_test_field_hides_the_client_field() {
    let src = r#"
pub struct Core {
    #[cfg(test)]
    pub calls: Vec<String>,
    pub ollama: OllamaClient,
}
impl Core {
    pub async fn quit(&self) {
        self.ollama.unload("qwen3.5:9b", T).await;
    }
}
"#;
    let f = lifecycle_findings(&[("crates/cb-core/src/lib.rs", src)]);
    assert_eq!(
        f.len(),
        1,
        "an unload on a field declared after a #[cfg(test)] field must be reported: {f:?}"
    );
}

/// `receiver_name` only accepts an identifier or a call group before `.unload(`, so an indexed receiver of a known
/// client collection (`Vec<OllamaClient>`, `HashMap<Host, OllamaClient>`) is never checked.
#[test]
fn review_adv_indexed_client_is_guarded() {
    let src = r#"
pub struct Pool { clients: Vec<OllamaClient> }
impl Pool {
    pub async fn drain(&self) {
        self.clients[0].unload("qwen3.5:9b", T).await;
    }
}
"#;
    let f = lifecycle_findings(&[("crates/cb-core/src/lib.rs", src)]);
    assert_eq!(
        f.len(),
        1,
        "`self.clients[0].unload(..)` must be reported: {f:?}"
    );
}

/// A `for` binding over a known client collection is never registered as a client name.
#[test]
fn review_adv_for_loop_binding_is_guarded() {
    let src = r#"
pub struct Pool { clients: Vec<OllamaClient> }
impl Pool {
    pub async fn release(&self) {
        for c in &self.clients {
            c.unload("qwen3.5:9b", T).await;
        }
    }
}
"#;
    let f = lifecycle_findings(&[("crates/cb-core/src/lib.rs", src)]);
    assert_eq!(
        f.len(),
        1,
        "an unload on a for-loop binding must be reported: {f:?}"
    );
}

/// False positive: a module file that is test-only through an inner `#![cfg(test)]` (declared as a plain `mod tests;`)
/// is scanned as production code, so a test helper that unloads fails `check-contracts` and CI.
#[test]
fn review_adv_inner_cfg_test_module_is_not_production_code() {
    let f = lifecycle_findings(&[
        ("crates/cb-llm/src/lib.rs", "mod tests;\npub fn f() {}\n"),
        (
            "crates/cb-llm/src/tests.rs",
            "#![cfg(test)]\nuse super::*;\nfn helper(c: OllamaClient) { c.unload(m, t); }\n",
        ),
    ]);
    assert!(
        f.is_empty(),
        "test-only code (inner #![cfg(test)]) was flagged: {f:?}"
    );
}

/// The `InputEditsEvent` check skips the whole argument list of any `*spawn*` call, but the arguments are evaluated
/// synchronously on the UI thread before the task is spawned: this handler copies the whole document per edit.
#[test]
fn review_adv_spawn_argument_is_still_a_synchronous_read() {
    let src = r#"
fn new(input: &Entity<InputState>, cx: &mut Context<Self>) -> Self {
    cx.subscribe(input, |this, input, _: &InputEditsEvent, cx| {
        cx.background_spawn(count_words(input.read(cx).text().to_string())).detach();
    })
    .detach();
}
"#;
    let t = Temp::new("edits", &[("ui/cb-ui-editor/src/lib.rs", src)]);
    let f = input_edits_guard(t.path()).expect("guard runs");
    assert_eq!(
        f.len(),
        1,
        "`.text().to_string()` evaluated as a spawn argument runs on the UI thread: {f:?}"
    );
}
