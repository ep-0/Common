//! `cargo xtask ci`: the checks CI runs (DESIGN §13 "Done means").

use std::path::Path;

/// One CI step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    /// `cargo fmt --all -- --check`.
    Fmt,
    /// `cargo clippy --workspace --all-targets --locked -- -D warnings`.
    Clippy,
    /// `cargo test --workspace --locked` (gated live tests skip themselves).
    Test,
    /// [`crate::dag::run`].
    CheckDag,
    /// [`crate::contracts::check`].
    CheckContracts,
}

/// The steps in the order `ci` runs them; it stops at the first failure.
pub const STEPS: [Step; 5] = [
    Step::Fmt,
    Step::Clippy,
    Step::Test,
    Step::CheckDag,
    Step::CheckContracts,
];

impl Step {
    /// The cargo arguments of a cargo step; `None` for the in-process checks.
    pub fn cargo_args(self) -> Option<&'static [&'static str]> {
        match self {
            Self::Fmt => Some(&["fmt", "--all", "--", "--check"]),
            Self::Clippy => Some(&[
                "clippy",
                "--workspace",
                "--all-targets",
                "--locked",
                "--",
                "-D",
                "warnings",
            ]),
            Self::Test => Some(&["test", "--workspace", "--locked"]),
            Self::CheckDag | Self::CheckContracts => None,
        }
    }

    /// How the step is shown.
    pub fn label(self) -> String {
        match (self, self.cargo_args()) {
            (_, Some(args)) => format!("cargo {}", args.join(" ")),
            (Self::CheckDag, None) => "check-dag".to_string(),
            (_, None) => "check-contracts".to_string(),
        }
    }

    /// Runs the step in `root`; returns whether it passed.
    ///
    /// # Errors
    ///
    /// The step could not be started.
    pub fn run(self, root: &Path) -> anyhow::Result<bool> {
        match (self, self.cargo_args()) {
            (_, Some(args)) => crate::cmd::cargo_status(root, args),
            (Self::CheckDag, None) => crate::dag::run(root),
            (_, None) => crate::contracts::check(root),
        }
    }
}

/// Runs [`STEPS`] in `root`; returns whether all passed.
///
/// # Errors
///
/// A step could not be started.
pub fn run(root: &Path) -> anyhow::Result<bool> {
    for (n, step) in STEPS.iter().enumerate() {
        println!("ci [{}/{}]: {}", n + 1, STEPS.len(), step.label());
        if !step.run(root)? {
            eprintln!("ci: FAILED at `{}`", step.label());
            return Ok(false);
        }
    }
    println!("ci: all {} steps passed", STEPS.len());
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_match_the_design() {
        let labels: Vec<String> = STEPS.iter().map(|s| s.label()).collect();
        assert_eq!(
            labels,
            [
                "cargo fmt --all -- --check",
                "cargo clippy --workspace --all-targets --locked -- -D warnings",
                "cargo test --workspace --locked",
                "check-dag",
                "check-contracts",
            ]
        );
    }
}
