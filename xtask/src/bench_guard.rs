//! `cargo xtask bench-guard` (DESIGN §10): editor benches on the gpui `bench-support` harness, compared with the
//! committed baseline and the §10 budgets, plus a grep check that no `InputEditsEvent` handler calls
//! `.text().to_string()` or `.value()` synchronously.
//!
//! The benches live in the editor crate, which arrives with the UI redesign; until then this task has nothing to
//! measure and reports that. The bench names in [`BUDGETS`] are provisional until those benches exist.
//!
//! # Measuring
//!
//! Every `[[bench]]` target of the `ui/*` and `app/*` packages runs with `cargo bench --locked`, with gpui's
//! `BENCH_MEASUREMENT` removed from the environment (so criterion measures wall time) and two folders under the
//! target directory: `CRITERION_HOME` and [`FRAMES_DIR_ENV`].
//!
//! The §10 budgets are per frame ("4 ms p99 keystroke to frame", "no frame over 8 ms"), and criterion only records
//! per-sample totals (each sample averages many iterations, so a rare slow frame disappears in a mean). So a guarded
//! bench writes its frames itself: one JSON file per bench in the folder named by [`FRAMES_DIR_ENV`],
//! `{"bench": "<bench id>", "frames_ms": [<one value per measured frame>, ..]}` (keystroke to frame for the keystroke
//! benches, the decoration pass for `decorations_50k_words`, frame submit for `gpu_present`; the values gpui's bench
//! report records per frame). P99 and Max are taken over those frames. A guarded bench that writes no frames fails
//! the run. Unguarded benches may rely on criterion alone: `<CRITERION_HOME>/<bench id>/new/sample.json` is turned
//! into per-iteration times and compared with the baseline (P99), as a regression check only.
//!
//! A bench is named by its id, matched against [`BUDGETS`] by its last `/` segment (so
//! `group/keystroke_essay_50k_words` is guarded too).
//!
//! # Baselines and machines
//!
//! Timings only compare on the same machine. The baseline file ([`BASELINE_FILE`], or the file named by
//! [`BASELINE_ENV`]) keeps one set of numbers per machine id (the CPU and its thread count, or [`MACHINE_ENV`]) and
//! names the reference machine, the target PC whose numbers the §10 budgets are judged on:
//! `{"reference": "<machine id>", "machines": {"<machine id>": {"<bench id>": <ms>, ..}, ..}}`.
//! `--update-baseline` records the current machine's numbers; the first local run (not under CI, which sets `CI`)
//! also makes that machine the reference.
//!
//! On the reference machine a run fails when a guarded bench regresses more than [`MAX_REGRESSION`] against its
//! baseline, exceeds its budget, did not run or has no baseline. On any other machine (a hosted CI runner) the
//! budgets and the GPU benches ([`GPU_BENCHES`]) are not judged, and the regression limit applies against that
//! machine's own numbers: CI records the base commit's numbers on the same runner first (an A/B run through
//! [`BASELINE_ENV`], see `.github/workflows/ci.yml`); without them the timings are printed but not compared. Every run
//! also fails when the `InputEditsEvent` check finds a call.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::Context;
use serde::{Deserialize, Serialize};

use crate::contracts::Finding;
use crate::lex::{Delim, Tree};

/// The event whose handlers must not read the whole document synchronously (§10, §5 rope snapshots).
const EVENT: &str = "InputEditsEvent";

/// The environment variable naming the folder where a bench writes its per-frame samples (see the module docs).
pub const FRAMES_DIR_ENV: &str = "CB_BENCH_FRAMES_DIR";

/// The environment variable that replaces [`BASELINE_FILE`] (an absolute path, or one relative to the workspace root).
pub const BASELINE_ENV: &str = "CB_BENCH_BASELINE";

/// The environment variable that replaces the detected machine id.
pub const MACHINE_ENV: &str = "CB_BENCH_MACHINE";

/// Guarded benches that need the GPU: judged only on the reference machine.
pub const GPU_BENCHES: &[&str] = &["gpu_present"];

/// gpui's bench harness swaps criterion's measurement (instructions, allocations, ..) when this is set; bench-guard
/// removes it so the numbers are wall time.
const GPUI_MEASUREMENT_ENV: &str = "BENCH_MEASUREMENT";

/// Largest allowed regression against the committed baseline (20%).
pub const MAX_REGRESSION: f64 = 0.20;

/// The committed baseline, relative to the workspace root.
pub const BASELINE_FILE: &str = "xtask/bench-baseline.json";

/// Which statistic of a bench is compared.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stat {
    /// 99th percentile of the bench's frames.
    P99,
    /// Slowest frame (no frame over the budget).
    Max,
}

/// One guarded bench and its §10 budget.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Budget {
    /// Bench name.
    pub bench: &'static str,
    /// The statistic compared.
    pub stat: Stat,
    /// §10 budget in milliseconds; `None` = guarded only against the baseline.
    pub budget_ms: Option<f64>,
}

/// The guarded benches (§10 "CI bench guard").
pub const BUDGETS: &[Budget] = &[
    Budget {
        bench: "keystroke_paragraph_2000_words",
        stat: Stat::P99,
        budget_ms: Some(4.0),
    },
    Budget {
        bench: "keystroke_essay_50k_words",
        stat: Stat::P99,
        budget_ms: Some(4.0),
    },
    Budget {
        bench: "decorations_50k_words",
        stat: Stat::Max,
        budget_ms: Some(8.0),
    },
    Budget {
        bench: "ime_marked_text_round_trip",
        stat: Stat::P99,
        budget_ms: None,
    },
    Budget {
        bench: "gpu_present",
        stat: Stat::P99,
        budget_ms: None,
    },
];

