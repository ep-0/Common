//! Command-line parsing (std only; the workspace has no argument-parser dependency).

use std::path::PathBuf;

use anyhow::{Context as _, anyhow, bail};

/// Shown for `cb-eval help`, `-h`, `--help` and after an argument error.
pub const USAGE: &str = "\
cb-eval: Common Book evaluation harness (DESIGN §12)

USAGE:
    cb-eval run [OPTIONS]                 run the corpus against a live Ollama, write the report, apply the gates
    cb-eval faithful [--faithful DIR]     faithfulness-gate precision and recall on the labelled pairs (offline)
    cb-eval compare CURRENT PREVIOUS [--out DIR]
                                          re-render the report and gates from two saved runs (offline)
    cb-eval help

RUN OPTIONS:
    --corpus DIR          evaluation corpus (default eval/corpus)
    --faithful DIR        labelled faithfulness pairs (default eval/faithful)
    --out DIR             report folder (default eval/reports)
    --baseline FILE       previous run (.json) to compare with (default: the newest run in --out)
    --ollama-url URL      Ollama base URL (default: settings, then OLLAMA_HOST, then http://127.0.0.1:11434)
    --suite NAME          run only this suite; repeatable (enrich, retrieval, dialogue, faithful, latency, sweep,
                          kv-reuse; default all)
    --reruns N            reruns per note for tag stability (default 3)
    --penalties LIST      presence-penalty sweep values (default 0.5,1.0,1.5)
    --limit N             only the first N corpus notes (smoke runs)
    --offline             no scholarly requests (the retrieval suite and quote provenance are skipped)

Options also accept the --name=value form. Exit code 0 = every regression gate passed, 1 = a gate failed or the run
could not complete. Models are loaded and released only through cb-llm's lifecycle gate: a model another app has
loaded is never displaced without asking (and never when stdin is not a terminal).
";

/// Default corpus folder, relative to the workspace root.
pub const DEFAULT_CORPUS_DIR: &str = "eval/corpus";
/// Default labelled-pairs folder (owned by the `faithful` unit), relative to the workspace root.
pub const DEFAULT_FAITHFUL_DIR: &str = "eval/faithful";
/// Default report folder, relative to the workspace root.
pub const DEFAULT_OUT_DIR: &str = "eval/reports";
/// Default presence-penalty sweep (§12).
pub const DEFAULT_PRESENCE_PENALTIES: [f32; 3] = [0.5, 1.0, 1.5];
/// Default reruns per note for tag stability.
pub const DEFAULT_RERUNS: u32 = 3;
/// Largest accepted `--reruns` (each rerun is one analyze call per note).
pub const MAX_RERUNS: u32 = 20;
/// Largest accepted presence penalty (Ollama/llama.cpp accept up to 2.0).
pub const MAX_PRESENCE_PENALTY: f32 = 2.0;

/// What `cb-eval` was asked to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// `cb-eval run`: the live suites, the report and the regression gates.
    Run(RunOptions),
    /// `cb-eval faithful`: precision and recall of the faithfulness gate's hard fails on the labelled pairs. Offline.
    Faithful {
        /// Folder of `*.jsonl` labelled pairs.
        faithful_dir: PathBuf,
    },
    /// `cb-eval compare CURRENT PREVIOUS`: report and gates from two saved runs. Offline.
    Compare {
        /// The newer run (`.json` written by [`crate::report::write()`]).
        current: PathBuf,
        /// The run it is compared with.
        previous: PathBuf,
        /// Where the re-rendered Markdown goes.
        out_dir: PathBuf,
    },
    /// Print [`USAGE`].
    Help,
}

