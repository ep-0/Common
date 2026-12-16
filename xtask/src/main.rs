//! `cargo xtask <task>`: workspace tasks (DESIGN §3.2, §13 `devtools`). All logic lives in the `xtask` library so it
//! can be unit tested; see [`xtask::cli::USAGE`] for the tasks.

use std::process::ExitCode;

fn main() -> anyhow::Result<ExitCode> {
    xtask::run_cli(std::env::args().skip(1))
}