/// One measured value.
#[derive(Clone, Debug, PartialEq)]
pub struct Measurement {
    /// Bench name.
    pub bench: String,
    /// The compared statistic, in milliseconds.
    pub value_ms: f64,
}

/// A bench that regressed more than [`MAX_REGRESSION`] or exceeded its budget.
#[derive(Clone, Debug, PartialEq)]
pub struct Regression {
    /// Bench name.
    pub bench: String,
    /// Baseline value, if the bench has one.
    pub baseline_ms: Option<f64>,
    /// Current value.
    pub current_ms: f64,
    /// The §10 budget, if any.
    pub budget_ms: Option<f64>,
}

/// The [`BUDGETS`] entry guarding the bench with criterion id `id` (matched on the id or its last segment).
pub fn budget_for(id: &str) -> Option<&'static Budget> {
    let last = id.rsplit('/').next().unwrap_or(id);
    BUDGETS.iter().find(|b| b.bench == id || b.bench == last)
}

/// True for a [`GPU_BENCHES`] bench id (matched on its last segment).
fn is_gpu(id: &str) -> bool {
    let last = id.rsplit('/').next().unwrap_or(id);
    GPU_BENCHES.contains(&last)
}

/// Compares `current` with `baseline` and [`BUDGETS`] (pure): a bench regresses when it is more than
/// [`MAX_REGRESSION`] slower than its baseline, or slower than its budget.
pub fn compare(baseline: &[Measurement], current: &[Measurement]) -> Vec<Regression> {
    compare_with(baseline, current, true)
}

/// [`compare`], with the §10 budgets applied only when `budgets` (on the reference machine).
fn compare_with(
    baseline: &[Measurement],
    current: &[Measurement],
    budgets: bool,
) -> Vec<Regression> {
    current
        .iter()
        .filter_map(|m| {
            let baseline_ms = baseline
                .iter()
                .find(|b| b.bench == m.bench)
                .map(|b| b.value_ms);
            let budget_ms = budget_for(&m.bench)
                .and_then(|b| b.budget_ms)
                .filter(|_| budgets);
            let over_baseline =
                baseline_ms.is_some_and(|b| m.value_ms > b * (1.0 + MAX_REGRESSION));
            let over_budget = budget_ms.is_some_and(|b| m.value_ms > b);
            (over_baseline || over_budget).then(|| Regression {
                bench: m.bench.clone(),
                baseline_ms,
                current_ms: m.value_ms,
                budget_ms,
            })
        })
        .collect()
}

/// The statistic `stat` of `samples_ms` (frames, or per-iteration times; P99 by nearest rank); `None` without samples.
pub fn statistic(samples_ms: &[f64], stat: Stat) -> Option<f64> {
    let mut sorted: Vec<f64> = samples_ms
        .iter()
        .copied()
        .filter(|v| v.is_finite())
        .collect();
    if sorted.is_empty() {
        return None;
    }
    sorted.sort_by(f64::total_cmp);
    match stat {
        Stat::Max => sorted.last().copied(),
        Stat::P99 => {
            // Nearest rank: the smallest value with at least 99% of the samples at or below it.
            let rank = (sorted.len() * 99).div_ceil(100).max(1);
            sorted.get(rank - 1).copied()
        }
    }
}

// ---- The InputEditsEvent check -------------------------------------------------------------------------------------

/// The body of a closure or match arm starting at `seq[start]`: a block's contents, or the expression up to the next
/// top-level `,` or `;`.
fn body_at(seq: &[Tree], start: usize) -> &[Tree] {
    let mut start = start;
    if seq.get(start).is_some_and(|t| t.is("->")) {
        // `|..| -> T { .. }`: the body is the next block.
        if let Some(k) = seq[start..]
            .iter()
            .position(|t| t.group_of(Delim::Brace).is_some())
        {
            start += k;
        }
    }
    if let Some(g) = seq.get(start).and_then(|t| t.group_of(Delim::Brace)) {
        return &g.trees;
    }
    let end = seq[start.min(seq.len())..]
        .iter()
        .position(|t| t.is(",") || t.is(";"))
        .map_or(seq.len(), |p| start + p);
    &seq[start.min(end)..end]
}

/// True when the paren group at `parent[g]` is a function's parameter list (`fn name<..>(..)`).
fn is_fn_params(parent: &[Tree], g: usize) -> bool {
    parent[..g]
        .iter()
        .rev()
        .take_while(|t| !t.is(";") && t.group_of(Delim::Brace).is_none())
        .any(|t| t.is_ident("fn"))
}