/// Options of `cb-eval run`.
#[derive(Clone, Debug, PartialEq)]
pub struct RunOptions {
    /// Evaluation corpus folder.
    pub corpus_dir: PathBuf,
    /// Labelled faithfulness pairs folder.
    pub faithful_dir: PathBuf,
    /// Report folder; each run writes `<stamp>.md` and `<stamp>.json`.
    pub out_dir: PathBuf,
    /// Previous run to compare with; `None` = the newest run in `out_dir`.
    pub baseline: Option<PathBuf>,
    /// Ollama base URL; `None` = settings, then `OLLAMA_HOST`, then `http://127.0.0.1:11434`.
    pub ollama_url: Option<String>,
    /// Suites to run, in [`Suite::ALL`] order.
    pub suites: Vec<Suite>,
    /// Reruns per note for tag stability.
    pub reruns: u32,
    /// Presence-penalty sweep values for dialogue.
    pub presence_penalties: Vec<f32>,
    /// Only the first `n` corpus notes.
    pub limit: Option<usize>,
    /// No scholarly requests (the retrieval suite is skipped and reported as such).
    pub offline: bool,
}

impl Default for RunOptions {
    fn default() -> Self {
        Self {
            corpus_dir: PathBuf::from(DEFAULT_CORPUS_DIR),
            faithful_dir: PathBuf::from(DEFAULT_FAITHFUL_DIR),
            out_dir: PathBuf::from(DEFAULT_OUT_DIR),
            baseline: None,
            ollama_url: None,
            suites: Suite::ALL.to_vec(),
            reruns: DEFAULT_RERUNS,
            presence_penalties: DEFAULT_PRESENCE_PENALTIES.to_vec(),
            limit: None,
            offline: false,
        }
    }
}

impl RunOptions {
    /// True when `suite` is selected.
    pub fn runs(&self, suite: Suite) -> bool {
        self.suites.contains(&suite)
    }
}

/// One part of `cb-eval run`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Suite {
    /// Analyze, refine, gloss, verify and provenance over the corpus: JSON-valid first try, repair and degrade rates,
    /// gate pass rate, verifier agreement, attribution accuracy, guessed authors, tag stability.
    Enrich,
    /// Scholarly fan-out plus ranking: nDCG@5 against hand-judged relevance (needs the network).
    Retrieval,
    /// Dialogue lint rates per mode.
    Dialogue,
    /// Faithfulness-gate precision and recall on the labelled pairs.
    Faithful,
    /// Latency per lane (prefill and decode speeds).
    Latency,
    /// Presence-penalty sweep scored by lint rate and repetition.
    Sweep,
    /// KV prefix reuse ratio per dialogue mode.
    KvReuse,
}

impl Suite {
    /// Every suite, in run order.
    pub const ALL: [Suite; 7] = [
        Suite::Enrich,
        Suite::Retrieval,
        Suite::Dialogue,
        Suite::Faithful,
        Suite::Latency,
        Suite::Sweep,
        Suite::KvReuse,
    ];

    /// The `--suite` name.
    pub fn name(self) -> &'static str {
        match self {
            Suite::Enrich => "enrich",
            Suite::Retrieval => "retrieval",
            Suite::Dialogue => "dialogue",
            Suite::Faithful => "faithful",
            Suite::Latency => "latency",
            Suite::Sweep => "sweep",
            Suite::KvReuse => "kv-reuse",
        }
    }

    /// Inverse of [`Suite::name`].
    pub fn from_name(name: &str) -> Option<Suite> {
        Suite::ALL.into_iter().find(|s| s.name() == name)
    }

    /// True for the suites that talk to Ollama (everything but [`Suite::Faithful`]).
    pub fn is_live(self) -> bool {
        self != Suite::Faithful
    }
}

