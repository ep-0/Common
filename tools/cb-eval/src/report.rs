//! The saved run (JSON) and the Markdown report compared with the previous run (§12).

use std::path::{Path, PathBuf};

use cb_types::Timestamp;
use serde::{Deserialize, Serialize};

use crate::gates::GateResult;
use crate::metrics::Metrics;

/// One evaluation run, saved as `<stamp>.json` beside `<stamp>.md` so the next run can compare with it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EvalRun {
    /// When the run started.
    pub started_at: Timestamp,
    /// When it finished.
    pub finished_at: Timestamp,
    /// `/api/version` of the Ollama server used.
    pub ollama_version: Option<String>,
    /// Model names per role (`primary`, `fast`, `embed`, ...).
    pub models: Vec<(String, String)>,
    /// Prompt ids and versions (from cb-prompts), so a report can say which prompt bump it gates.
    pub prompt_versions: Vec<(String, u32)>,
    /// Corpus notes evaluated.
    pub corpus_notes: u32,
    /// Suites that ran (by `--suite` name).
    pub suites: Vec<String>,
    /// The metrics.
    pub metrics: Metrics,
}

/// Renders the Markdown report: run facts, every metric with its delta against `previous`, the gate table, and the
/// presence-penalty sweep and KV-reuse tables.
pub fn render_markdown(run: &EvalRun, previous: Option<&EvalRun>, gates: &[GateResult]) -> String {
    todo!("eval")
}

/// Writes `<out_dir>\<stamp>.md` and `<out_dir>\<stamp>.json` (stamp `YYYYMMDD-HHMMSS` of `run.started_at`, UTC) and
/// returns the Markdown path.
///
/// # Errors
///
/// The folder cannot be created or a file cannot be written.
pub fn write(out_dir: &Path, run: &EvalRun, markdown: &str) -> anyhow::Result<PathBuf> {
    todo!("eval")
}

/// Reads a run saved by [`write()`].
///
/// # Errors
///
/// The file cannot be read or does not parse.
pub fn load_run(path: &Path) -> anyhow::Result<EvalRun> {
    todo!("eval")
}

/// The newest `*.json` run in `out_dir` (by stamp), if any.
///
/// # Errors
///
/// The folder exists but cannot be listed.
pub fn latest_run(out_dir: &Path) -> anyhow::Result<Option<PathBuf>> {
    todo!("eval")
}