/// The handler body for an [`EVENT`] mention just before `seq[from]` (see [`input_edits_guard`]).
fn handler_after<'a>(
    seq: &'a [Tree],
    from: usize,
    parents: &[(&'a [Tree], usize)],
) -> Option<&'a [Tree]> {
    let mut saw_eq = false;
    let mut k = from;
    while k < seq.len() {
        let t = &seq[k];
        if t.is(";") {
            return None;
        }
        if t.is("|") || t.is("=>") {
            // The end of a closure's parameters, or of a match arm's pattern.
            return Some(body_at(seq, k + 1));
        }
        if t.is("=") {
            saw_eq = true;
        }
        if let Some(g) = t.group_of(Delim::Brace) {
            let after_path = k > 0 && (seq[k - 1].ident().is_some() || seq[k - 1].is(">"));
            if !after_path || saw_eq {
                // A block after `if let P = e`, `let P = e else`, or after the parameters.
                return Some(&g.trees);
            }
            if seq.get(k + 1).is_none_or(|n| n.is("=>")) {
                // A struct pattern: the body follows `=>`, here or (when the pattern ends its group) after the group.
                k += 1;
                continue;
            }
            // A struct literal, a type definition or an impl block: not a handler.
            return None;
        }
        if let Some(g) = t.group_of(Delim::Paren)
            && let Some(open) = g.trees.iter().position(|x| x.is("|"))
            && let Some(close) = g.trees[open + 1..].iter().position(|x| x.is("|"))
        {
            // `subscribe::<.., InputEditsEvent>(&input, |..| ..)`.
            return Some(body_at(&g.trees, open + 1 + close + 1));
        }
        k += 1;
    }
    // The mention ended its group: a function's parameters, or a nested pattern or argument.
    let (&(parent, g), rest) = parents.split_last()?;
    if is_fn_params(parent, g) {
        return parent[g + 1..]
            .iter()
            .take_while(|t| !t.is(";"))
            .find_map(|t| t.group_of(Delim::Brace))
            .map(|b| b.trees.as_slice());
    }
    handler_after(parent, g + 1, rest)
}

/// Every handler body for [`EVENT`] in `seq`, at any depth.
fn handlers<'a>(
    seq: &'a [Tree],
    parents: &mut Vec<(&'a [Tree], usize)>,
    out: &mut Vec<&'a [Tree]>,
) {
    for (i, t) in seq.iter().enumerate() {
        if t.is_ident(EVENT)
            && let Some(body) = handler_after(seq, i + 1, parents)
        {
            out.push(body);
        }
        if let Some(g) = t.group() {
            parents.push((seq, i));
            handlers(&g.trees, parents, out);
            parents.pop();
        }
    }
}

/// `seq[i]` is the identifier `name` followed by an empty argument list.
fn is_empty_call(seq: &[Tree], i: usize, name: &str) -> bool {
    seq.get(i).is_some_and(|t| t.is_ident(name))
        && seq
            .get(i + 1)
            .and_then(|g| g.group_of(Delim::Paren))
            .is_some_and(|g| g.trees.is_empty())
}

/// The end (exclusive) of deferred code starting at `seq[i]`: an `async [move] { .. }` block, or an
/// `async [move] |..| body` closure (its body is a block, `-> T { .. }`, or an expression up to the next `,` or `;`).
fn deferred_end(seq: &[Tree], i: usize) -> Option<usize> {
    if !seq.get(i).is_some_and(|t| t.is_ident("async")) {
        return None;
    }
    let mut j = i + 1;
    if seq.get(j).is_some_and(|t| t.is_ident("move")) {
        j += 1;
    }
    if seq.get(j).and_then(|t| t.group_of(Delim::Brace)).is_some() {
        return Some(j + 1);
    }
    if !seq.get(j).is_some_and(|t| t.is("|")) {
        return None;
    }
    let close = j + 1 + seq[j + 1..].iter().position(|t| t.is("|"))?;
    let k = close + 1;
    if seq.get(k).is_some_and(|t| t.is("->")) {
        let block = k + seq[k..]
            .iter()
            .position(|t| t.group_of(Delim::Brace).is_some())?;
        return Some(block + 1);
    }
    if seq.get(k).and_then(|t| t.group_of(Delim::Brace)).is_some() {
        return Some(k + 1);
    }
    Some(
        seq[k.min(seq.len())..]
            .iter()
            .position(|t| t.is(",") || t.is(";"))
            .map_or(seq.len(), |p| k + p),
    )
}

/// Synchronous whole-document reads in a handler body: `(line, call)`. Only deferred code is skipped: `async` blocks
/// and the bodies of `async` closures, which a `spawn` runs later. Everything else counts, including a `spawn` call's
/// other arguments: they are evaluated on the UI thread before the task is spawned.
fn sync_reads(body: &[Tree], out: &mut Vec<(usize, &'static str)>) {
    let mut i = 0;
    while i < body.len() {
        if let Some(end) = deferred_end(body, i) {
            i = end.max(i + 1);
            continue;
        }
        let t = &body[i];
        if t.is(".") {
            if is_empty_call(body, i + 1, "text")
                && body.get(i + 3).is_some_and(|d| d.is("."))
                && is_empty_call(body, i + 4, "to_string")
            {
                out.push((body[i + 1].line(), ".text().to_string()"));
            }
            if is_empty_call(body, i + 1, "value") {
                out.push((body[i + 1].line(), ".value()"));
            }
        }
        if let Some(g) = t.group() {
            sync_reads(&g.trees, out);
        }
        i += 1;
    }
}

/// The `InputEditsEvent` grep check over the UI crates' sources (no findings while they do not exist).
///
/// A handler is the body that follows a mention of `InputEditsEvent`: the closure whose parameters name it
/// (`cx.subscribe_in(&input, window, |this, _, event: &InputEditsEvent, window, cx| { .. })`), the function whose
/// parameters name it, or the match arm or `if let` whose pattern names it. Test code is skipped.
///
/// # Errors
///
/// A source file cannot be read.
pub fn input_edits_guard(root: &Path) -> anyhow::Result<Vec<Finding>> {
    let dirs = crate::scan::src_dirs(root, &["ui", "app"], &[])
        .with_context(|| format!("listing the UI packages of {}", root.display()))?;
    let mut findings = Vec::new();
    for (rel, trees) in crate::contracts::read_sources(root, &dirs)? {
        let mut bodies = Vec::new();
        handlers(&trees, &mut Vec::new(), &mut bodies);
        let mut reads = Vec::new();
        for body in bodies {
            sync_reads(body, &mut reads);
        }
        reads.sort_unstable();
        reads.dedup();
        for (line, call) in reads {
            findings.push(Finding {
                path: PathBuf::from(&rel),
                line,
                message: format!(
                    "`{call}` in an {EVENT} handler copies the whole document on the UI thread; take the rope \
                     snapshot and convert it on the background executor (DESIGN §10)"
                ),
            });
        }
    }
    Ok(findings)
}

// ---- Running the benches -------------------------------------------------------------------------------------------

/// The baseline file (see the module docs).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct BaselineFile {
    /// The machine whose numbers the §10 budgets are judged on (the target PC).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reference: Option<String>,
    /// Machine id -> bench id -> compared statistic in milliseconds.
    #[serde(default)]
    machines: BTreeMap<String, BTreeMap<String, f64>>,
}