/// Parses the arguments after the program name.
///
/// # Errors
///
/// An unknown command or option, a missing option value, or a value that does not parse; the message names it and
/// the caller prints [`USAGE`].
pub fn parse<I: IntoIterator<Item = String>>(args: I) -> anyhow::Result<Command> {
    let mut args = Args::new(args);
    let Some(command) = args.next_raw() else {
        return Ok(Command::Help);
    };
    match command.as_str() {
        "help" | "-h" | "--help" => {
            if let Some(extra) = args.next_raw() {
                bail!("unexpected argument `{extra}` after `help`");
            }
            Ok(Command::Help)
        }
        "run" => parse_run(&mut args).map(Command::Run),
        "faithful" => parse_faithful(&mut args),
        "compare" => parse_compare(&mut args),
        other => bail!("unknown command `{other}` (expected run, faithful, compare or help)"),
    }
}

fn parse_run(args: &mut Args) -> anyhow::Result<RunOptions> {
    let mut opts = RunOptions::default();
    let mut suites: Vec<Suite> = Vec::new();
    while let Some(arg) = args.next_raw() {
        let (name, inline) = split_option(&arg)?;
        match name {
            "--corpus" => opts.corpus_dir = PathBuf::from(args.value(name, inline)?),
            "--faithful" => opts.faithful_dir = PathBuf::from(args.value(name, inline)?),
            "--out" => opts.out_dir = PathBuf::from(args.value(name, inline)?),
            "--baseline" => opts.baseline = Some(PathBuf::from(args.value(name, inline)?)),
            "--ollama-url" => {
                let url = args.value(name, inline)?;
                if url.trim().is_empty() {
                    bail!("--ollama-url needs a URL");
                }
                opts.ollama_url = Some(url.trim().to_owned());
            }
            "--suite" => {
                let value = args.value(name, inline)?;
                for part in value.split(',').map(str::trim).filter(|p| !p.is_empty()) {
                    let suite = Suite::from_name(part).ok_or_else(|| {
                        anyhow!(
                            "unknown suite `{part}` (expected one of: {})",
                            Suite::ALL.map(Suite::name).join(", ")
                        )
                    })?;
                    suites.push(suite);
                }
            }
            "--reruns" => {
                let n: u32 = parse_number(name, &args.value(name, inline)?)?;
                if n == 0 || n > MAX_RERUNS {
                    bail!("--reruns must be between 1 and {MAX_RERUNS}, not {n}");
                }
                opts.reruns = n;
            }
            "--penalties" => opts.presence_penalties = parse_penalties(&args.value(name, inline)?)?,
            "--limit" => {
                let n: usize = parse_number(name, &args.value(name, inline)?)?;
                if n == 0 {
                    bail!("--limit must be at least 1");
                }
                opts.limit = Some(n);
            }
            "--offline" => {
                if inline.is_some() {
                    bail!("--offline takes no value");
                }
                opts.offline = true;
            }
            other => bail!("unknown option `{other}` for `run`"),
        }
    }
    if !suites.is_empty() {
        // Run order is Suite::ALL order whatever the command-line order; duplicates collapse.
        opts.suites = Suite::ALL
            .into_iter()
            .filter(|s| suites.contains(s))
            .collect();
    }
    Ok(opts)
}

fn parse_faithful(args: &mut Args) -> anyhow::Result<Command> {
    let mut faithful_dir = PathBuf::from(DEFAULT_FAITHFUL_DIR);
    while let Some(arg) = args.next_raw() {
        let (name, inline) = split_option(&arg)?;
        match name {
            "--faithful" => faithful_dir = PathBuf::from(args.value(name, inline)?),
            other => bail!("unknown option `{other}` for `faithful`"),
        }
    }
    Ok(Command::Faithful { faithful_dir })
}

fn parse_compare(args: &mut Args) -> anyhow::Result<Command> {
    let mut positional: Vec<PathBuf> = Vec::new();
    let mut out_dir = PathBuf::from(DEFAULT_OUT_DIR);
    while let Some(arg) = args.next_raw() {
        if arg.starts_with("--") {
            let (name, inline) = split_option(&arg)?;
            match name {
                "--out" => out_dir = PathBuf::from(args.value(name, inline)?),
                other => bail!("unknown option `{other}` for `compare`"),
            }
        } else {
            positional.push(PathBuf::from(arg));
        }
    }
    let mut positional = positional.into_iter();
    match (positional.next(), positional.next(), positional.next()) {
        (Some(current), Some(previous), None) => Ok(Command::Compare {
            current,
            previous,
            out_dir,
        }),
        (_, _, Some(extra)) => bail!("unexpected argument `{}` for `compare`", extra.display()),
        _ => bail!("`compare` needs two saved runs: CURRENT PREVIOUS"),
    }
}

