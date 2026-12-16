//! Running `cargo` and other programs from the workspace root.

use std::ffi::{OsStr, OsString};
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Context, bail};

/// The cargo executable: the `CARGO` environment variable (set when running under `cargo run` / `cargo test`), else
/// `cargo` on PATH.
pub fn cargo_program() -> OsString {
    std::env::var_os("CARGO").unwrap_or_else(|| OsString::from("cargo"))
}

fn command_line(program: &str, args: &[&str]) -> String {
    let mut line = program.to_string();
    for a in args {
        line.push(' ');
        if a.contains(' ') {
            line.push_str(&format!("\"{a}\""));
        } else {
            line.push_str(a);
        }
    }
    line
}

/// Runs `cargo <args>` in `root` with inherited stdio; returns whether it exited successfully.
///
/// # Errors
///
/// `cargo` could not be started.
pub fn cargo_status(root: &Path, args: &[&str]) -> anyhow::Result<bool> {
    cargo_status_env(root, args, &[])
}

/// [`cargo_status`] with extra environment variables for the child.
///
/// # Errors
///
/// `cargo` could not be started.
pub fn cargo_status_env(
    root: &Path,
    args: &[&str],
    envs: &[(&str, &OsStr)],
) -> anyhow::Result<bool> {
    cargo_status_with(root, args, envs, &[])
}

/// [`cargo_status`] with environment variables set (`envs`) and removed (`remove`) for the child.
///
/// # Errors
///
/// `cargo` could not be started.
pub fn cargo_status_with(
    root: &Path,
    args: &[&str],
    envs: &[(&str, &OsStr)],
    remove: &[&str],
) -> anyhow::Result<bool> {
    let mut command = Command::new(cargo_program());
    command
        .args(args)
        .envs(envs.iter().copied())
        .current_dir(root);
    for var in remove {
        command.env_remove(var);
    }
    let status = command
        .status()
        .with_context(|| format!("could not start `{}`", command_line("cargo", args)))?;
    Ok(status.success())
}

/// Runs `program <args>` in `root` with inherited stdio and extra environment variables (how `install` hands paths
/// to PowerShell without quoting them into a script).
///
/// # Errors
///
/// The program could not be started, or exited with a non-zero status.
pub fn run_env(
    root: &Path,
    program: &str,
    args: &[&str],
    envs: &[(&str, &OsStr)],
) -> anyhow::Result<()> {
    let line = command_line(program, args);
    let status = Command::new(program)
        .args(args)
        .envs(envs.iter().copied())
        .current_dir(root)
        .stdin(Stdio::null())
        .status()
        .with_context(|| format!("could not start `{line}`"))?;
    if !status.success() {
        bail!("`{line}` failed ({status})");
    }
    Ok(())
}

/// Runs `cargo <args>` in `root` with inherited stdio (the `CARGO` environment variable, else `cargo` on PATH).
///
/// # Errors
///
/// `cargo` could not be started, or exited with a non-zero status (the error names the command line).
pub fn cargo(root: &Path, args: &[&str]) -> anyhow::Result<()> {
    if !cargo_status(root, args)? {
        bail!("`{}` failed", command_line("cargo", args));
    }
    Ok(())
}

/// Runs `cargo <args>` in `root` and returns its stdout (stderr is inherited).
///
/// # Errors
///
/// `cargo` could not be started, exited with a non-zero status, or wrote non-UTF-8 output.
pub fn cargo_stdout(root: &Path, args: &[&str]) -> anyhow::Result<String> {
    let line = command_line("cargo", args);
    let out = Command::new(cargo_program())
        .args(args)
        .current_dir(root)
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output()
        .with_context(|| format!("could not start `{line}`"))?;
    if !out.status.success() {
        bail!("`{line}` failed ({})", out.status);
    }
    String::from_utf8(out.stdout).with_context(|| format!("`{line}` wrote non-UTF-8 output"))
}

/// Runs `program <args>` in `root` with inherited stdio (used by `install` for PowerShell's `WScript.Shell`).
///
/// # Errors
///
/// The program could not be started, or exited with a non-zero status.
pub fn run(root: &Path, program: &str, args: &[&str]) -> anyhow::Result<()> {
    run_env(root, program, args, &[])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_lines_quote_spaces() {
        assert_eq!(
            command_line("cargo", &["build", "-p", "common-book", "C:\\Common Book"]),
            "cargo build -p common-book \"C:\\Common Book\""
        );
    }

    #[test]
    fn cargo_runs_from_the_root() {
        let root = crate::workspace_root();
        let version = cargo_stdout(&root, &["--version"]).unwrap();
        assert!(version.starts_with("cargo "), "{version}");
        assert!(cargo_status(&root, &["--version"]).unwrap());
        assert!(!cargo_status(&root, &["no-such-subcommand-xtask"]).unwrap());
        let err = cargo(&root, &["no-such-subcommand-xtask"]).unwrap_err();
        assert!(
            err.to_string().contains("no-such-subcommand-xtask"),
            "{err}"
        );
        let missing = run(&root, "cb-xtask-no-such-program", &[]).unwrap_err();
        assert!(missing.to_string().contains("could not start"), "{missing}");
    }
}