impl BaselineFile {
    /// The baseline measurements recorded on `machine`, if any.
    fn for_machine(&self, machine: &str) -> Option<Vec<Measurement>> {
        self.machines.get(machine).map(|benches| {
            benches
                .iter()
                .map(|(bench, &value_ms)| Measurement {
                    bench: bench.clone(),
                    value_ms,
                })
                .collect()
        })
    }

    /// True when `machine` is the reference machine; with none recorded yet, any machine outside CI is.
    fn is_reference(&self, machine: &str, ci: bool) -> bool {
        self.reference.as_deref().map_or(!ci, |r| r == machine)
    }

    /// Records `current` as `machine`'s numbers; outside CI, the first recorded machine becomes the reference.
    fn record(&mut self, machine: &str, current: &[Measurement], ci: bool) {
        self.machines.insert(
            machine.to_string(),
            current
                .iter()
                .map(|m| (m.bench.clone(), m.value_ms))
                .collect(),
        );
        if self.reference.is_none() && !ci {
            self.reference = Some(machine.to_string());
        }
    }
}

/// A bench's per-frame samples, one JSON file per bench in the [`FRAMES_DIR_ENV`] folder.
#[derive(Deserialize)]
struct FrameSamples {
    /// The bench id.
    bench: String,
    /// One value per measured frame, in milliseconds.
    frames_ms: Vec<f64>,
}

/// Criterion's `new/sample.json`.
#[derive(Deserialize)]
struct CriterionSample {
    iters: Vec<f64>,
    times: Vec<f64>,
}

/// Reads every `*.json` in `frames_dir` (see [`FrameSamples`]): bench id -> frame times in milliseconds.
fn read_frames(frames_dir: &Path) -> anyhow::Result<BTreeMap<String, Vec<f64>>> {
    let mut out: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let Ok(entries) = std::fs::read_dir(frames_dir) else {
        return Ok(out);
    };
    for entry in entries {
        let path = entry?.path();
        if !path.is_file() || path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        let s: FrameSamples =
            serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
        out.entry(s.bench).or_default().extend(s.frames_ms);
    }
    Ok(out)
}

/// Reads every `<id>/new/sample.json` under `criterion_home`: bench id -> per-iteration times in milliseconds (each
/// sample's total divided by its iteration count).
fn read_criterion(criterion_home: &Path) -> anyhow::Result<BTreeMap<String, Vec<f64>>> {
    let mut out = BTreeMap::new();
    let mut stack = vec![criterion_home.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries {
            let path = entry?.path();
            if !path.is_dir() {
                continue;
            }
            let sample = path.join("new").join("sample.json");
            if sample.is_file() {
                let text = std::fs::read_to_string(&sample)
                    .with_context(|| format!("reading {}", sample.display()))?;
                let s: CriterionSample = serde_json::from_str(&text)
                    .with_context(|| format!("parsing {}", sample.display()))?;
                let per_iter_ms: Vec<f64> = s
                    .times
                    .iter()
                    .zip(&s.iters)
                    .filter(|(_, n)| **n > 0.0)
                    .map(|(t, n)| t / n / 1e6)
                    .collect();
                out.insert(crate::scan::rel(criterion_home, &path), per_iter_ms);
            } else if path.file_name().is_some_and(|n| n != "report") {
                stack.push(path);
            }
        }
    }
    Ok(out)
}

/// One measurement per bench (pure): guarded benches from their frames, with their [`BUDGETS`] statistic; unguarded
/// benches from their frames or, without frames, from criterion's per-iteration times (P99). Also returns the guarded
/// benches that ran under criterion but wrote no frames.
fn measure(
    frames: &BTreeMap<String, Vec<f64>>,
    iterations: &BTreeMap<String, Vec<f64>>,
) -> (Vec<Measurement>, Vec<String>) {
    let mut out = Vec::new();
    let mut missing = Vec::new();
    for (id, samples) in frames {
        let stat = budget_for(id).map_or(Stat::P99, |b| b.stat);
        if let Some(value_ms) = statistic(samples, stat) {
            out.push(Measurement {
                bench: id.clone(),
                value_ms,
            });
        }
    }
    for (id, samples) in iterations
        .iter()
        .filter(|(id, _)| !frames.contains_key(*id))
    {
        if budget_for(id).is_some() {
            missing.push(id.clone());
        } else if let Some(value_ms) = statistic(samples, Stat::P99) {
            out.push(Measurement {
                bench: id.clone(),
                value_ms,
            });
        }
    }
    out.sort_by(|a, b| a.bench.cmp(&b.bench));
    (out, missing)
}