/// `--name=value` -> (`--name`, Some(value)); `--name` -> (`--name`, None). Anything else is not an option.
fn split_option(arg: &str) -> anyhow::Result<(&str, Option<String>)> {
    if !arg.starts_with("--") || arg == "--" {
        bail!("unexpected argument `{arg}`");
    }
    Ok(match arg.split_once('=') {
        Some((name, value)) => (name, Some(value.to_owned())),
        None => (arg, None),
    })
}

fn parse_number<T: std::str::FromStr>(name: &str, value: &str) -> anyhow::Result<T>
where
    T::Err: std::error::Error + Send + Sync + 'static,
{
    value
        .trim()
        .parse::<T>()
        .with_context(|| format!("{name} needs a whole number, not `{value}`"))
}

/// A comma-separated list of finite penalties in `0..=MAX_PRESENCE_PENALTY`, in the given order, duplicates removed.
fn parse_penalties(value: &str) -> anyhow::Result<Vec<f32>> {
    let mut out: Vec<f32> = Vec::new();
    for part in value.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let p: f32 = part
            .parse()
            .with_context(|| format!("--penalties: `{part}` is not a number"))?;
        if !p.is_finite() || !(0.0..=MAX_PRESENCE_PENALTY).contains(&p) {
            bail!("--penalties: {part} is outside 0 to {MAX_PRESENCE_PENALTY}");
        }
        if !out.iter().any(|q| (q - p).abs() < f32::EPSILON) {
            out.push(p);
        }
    }
    if out.is_empty() {
        bail!("--penalties needs at least one value");
    }
    Ok(out)
}

/// The argument cursor.
struct Args {
    inner: std::vec::IntoIter<String>,
}

impl Args {
    fn new<I: IntoIterator<Item = String>>(args: I) -> Self {
        Self {
            inner: args.into_iter().collect::<Vec<_>>().into_iter(),
        }
    }

    fn next_raw(&mut self) -> Option<String> {
        self.inner.next()
    }

