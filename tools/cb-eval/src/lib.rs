//! Evaluation harness (DESIGN §12 "Evaluation harness"): runs the evaluation corpus (`eval/corpus`, about 80 notes)
//! and the labelled faithfulness pairs (`eval/faithful`) through the real prompts, validators, faithfulness gate,
//! scholarly fan-out and ranking against a live Ollama, then writes a Markdown report compared with the previous run
//! and applies the prompt regression gates.
//!
//! Run by humans or agents after prompt changes (`cargo run -p cb-eval -- run`); never part of the default test run.
//! Only the `run` command talks to Ollama (and, unless `--offline`, to the scholarly sources); `faithful` and
//! `compare` are offline. The crate's own tests use fixtures only; any test that needs a live Ollama is gated behind
//! `CB_LIVE_OLLAMA=1`, and one that needs the internet behind `CB_LIVE_NET=1`.
//!
//! The module layout below is the scaffold's starting point for the `eval` unit, which owns this crate
//! (`tools/cb-eval/**`) and `eval/corpus/**`. Unlike the `crates/*` libraries it is a tool, not a frozen §4 contract.
//!
//! | Module | Contents |
//! |---|---|
//! | [`cli`] | argument parsing ([`cli::Command`], [`cli::RunOptions`], [`cli::Suite`]) |
//! | [`corpus`] | the corpus and faithfulness-pair loaders and their labels |
//! | [`metrics`] | every §12 metric ([`metrics::Metrics`]) and the pure scoring helpers (nDCG@5, Jaccard, repetition) |
//! | [`gates`] | the regression gates ([`gates::evaluate`]) |
//! | [`report`] | the saved run ([`report::EvalRun`], JSON beside the Markdown) and the Markdown renderer |
//! | [`run`] | the live suites (enrichment, retrieval, dialogue lint, latency, presence-penalty sweep, KV reuse) |

// Scaffold stubs have `todo!()` bodies; this expectation turns into a warning once every stub is implemented, which is
// the eval unit's cue to delete it.
#![expect(
    unused_variables,
    reason = "scaffold stubs: todo!(\"eval\") bodies do not use their parameters yet"
)]

pub mod cli;
pub mod corpus;
pub mod gates;
pub mod metrics;
pub mod report;
pub mod run;

/// Test helpers shared by the module tests.
#[cfg(test)]
pub(crate) mod test_support {
    use std::path::{Path, PathBuf};

    /// A temporary directory removed on drop.
    pub(crate) struct TempDir(PathBuf);

    impl TempDir {
        pub(crate) fn new(prefix: &str) -> Self {
            let unique = format!(
                "cb-eval-{prefix}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_nanos())
            );
            let dir = std::env::temp_dir().join(unique);
            std::fs::create_dir_all(&dir).expect("create temp dir");
            Self(dir)
        }

        pub(crate) fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

use std::process::ExitCode;

/// The whole program: parses `args` (without the program name), initializes tracing (`RUST_LOG`, default `info`),
/// builds a multi-thread tokio runtime for the live suites and executes the command.
///
/// Exit codes: `0` success with every regression gate passing (or a command without gates), `1` a gate failed.
///
/// # Errors
///
/// Bad arguments, unreadable corpus or report files, or a live suite that could not run (for example Ollama is not
/// reachable).
pub fn run_cli<I: IntoIterator<Item = String>>(args: I) -> anyhow::Result<ExitCode> {
    // TODO(prototype): the evaluation harness is not wired up yet (cli/corpus/metrics/gates are partly written).
    let args: Vec<String> = args.into_iter().collect();
    anyhow::bail!(
        "cb-eval is not implemented in this prototype (arguments: {})",
        args.join(" ")
    )
}
