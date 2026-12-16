//! The suites of `cb-eval run`. Every function here except [`faithful_suite`] talks to a live Ollama (and the
//! retrieval suite to the scholarly sources). They load and unload models only through cb-llm's scheduler and
//! lifecycle gate (never `OllamaClient::load`/`unload` directly), and never touch a model another client loaded.

use std::path::Path;

use cb_types::DialogueMode;

use crate::cli::RunOptions;
use crate::corpus::{CorpusNote, FaithfulPair};
use crate::metrics::{Confusion, Metrics, SweepPoint};
use crate::report::EvalRun;

/// Runs every suite in `opts.suites` and assembles the run (the caller renders, writes and gates it).
///
/// # Errors
///
/// The corpus cannot be loaded, or Ollama is unreachable or lacks a configured model.
pub async fn run_all(opts: &RunOptions) -> anyhow::Result<EvalRun> {
    todo!("eval")
}

/// Enrichment over the corpus: JSON-valid first try, repair and degrade rates, gate pass rate, verifier agreement,
/// attribution accuracy, guessed authors and tag stability (`reruns` passes). Fills those fields of `metrics`.
///
/// # Errors
///
/// Ollama is unreachable or a model is missing.
pub async fn enrich_suite(
    notes: &[CorpusNote],
    reruns: u32,
    metrics: &mut Metrics,
) -> anyhow::Result<()> {
    todo!("eval")
}

/// Retrieval nDCG@5 against the hand-judged relevance (scholarly fan-out, then cb-rank). Skipped when offline.
///
/// # Errors
///
/// Ollama is unreachable (query generation needs it).
pub async fn retrieval_suite(notes: &[CorpusNote], metrics: &mut Metrics) -> anyhow::Result<()> {
    todo!("eval")
}

/// Dialogue lint rates per mode over scripted multi-turn dialogues seeded from the corpus.
///
/// # Errors
///
/// Ollama is unreachable or the Primary model is missing.
pub async fn dialogue_suite(notes: &[CorpusNote], metrics: &mut Metrics) -> anyhow::Result<()> {
    todo!("eval")
}

/// Latency per lane (wall time, prefill and decode speeds from Ollama's metrics).
///
/// # Errors
///
/// Ollama is unreachable.
pub async fn latency_suite(metrics: &mut Metrics) -> anyhow::Result<()> {
    todo!("eval")
}

/// Presence-penalty sweep for dialogue, scored by lint rate and [`crate::metrics::repetition_rate`].
///
/// # Errors
///
/// Ollama is unreachable or the Primary model is missing.
pub async fn presence_sweep(
    notes: &[CorpusNote],
    penalties: &[f32],
) -> anyhow::Result<Vec<SweepPoint>> {
    todo!("eval")
}

/// KV prefix reuse per dialogue mode: over a scripted 10-turn dialogue, `prompt_eval_cached_count` on turn n against
/// the previous prompt plus reply (§6.3).
///
/// # Errors
///
/// Ollama is unreachable or the Primary model is missing.
pub async fn kv_reuse_suite(notes: &[CorpusNote]) -> anyhow::Result<Vec<(DialogueMode, f64)>> {
    todo!("eval")
}

/// Faithfulness-gate hard-fail confusion counts on the labelled pairs (`cb_faithful::check`, no verifier). Offline.
pub fn faithful_suite(pairs: &[FaithfulPair]) -> Confusion {
    todo!("eval")
}

/// Convenience for `cb-eval faithful`: loads the pairs in `dir` and runs [`faithful_suite`].
///
/// # Errors
///
/// The pairs cannot be loaded.
pub fn faithful_from_dir(dir: &Path) -> anyhow::Result<Confusion> {
    todo!("eval")
}