/// The `(package, bench target)` pairs of the `ui/*` and `app/*` members.
fn bench_targets(meta: &crate::metadata::Metadata) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = meta
        .packages
        .iter()
        .filter(|p| matches!(meta.top_dir(p).as_deref(), Some("ui" | "app")))
        .flat_map(|p| {
            p.targets
                .iter()
                .filter(|t| t.kind.iter().any(|k| k == "bench"))
                .map(|t| (p.name.clone(), t.name.clone()))
        })
        .collect();
    out.sort();
    out
}

fn print_findings(findings: &[Finding]) {
    if findings.is_empty() {
        println!("bench-guard: no synchronous whole-document reads in {EVENT} handlers");
        return;
    }
    eprintln!(
        "bench-guard: {} synchronous read(s) in {EVENT} handlers:",
        findings.len()
    );
    for f in findings {
        eprintln!("  {f}");
    }
}

/// Judges `current` against `baseline` (`None` = none for this machine): prints a line per bench and returns whether
/// the guarded benches ran, have a baseline (when there is one for this machine) and are within limits. On the
/// reference machine (`reference`) the §10 budgets apply and the GPU benches are judged; elsewhere only the regression
/// limit applies and the GPU benches are skipped.
fn judge(baseline: Option<&[Measurement]>, current: &[Measurement], reference: bool) -> bool {
    let judged = |bench: &str| reference || !is_gpu(bench);
    let current: Vec<Measurement> = current
        .iter()
        .filter(|m| judged(&m.bench))
        .cloned()
        .collect();
    let mut ok = true;
    for b in BUDGETS.iter().filter(|b| judged(b.bench)) {
        if !current
            .iter()
            .any(|m| budget_for(&m.bench).is_some_and(|g| g.bench == b.bench))
        {
            eprintln!("  guarded bench `{}` did not run", b.bench);
            ok = false;
        }
    }
    let regressions = compare_with(baseline.unwrap_or_default(), &current, reference);
    for m in &current {
        let base = baseline
            .and_then(|bs| bs.iter().find(|b| b.bench == m.bench))
            .map(|b| b.value_ms);
        let guarded = budget_for(&m.bench).is_some();
        let status = if regressions.iter().any(|r| r.bench == m.bench) {
            ok = false;
            "REGRESSED"
        } else if base.is_none() && baseline.is_some() && guarded && reference {
            ok = false;
            "NO BASELINE"
        } else if base.is_none() && baseline.is_some() {
            // Elsewhere (a CI A/B run) a bench the base commit did not have is new, not a failure.
            "new"
        } else {
            "ok"
        };
        let base_text = base.map_or_else(|| "-".to_string(), |b| format!("{b:.3} ms"));
        let budget_text = budget_for(&m.bench)
            .and_then(|b| b.budget_ms)
            .filter(|_| reference)
            .map_or_else(|| "-".to_string(), |b| format!("{b:.1} ms"));
        println!(
            "  {:<40} {:>10.3} ms   baseline {:>10}   budget {:>8}   {status}",
            m.bench, m.value_ms, base_text, budget_text
        );
    }
    ok
}

/// This machine's id in the baseline file: [`MACHINE_ENV`] if set, else the CPU (`PROCESSOR_IDENTIFIER` on Windows,
/// the architecture elsewhere) and its thread count. A hosted CI runner gets an id of its own, so its numbers are never
/// compared with the reference machine's.
fn machine_id() -> String {
    if let Some(id) = std::env::var_os(MACHINE_ENV).filter(|v| !v.is_empty()) {
        return id.to_string_lossy().into_owned();
    }
    let cpu = std::env::var("PROCESSOR_IDENTIFIER")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| std::env::consts::ARCH.to_string());
    let threads = std::thread::available_parallelism().map_or(0, std::num::NonZero::get);
    format!("{}; {threads} threads", cpu.trim())
}

/// True under CI (GitHub Actions and most CI services set `CI`).
fn in_ci() -> bool {
    std::env::var_os("CI").is_some_and(|v| !v.is_empty() && v != "false" && v != "0")
}

/// The baseline file: [`BASELINE_ENV`] if set (relative to `root`), else [`BASELINE_FILE`].
fn baseline_path(root: &Path) -> PathBuf {
    match std::env::var_os(BASELINE_ENV).filter(|v| !v.is_empty()) {
        Some(p) => root.join(PathBuf::from(p)),
        None => root.join(BASELINE_FILE),
    }
}

/// Reads the baseline file; a missing file is an empty one.
fn read_baseline(path: &Path) -> anyhow::Result<BaselineFile> {
    match std::fs::read_to_string(path) {
        Ok(text) => {
            serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BaselineFile::default()),
        Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
    }
}

/// Clears (or creates) an output folder for one bench run.
fn fresh_dir(dir: &Path) -> anyhow::Result<()> {
    if dir.exists() {
        std::fs::remove_dir_all(dir).with_context(|| format!("clearing {}", dir.display()))?;
    }
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))
}