    /// The option's value: the inline `=value`, else the next argument (which must not look like an option).
    fn value(&mut self, name: &str, inline: Option<String>) -> anyhow::Result<String> {
        if let Some(v) = inline {
            return Ok(v);
        }
        match self.inner.next() {
            Some(v) if !v.starts_with("--") => Ok(v),
            _ => bail!("{name} needs a value"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &str) -> Vec<String> {
        s.split_whitespace().map(str::to_owned).collect()
    }

    fn run(s: &str) -> RunOptions {
        match parse(args(s)).expect("parses") {
            Command::Run(o) => o,
            other => panic!("expected run, got {other:?}"),
        }
    }

    #[test]
    fn no_arguments_and_help_print_usage() {
        assert_eq!(parse(Vec::<String>::new()).expect("ok"), Command::Help);
        for h in ["help", "-h", "--help"] {
            assert_eq!(parse(args(h)).expect("ok"), Command::Help);
        }
        assert!(parse(args("help me")).is_err());
    }

    #[test]
    fn run_defaults() {
        assert_eq!(run("run"), RunOptions::default());
        let d = RunOptions::default();
        assert_eq!(d.suites, Suite::ALL.to_vec());
        assert_eq!(d.reruns, 3);
        assert_eq!(d.presence_penalties, vec![0.5, 1.0, 1.5]);
        assert!(!d.offline);
    }

    #[test]
    fn run_options_in_both_forms() {
        let o = run(
            "run --corpus c --faithful=f --out o --baseline b.json --ollama-url http://h:1 --reruns 2 \
             --penalties 0,1.2 --limit=5 --offline",
        );
        assert_eq!(o.corpus_dir, PathBuf::from("c"));
        assert_eq!(o.faithful_dir, PathBuf::from("f"));
        assert_eq!(o.out_dir, PathBuf::from("o"));
        assert_eq!(o.baseline, Some(PathBuf::from("b.json")));
        assert_eq!(o.ollama_url.as_deref(), Some("http://h:1"));
        assert_eq!(o.reruns, 2);
        assert_eq!(o.presence_penalties, vec![0.0, 1.2]);
        assert_eq!(o.limit, Some(5));
        assert!(o.offline);
    }

    #[test]
    fn suites_are_kept_in_run_order_and_deduplicated() {
        let o = run("run --suite kv-reuse --suite enrich,faithful --suite enrich");
        assert_eq!(o.suites, vec![Suite::Enrich, Suite::Faithful, Suite::KvReuse]);
        assert!(o.runs(Suite::Enrich) && !o.runs(Suite::Dialogue));
        let err = parse(args("run --suite everything")).expect_err("unknown suite");
        assert!(err.to_string().contains("everything"), "{err}");
    }

    #[test]
    fn suite_names_round_trip() {
        for s in Suite::ALL {
            assert_eq!(Suite::from_name(s.name()), Some(s));
            assert_eq!(s.is_live(), s != Suite::Faithful);
        }
        assert_eq!(Suite::from_name("kv_reuse"), None);
    }

    #[test]
    fn bad_values_are_errors_naming_the_option() {
        for (line, needle) in [
            ("run --reruns", "--reruns needs a value"),
            ("run --reruns 0", "--reruns"),
            ("run --reruns 21", "--reruns"),
            ("run --reruns x", "--reruns"),
            ("run --limit 0", "--limit"),
            ("run --limit -3", "--limit"),
            ("run --penalties 3", "--penalties"),
            ("run --penalties a", "--penalties"),
            ("run --penalties ,", "--penalties"),
            ("run --penalties NaN", "--penalties"),
            ("run --offline=yes", "--offline"),
            ("run --corpus --out x", "--corpus needs a value"),
            ("run --bogus", "--bogus"),
            ("run stray", "stray"),
            ("frobnicate", "frobnicate"),
        ] {
            let err = parse(args(line)).expect_err(line);
            assert!(err.to_string().contains(needle), "{line}: {err}");
        }
    }

    #[test]
    fn penalties_keep_order_and_drop_duplicates() {
        assert_eq!(
            run("run --penalties 1.5,0.5,1.5").presence_penalties,
            vec![1.5, 0.5]
        );
    }

    #[test]
    fn faithful_command() {
        assert_eq!(
            parse(args("faithful")).expect("ok"),
            Command::Faithful {
                faithful_dir: PathBuf::from(DEFAULT_FAITHFUL_DIR)
            }
        );
        assert_eq!(
            parse(args("faithful --faithful x")).expect("ok"),
            Command::Faithful {
                faithful_dir: PathBuf::from("x")
            }
        );
        assert!(parse(args("faithful --corpus x")).is_err());
    }

    #[test]
    fn compare_command() {
        assert_eq!(
            parse(args("compare a.json b.json")).expect("ok"),
            Command::Compare {
                current: PathBuf::from("a.json"),
                previous: PathBuf::from("b.json"),
                out_dir: PathBuf::from(DEFAULT_OUT_DIR),
            }
        );
        assert_eq!(
            parse(args("compare --out r a.json b.json")).expect("ok"),
            Command::Compare {
                current: PathBuf::from("a.json"),
                previous: PathBuf::from("b.json"),
                out_dir: PathBuf::from("r"),
            }
        );
        assert!(parse(args("compare a.json")).is_err());
        assert!(parse(args("compare a b c")).is_err());
    }
}
