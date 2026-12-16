//! Command-line parsing (std only).

use anyhow::bail;

/// Shown for `cargo xtask help`, `-h`, `--help` and after an argument error.
pub const USAGE: &str = "\
cargo xtask: Common Book workspace tasks (DESIGN §13 devtools)

USAGE:
    cargo xtask ci                      fmt --check, clippy -D warnings, tests, check-dag, check-contracts
    cargo xtask check-dag               dependency rules of DESIGN §3.2
    cargo xtask check-contracts         public API vs docs/contracts.md, the .set_value( guard, the lifecycle guard
    cargo xtask contracts [--write]     print (or write into docs/contracts.md) the generated API listings
    cargo xtask bench-guard [--update-baseline]
                                        editor benches vs the committed baseline (20%) and the DESIGN §10 budgets
    cargo xtask dist                    release build staged as dist\\CommonBook\\CommonBook.exe
    cargo xtask install [--uninstall]   dist, then copy to %LOCALAPPDATA%\\Programs\\CommonBook and add the Start Menu shortcut
    cargo xtask help
";

/// One `cargo xtask` task.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Task {
    /// `ci`: every check CI runs, in order ([`crate::ci::STEPS`]).
    Ci,
    /// `check-dag`.
    CheckDag,
    /// `check-contracts`.
    CheckContracts,
    /// `contracts [--write]`: print the generated listings, or rewrite the listings in `docs/contracts.md`.
    Contracts {
        /// `--write`.
        write: bool,
    },
    /// `bench-guard [--update-baseline]`.
    BenchGuard {
        /// `--update-baseline`: record the current measurements as the new baseline instead of comparing.
        update_baseline: bool,
    },
    /// `dist`.
    Dist,
    /// `install [--uninstall]`.
    Install {
        /// `--uninstall`: remove the installed exe and the shortcut (data and the library stay).
        uninstall: bool,
    },
    /// `help`, `-h`, `--help`, or no task.
    Help,
}

/// Parses the arguments after `cargo xtask`.
///
/// # Errors
///
/// An unknown task or option; the message names it and the caller prints [`USAGE`].
pub fn parse<I: IntoIterator<Item = String>>(args: I) -> anyhow::Result<Task> {
    let mut args = args.into_iter();
    let Some(task) = args.next() else {
        return Ok(Task::Help);
    };
    let options: Vec<String> = args.collect();
    // The only option each task accepts (`None` = none).
    let (option, build): (Option<&str>, fn(bool) -> Task) = match task.as_str() {
        "ci" => (None, |_| Task::Ci),
        "check-dag" => (None, |_| Task::CheckDag),
        "check-contracts" => (None, |_| Task::CheckContracts),
        "contracts" => (Some("--write"), |write| Task::Contracts { write }),
        "bench-guard" => (Some("--update-baseline"), |update_baseline| {
            Task::BenchGuard { update_baseline }
        }),
        "dist" => (None, |_| Task::Dist),
        "install" => (Some("--uninstall"), |uninstall| Task::Install { uninstall }),
        "help" | "-h" | "--help" => (None, |_| Task::Help),
        other => bail!("unknown task `{other}`"),
    };
    let mut flag = false;
    for o in &options {
        match option {
            Some(expected) if o == expected && !flag => flag = true,
            _ => bail!("unexpected argument `{o}` for `{task}`"),
        }
    }
    Ok(build(flag))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> anyhow::Result<Task> {
        parse(args.iter().map(|s| s.to_string()))
    }

    #[test]
    fn parses_every_task() {
        let table = [
            (&[][..], Task::Help),
            (&["help"][..], Task::Help),
            (&["-h"][..], Task::Help),
            (&["--help"][..], Task::Help),
            (&["ci"][..], Task::Ci),
            (&["check-dag"][..], Task::CheckDag),
            (&["check-contracts"][..], Task::CheckContracts),
            (&["contracts"][..], Task::Contracts { write: false }),
            (
                &["contracts", "--write"][..],
                Task::Contracts { write: true },
            ),
            (
                &["bench-guard"][..],
                Task::BenchGuard {
                    update_baseline: false,
                },
            ),
            (
                &["bench-guard", "--update-baseline"][..],
                Task::BenchGuard {
                    update_baseline: true,
                },
            ),
            (&["dist"][..], Task::Dist),
            (&["install"][..], Task::Install { uninstall: false }),
            (
                &["install", "--uninstall"][..],
                Task::Install { uninstall: true },
            ),
        ];
        for (args, want) in table {
            assert_eq!(p(args).unwrap(), want, "{args:?}");
        }
    }

    #[test]
    fn rejects_unknown_tasks_and_options() {
        let e = p(&["deploy"]).unwrap_err();
        assert!(e.to_string().contains("unknown task `deploy`"));
        for bad in [
            &["ci", "--write"][..],
            &["contracts", "--uninstall"][..],
            &["contracts", "--write", "--write"][..],
            &["install", "extra"][..],
            &["dist", "--release"][..],
        ] {
            let e = p(bad).unwrap_err();
            assert!(
                e.to_string().contains("unexpected argument"),
                "{bad:?}: {e}"
            );
        }
    }

    #[test]
    fn usage_names_every_task() {
        for task in [
            "ci",
            "check-dag",
            "check-contracts",
            "contracts",
            "bench-guard",
            "dist",
            "install",
        ] {
            assert!(USAGE.contains(&format!("cargo xtask {task}")), "{task}");
        }
    }
}
