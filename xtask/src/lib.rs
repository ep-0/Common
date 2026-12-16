//! Workspace tasks run with `cargo xtask <task>` (alias in `.cargo/config.toml`; DESIGN §3.2, §10, §13 `devtools`):
//! `ci`, `check-dag`, `check-contracts`, `contracts [--write]`, `bench-guard`, `dist` and `install [--uninstall]`.
//!
//! It parses `cargo metadata` JSON with serde_json (no cargo_metadata crate) and shells out to `cargo` (the `CARGO`
//! environment variable, else `cargo` on PATH) from the workspace root. Every task also prints [`linker::warning`] when
//! the first `link.exe` on PATH is not MSVC's (Git Bash's `/usr/bin/link` shadows it; §3.3, §13).
//!
//! The module layout below is the scaffold's starting point for the `devtools` unit, which owns `xtask/**`. The task
//! names are fixed by the design; the Rust items are not a frozen §4 contract.
//!
//! | Module | Task |
//! |---|---|
//! | [`cli`] | argument parsing ([`cli::Task`]) |
//! | [`cmd`] | running `cargo` and other programs from the workspace root |
//! | [`metadata`] | `cargo metadata --format-version 1 --no-deps` JSON |
//! | [`dag`] | `check-dag`: the dependency rules of §3.2 |
//! | [`contracts`] | `check-contracts` and `contracts --write`: public API vs `docs/contracts.md`, the `.set_value(` guard and the lifecycle guard |
//! | [`ci`] | `ci`: fmt, clippy `-D warnings`, tests, check-dag, check-contracts |
//! | [`bench_guard`] | `bench-guard`: §10 editor budgets and the 20% regression limit |
//! | [`dist`] | `dist`: release build staged as `dist\CommonBook\CommonBook.exe` |
//! | [`install`] | `install [--uninstall]`: per-user copy and Start Menu shortcut |
//! | [`linker`] | the MSVC `link.exe` check |
//!
//! Private helpers: `lex` (a small Rust lexer and token trees), `items` (item parsing), `api` (public API
//! extraction and the listing format of `docs/contracts.md`) and `scan` (source files). xtask has no syn or
//! cargo_metadata dependency (§3.2). Its tests are unit tests in `src`, plus the review regression tests in `tests/`
//! (they use only this library's public items).

mod api;
mod items;
mod lex;
mod scan;

pub mod bench_guard;
pub mod ci;
pub mod cli;
pub mod cmd;
pub mod contracts;
pub mod dag;
pub mod dist;
pub mod install;
pub mod linker;
pub mod metadata;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use cli::Task;

/// The whole program: parses `args` (without the program name), prints [`linker::warning`] if any, and runs the task
/// from [`workspace_root`]. Exit code `0` on success, `1` when a check found problems (they are printed first).
///
/// # Errors
///
/// Bad arguments, or a task that could not run (for example `cargo` failed to start).
pub fn run_cli<I: IntoIterator<Item = String>>(args: I) -> anyhow::Result<ExitCode> {
    let task = match cli::parse(args) {
        Ok(task) => task,
        Err(e) => {
            eprintln!("{}", cli::USAGE);
            return Err(e);
        }
    };
    if let Some(warning) = linker::warning() {
        eprintln!("{warning}");
    }
    let root = workspace_root();
    let ok = match task {
        Task::Help => {
            println!("{}", cli::USAGE);
            true
        }
        Task::Ci => ci::run(&root)?,
        Task::CheckDag => dag::run(&root)?,
        Task::CheckContracts => contracts::check(&root)?,
        Task::Contracts { write } => {
            contracts::generate(&root, write)?;
            true
        }
        Task::BenchGuard { update_baseline } => bench_guard::run(&root, update_baseline)?,
        Task::Dist => {
            dist::run(&root)?;
            true
        }
        Task::Install { uninstall: false } => {
            install::install(&root)?;
            true
        }
        Task::Install { uninstall: true } => {
            install::uninstall()?;
            true
        }
    };
    Ok(if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

/// The workspace root: the parent of this package's manifest directory (`<root>\xtask`).
pub fn workspace_root() -> PathBuf {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    manifest_dir.parent().unwrap_or(manifest_dir).to_path_buf()
}
