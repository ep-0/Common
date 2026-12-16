//! Adversarial review test (round 2) for the devtools unit (xtask): `cargo xtask install` with a typographic apostrophe
//! in the per-user folders. Runs `install` against a temp workspace with `LOCALAPPDATA` / `APPDATA` pointed at a temp
//! folder, so the real Start Menu is never touched. A failing test here is a finding of the review.
//!
//! This file holds exactly one test, so changing the process environment cannot race another test.
#![allow(unsafe_code)] // `std::env::set_var` is `unsafe` in edition 2024; one test per process.

/// PowerShell treats U+2018..U+201B (curly single quotes) as single-quote delimiters. `install::ps_quote` doubles only
/// the ASCII `'`, so a path with `’` (for example a profile folder `C:\Users\O’Brien`) ends the literal early, the
/// script fails to parse, and install fails (and the rest of the path is parsed as PowerShell code).
#[cfg(windows)]
#[test]
fn review_adv_install_handles_a_curly_apostrophe_in_the_profile_path() {
    let base = std::env::temp_dir().join(format!(
        "cb-xtask-review-adv-O\u{2019}Brien-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&base);
    let root = base.join("ws");
    std::fs::create_dir_all(root.join("dist").join("CommonBook")).expect("create dist");
    std::fs::write(
        root.join("dist").join("CommonBook").join("CommonBook.exe"),
        "fake exe",
    )
    .expect("stage fake exe");
    // SAFETY: the only test in this process; nothing else reads the environment concurrently.
    unsafe {
        std::env::set_var("LOCALAPPDATA", base.join("Local"));
        std::env::set_var("APPDATA", base.join("Roaming"));
    }
    let result = xtask::install::install(&root);
    let shortcut = base
        .join("Roaming")
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs")
        .join("Common Book.lnk");
    let installed = shortcut.is_file();
    let _ = std::fs::remove_dir_all(&base);
    assert!(
        result.is_ok() && installed,
        "install failed with a U+2019 apostrophe in the path: {result:?}"
    );
}