/// `cargo xtask bench-guard [--update-baseline]`; returns whether everything is within limits.
///
/// # Errors
///
/// The benches could not be run or the baseline cannot be read or written.
pub fn run(root: &Path, update_baseline: bool) -> anyhow::Result<bool> {
    let findings = input_edits_guard(root)?;
    print_findings(&findings);
    let meta = crate::metadata::load(root)?;
    let targets = bench_targets(&meta);
    if targets.is_empty() {
        println!(
            "bench-guard: nothing to measure: no ui/* or app/* crate has benches yet (the editor benches arrive with \
             the UI redesign, DESIGN §10)"
        );
        return Ok(findings.is_empty());
    }

    let target_dir = meta
        .target_directory
        .clone()
        .unwrap_or_else(|| root.join("target"));
    let home = target_dir.join("xtask").join("criterion");
    let frames_dir = target_dir.join("xtask").join("frames");
    fresh_dir(&home)?;
    fresh_dir(&frames_dir)?;
    for (package, bench) in &targets {
        println!("bench-guard: cargo bench -p {package} --bench {bench}");
        let args = ["bench", "--locked", "-p", package, "--bench", bench];
        let envs = [
            ("CRITERION_HOME", home.as_os_str()),
            (FRAMES_DIR_ENV, frames_dir.as_os_str()),
        ];
        if !crate::cmd::cargo_status_with(root, &args, &envs, &[GPUI_MEASUREMENT_ENV])? {
            anyhow::bail!("`cargo bench -p {package} --bench {bench}` failed");
        }
    }
    let (current, missing) = measure(&read_frames(&frames_dir)?, &read_criterion(&home)?);
    for id in &missing {
        eprintln!(
            "bench-guard: `{id}` is guarded but wrote no per-frame samples: the §10 budgets are per frame, so the \
             bench must write {{\"bench\", \"frames_ms\"}} JSON into ${FRAMES_DIR_ENV}"
        );
    }

    let baseline_path = baseline_path(root);
    let mut file = read_baseline(&baseline_path)?;
    let machine = machine_id();
    let ci = in_ci();
    let reference = file.is_reference(&machine, ci);
    println!(
        "bench-guard: machine `{machine}`: {}",
        if reference {
            "the reference machine (DESIGN §10 budgets apply)"
        } else {
            "not the reference machine (only the regression limit applies; GPU benches are not judged)"
        }
    );

    if update_baseline {
        file.record(&machine, &current, ci);
        let json = serde_json::to_string_pretty(&file)?;
        std::fs::write(&baseline_path, json + "\n")
            .with_context(|| format!("writing {}", baseline_path.display()))?;
        println!(
            "bench-guard: recorded {} bench(es) for this machine in {}",
            current.len(),
            baseline_path.display()
        );
        let ok = judge(None, &current, reference);
        return Ok(ok && missing.is_empty() && findings.is_empty());
    }

    let baseline = file.for_machine(&machine);
    if baseline.is_none() {
        if reference {
            eprintln!(
                "bench-guard: no baseline for this machine in {}; record one with \
                 `cargo xtask bench-guard --update-baseline`",
                baseline_path.display()
            );
        } else {
            println!(
                "bench-guard: no baseline for this machine in {}: timings are printed, not compared",
                baseline_path.display()
            );
        }
    }
    println!(
        "bench-guard: {} bench(es), limit +{:.0}% over baseline:",
        current.len(),
        MAX_REGRESSION * 100.0
    );
    let ok = judge(baseline.as_deref(), &current, reference);
    Ok(ok && missing.is_empty() && (baseline.is_some() || !reference) && findings.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lex::lex;
    use crate::scan::TempTree;

    fn m(bench: &str, value_ms: f64) -> Measurement {
        Measurement {
            bench: bench.to_string(),
            value_ms,
        }
    }

    #[test]
    fn compare_flags_regressions_and_budgets() {
        let baseline = [
            m("keystroke_essay_50k_words", 1.0),
            m("gpu_present", 2.0),
            m("other", 1.0),
        ];
        let current = [
            m("keystroke_essay_50k_words", 1.2), // exactly +20%: allowed
            m("gpu_present", 2.5),               // +25%: regression, no budget
            m("other", 1.1),                     // fine
            m("decorations_50k_words", 9.0),     // no baseline, over its 8 ms budget
            m("group/keystroke_paragraph_2000_words", 3.9), // within budget, no baseline
            m("ime_marked_text_round_trip", 50.0), // no baseline, no budget
        ];
        let r = compare(&baseline, &current);
        assert_eq!(
            r,
            [
                Regression {
                    bench: "gpu_present".into(),
                    baseline_ms: Some(2.0),
                    current_ms: 2.5,
                    budget_ms: None,
                },
                Regression {
                    bench: "decorations_50k_words".into(),
                    baseline_ms: None,
                    current_ms: 9.0,
                    budget_ms: Some(8.0),
                },
            ]
        );
        // Over budget even though within 20% of the baseline.
        let r = compare(
            &[m("keystroke_essay_50k_words", 3.8)],
            &[m("keystroke_essay_50k_words", 4.1)],
        );
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].budget_ms, Some(4.0));
        assert!(compare(&[], &[]).is_empty());
    }

    #[test]
    fn judge_requires_every_guarded_bench_and_its_baseline() {
        let all: Vec<Measurement> = BUDGETS.iter().map(|b| m(b.bench, 1.0)).collect();
        assert!(judge(Some(&all), &all, true));
        // Recording a baseline (no file yet) only checks that the guarded benches ran and fit their budgets.
        assert!(judge(None, &all, true));
        // A guarded bench that did not run.
        assert!(!judge(Some(&all), &all[1..], true));
        // A guarded bench without a baseline entry.
        assert!(!judge(Some(&all[1..]), &all, true));
        // An unguarded extra bench needs no baseline.
        let mut extra = all.clone();
        extra.push(m("group/scroll_40px", 3.0));
        assert!(judge(Some(&all), &extra, true));
        // A regression.
        let mut slow = all.clone();
        slow[0].value_ms = 1.5;
        assert!(!judge(Some(&all), &slow, true));
    }

    #[test]
    fn other_machines_skip_budgets_and_gpu_benches() {
        let all: Vec<Measurement> = BUDGETS.iter().map(|b| m(b.bench, 1.0)).collect();
        let cpu_only: Vec<Measurement> =
            all.iter().filter(|x| !is_gpu(&x.bench)).cloned().collect();
        // Over the 4 ms budget, but a slow runner is not the target PC: only the regression limit applies.
        let mut slow_runner: Vec<Measurement> =
            cpu_only.iter().map(|x| m(&x.bench, 10.0)).collect();
        assert!(judge(Some(&slow_runner), &slow_runner, false));
        assert!(!judge(Some(&slow_runner), &slow_runner, true));
        // No GPU on the runner: gpu_present is not required there.
        assert!(judge(None, &cpu_only, false));
        assert!(!judge(None, &cpu_only, true));
        // A guarded bench the base commit did not have is new in an A/B run, but a gap on the reference machine.
        assert!(judge(Some(&slow_runner[1..]), &slow_runner, false));
        assert!(!judge(Some(&all[1..]), &all, true));
        // A regression on the same runner (A/B) still fails.
        let base = slow_runner.clone();
        slow_runner[0].value_ms = 12.5;
        assert!(!judge(Some(&base), &slow_runner, false));
    }

    #[test]
    fn baselines_are_kept_per_machine() {
        let mut file = BaselineFile::default();
        // The first local recording makes this machine the reference; a CI recording never does.
        file.record("runner", &[m("a", 1.0)], true);
        assert_eq!(file.reference, None);
        assert!(file.is_reference("pc", false));
        assert!(!file.is_reference("runner", true));
        file.record("pc", &[m("a", 2.0)], false);
        file.record("laptop", &[m("a", 3.0)], false);
        assert_eq!(file.reference.as_deref(), Some("pc"));
        assert!(file.is_reference("pc", true));
        assert!(!file.is_reference("laptop", false));
        assert_eq!(file.for_machine("runner"), Some(vec![m("a", 1.0)]));
        assert_eq!(file.for_machine("pc"), Some(vec![m("a", 2.0)]));
        assert_eq!(file.for_machine("other"), None);
        assert!(!machine_id().is_empty());
    }

    #[test]
    fn statistics() {
        let samples: Vec<f64> = (1..=200).map(f64::from).collect();
        assert_eq!(statistic(&samples, Stat::P99), Some(198.0));
        assert_eq!(statistic(&samples, Stat::Max), Some(200.0));
        assert_eq!(statistic(&[5.0, 1.0, 3.0], Stat::P99), Some(5.0));
        assert_eq!(statistic(&[2.0], Stat::P99), Some(2.0));
        assert_eq!(statistic(&[], Stat::Max), None);
        assert_eq!(statistic(&[f64::NAN], Stat::Max), None);
    }

    #[test]
    fn budgets_match_by_last_segment() {
        assert_eq!(
            budget_for("benches/decorations_50k_words").map(|b| b.stat),
            Some(Stat::Max)
        );
        assert_eq!(
            budget_for("keystroke_essay_50k_words").and_then(|b| b.budget_ms),
            Some(4.0)
        );
        assert!(budget_for("unrelated").is_none());
        assert_eq!(BUDGETS.len(), 5);
    }

    #[test]
    fn reads_criterion_samples() {
        let t = TempTree::new(
            "bench",
            &[
                // 2 samples: 1 ms and 3 ms per iteration.
                (
                    "keystroke_essay_50k_words/new/sample.json",
                    r#"{"sampling_mode":"Linear","iters":[10.0,20.0],"times":[10000000.0,60000000.0]}"#,
                ),
                (
                    "keystroke_essay_50k_words/base/sample.json",
                    r#"{"iters":[1.0],"times":[1.0]}"#,
                ),
                (
                    "group/decorations_50k_words/new/sample.json",
                    r#"{"iters":[1.0,1.0,1.0],"times":[2000000.0,9000000.0,1000000.0]}"#,
                ),
                ("report/index.html", ""),
            ],
        );
        let got = read_criterion(&t.0).unwrap();
        assert_eq!(
            got,
            BTreeMap::from([
                (
                    "group/decorations_50k_words".to_string(),
                    vec![2.0, 9.0, 1.0]
                ),
                ("keystroke_essay_50k_words".to_string(), vec![1.0, 3.0]),
            ])
        );
    }

    #[test]
    fn guarded_benches_are_measured_per_frame() {
        let t = TempTree::new(
            "bench",
            &[
                (
                    "a.json",
                    r#"{"bench": "keystroke_essay_50k_words", "frames_ms": [1.0, 1.0, 1.0, 20.0]}"#,
                ),
                (
                    "b.json",
                    r#"{"bench": "group/decorations_50k_words", "frames_ms": [2.0, 9.5]}"#,
                ),
                ("notes.txt", "ignored"),
            ],
        );
        let frames = read_frames(&t.0).unwrap();
        // Criterion's per-iteration means hide the 20 ms frame (and are not used for guarded benches).
        let iterations = BTreeMap::from([
            ("keystroke_essay_50k_words".to_string(), vec![1.2, 1.3]),
            ("keystroke_paragraph_2000_words".to_string(), vec![0.5]),
            ("group/scroll_40px".to_string(), vec![1.0, 2.0]),
        ]);
        let (got, missing) = measure(&frames, &iterations);
        assert_eq!(
            got,
            [
                m("group/decorations_50k_words", 9.5),
                m("group/scroll_40px", 2.0),
                m("keystroke_essay_50k_words", 20.0),
            ]
        );
        assert_eq!(missing, ["keystroke_paragraph_2000_words"]);
        assert!(read_frames(&t.0.join("missing")).unwrap().is_empty());
    }

    fn reads_in(src: &str) -> Vec<(usize, &'static str)> {
        let trees = crate::items::strip_test_code(&lex(src));
        let mut bodies = Vec::new();
        handlers(&trees, &mut Vec::new(), &mut bodies);
        let mut out = Vec::new();
        for b in bodies {
            sync_reads(b, &mut out);
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    #[test]
    fn input_edits_handlers_are_checked() {
        let src = r#"
use crate::input::InputEditsEvent;
impl EventEmitter<InputEditsEvent> for InputState {}
fn emit(&mut self, cx: &mut Context<Self>) {
    cx.emit(InputEditsEvent { text: self.text().to_string() });
}
fn new(input: &Entity<InputState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
    cx.subscribe_in(input, window, |this, input, event: &InputEditsEvent, window, cx| {
        let snapshot = input.read(cx).rope().clone();
        let words = input.read(cx).text().to_string();
        cx.spawn(async move |_, _| { let s = snapshot.text().to_string(); });
        let later = async move { input.value() };
    }).detach();
    cx.subscribe(input, |this, input, _: &InputEditsEvent, cx| this.count = input.read(cx).value().len()).detach();
    Self { other: field.value() }
}
fn on_edits(&mut self, _: Entity<InputState>, event: &InputEditsEvent, cx: &mut Context<Self>) -> Foo {
    self.state.read(cx).value();
}
fn route(&mut self, event: &AnyEvent) {
    match event {
        AnyEvent::Edits(InputEditsEvent { edits }) => { self.save(self.input.value()); }
        AnyEvent::Other => { self.input.value(); }
    }
    if let InputEditsEvent::Replaced(e) = event { e.text().to_string(); }
}
#[cfg(test)]
mod tests { fn t() { cx.subscribe(i, |_, _, _: &InputEditsEvent, _| i.value()); } }
"#;
        let got = reads_in(src);
        assert_eq!(
            got,
            [
                (10, ".text().to_string()"),
                (14, ".value()"),
                (18, ".value()"),
                (22, ".value()"),
                (25, ".text().to_string()"),
            ]
        );
    }

    #[test]
    fn guard_scans_only_ui_and_app_sources() {
        let t = TempTree::new(
            "bench",
            &[
                (
                    "ui/cb-ui-editor/src/lib.rs",
                    "fn f(e: &InputEditsEvent) { s.value(); }",
                ),
                (
                    "crates/cb-core/src/lib.rs",
                    "fn f(e: &InputEditsEvent) { s.value(); }",
                ),
                ("app/common-book/src/main.rs", "fn main() {}"),
            ],
        );
        let f = input_edits_guard(&t.0).unwrap();
        assert_eq!(f.len(), 1, "{f:?}");
        assert_eq!(f[0].path, PathBuf::from("ui/cb-ui-editor/src/lib.rs"));
        assert!(f[0].message.contains(".value()"));
        assert!(input_edits_guard(&t.0.join("nothing")).unwrap().is_empty());
    }

    #[test]
    fn baseline_file_format() {
        let file: BaselineFile = serde_json::from_str(
            r#"{"reference": "pc", "machines": {"pc": {"gpu_present": 1.5}}}"#,
        )
        .unwrap();
        assert_eq!(file.reference.as_deref(), Some("pc"));
        assert_eq!(file.for_machine("pc"), Some(vec![m("gpu_present", 1.5)]));
        let back: BaselineFile =
            serde_json::from_str(&serde_json::to_string(&file).unwrap()).unwrap();
        assert_eq!(back, file);
        let empty: BaselineFile = serde_json::from_str("{}").unwrap();
        assert_eq!(empty, BaselineFile::default());
        let t = TempTree::new("bench", &[]);
        assert_eq!(
            read_baseline(&t.0.join("none.json")).unwrap(),
            BaselineFile::default()
        );
    }

    #[test]
    fn deferred_code_is_only_async_blocks_and_closures() {
        let src = r#"
fn new(input: &Entity<InputState>, cx: &mut Context<Self>) -> Self {
    cx.subscribe(input, |this, input, _: &InputEditsEvent, cx| {
        cx.background_spawn(count_words(input.read(cx).text().to_string())).detach();
        cx.spawn(async move |_, _| snapshot.text().to_string()).detach();
        cx.spawn(async |_, _| -> u32 { snapshot.value() }).detach();
        cx.spawn(|_, _| { let t = input.read(cx).value(); async move { t } }).detach();
    }).detach();
}
"#;
        assert_eq!(reads_in(src), [(4, ".text().to_string()"), (7, ".value()")]);
    }

    #[test]
    fn the_workspace_has_nothing_to_measure_yet() {
        let meta = crate::metadata::load(&crate::workspace_root()).unwrap();
        if meta
            .packages
            .iter()
            .all(|p| !matches!(meta.top_dir(p).as_deref(), Some("ui" | "app")))
        {
            assert!(bench_targets(&meta).is_empty());
        }
    }
}
