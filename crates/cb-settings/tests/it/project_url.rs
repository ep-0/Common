//! "Build fails without CB_PROJECT_URL" (§11, §13): the declaration of `PROJECT_URL` in src/lib.rs is compiled on
//! its own with the variable removed from the environment, and must fail; with the variable set it compiles.

use std::ffi::OsString;
use std::fs;
use std::process::Command;

const LIB_RS: &str = include_str!("../../src/lib.rs");

fn rustc() -> Command {
    let mut cmd =
        Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| OsString::from("rustc")));
    // Inside the workspace, so rustup picks the pinned toolchain.
    cmd.current_dir(env!("CARGO_MANIFEST_DIR"));
    cmd
}

#[test]
fn the_build_fails_without_cb_project_url() {
    let declaration = LIB_RS
        .lines()
        .find(|line| line.starts_with("pub const PROJECT_URL"))
        .expect("PROJECT_URL is declared in src/lib.rs");
    assert!(
        declaration.contains(r#"env!("CB_PROJECT_URL")"#),
        "PROJECT_URL must come from env! (not option_env!), so a missing variable fails the build: {declaration}"
    );
    assert!(!cb_settings::PROJECT_URL.is_empty());

    let dir = tempfile::tempdir().expect("tempdir");
    let source = dir.path().join("probe.rs");
    fs::write(&source, format!("{declaration}\n")).expect("write probe");
    let compile = |url: Option<&str>| {
        let mut cmd = rustc();
        cmd.args([
            "--edition",
            "2024",
            "--crate-type",
            "lib",
            "--emit",
            "metadata",
            "--out-dir",
        ])
        .arg(dir.path())
        .arg(&source);
        match url {
            Some(url) => cmd.env("CB_PROJECT_URL", url),
            None => cmd.env_remove("CB_PROJECT_URL"),
        };
        cmd.output().expect("run rustc")
    };

    let without = compile(None);
    let stderr = String::from_utf8_lossy(&without.stderr);
    assert!(!without.status.success(), "compiled without CB_PROJECT_URL");
    assert!(
        stderr.contains("CB_PROJECT_URL") && stderr.contains("not defined"),
        "{stderr}"
    );

    let with = compile(Some("https://example.invalid/probe"));
    assert!(
        with.status.success(),
        "{}",
        String::from_utf8_lossy(&with.stderr)
    );
}
