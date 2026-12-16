//! `cb-eval`: the evaluation harness binary (DESIGN §12). All logic lives in the `cb_eval` library so it can be unit
//! tested with fixtures; see [`cb_eval::cli::USAGE`] for the commands.

use std::process::ExitCode;

fn main() -> anyhow::Result<ExitCode> {
    cb_eval::run_cli(std::env::args().skip(1))
}
