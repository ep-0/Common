//! Answers of all four depths to the same questions, side by side and in no order, to judge whether more time is worth
//! the wait. Which is which stands at the end.
//!
//! Run from PowerShell, with Ollama already running:
//! `cargo run --release -p cb-core --example compare -- questions.txt answers.md [model] [deeper model]`
//!
//! `questions.txt` has one question or claim per paragraph (blank lines between them). Every question is asked four times,
//! each time in a new dialogue, so that no answer knows another. Everything the core writes goes to a temporary folder;
//! the reader's own notes and settings are never opened, and nothing is looked up on the web.

use std::collections::hash_map::RandomState;
use std::fmt::Write as _;
use std::hash::BuildHasher;
use std::time::{Duration, Instant};

use cb_core::{CoreConfig, KillSwitch, new_recovery_registry, start};
use cb_settings::AppDirs;
use cb_types::{
    Challenge, Depth, DialogueMode, DialogueView, HostState, ModelProfile, Secrets, Seed, StartDialogue, TurnRole,
    TurnStatus,
};
use futures::executor::block_on;

/// One answer is waited for at most this long.
const PATIENCE: Duration = Duration::from_secs(15 * 60);

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [questions, out, rest @ ..] = args.as_slice() else {
        stop("usage: compare questions.txt answers.md [model] [deeper model]");
    };
    let text = std::fs::read_to_string(questions).unwrap_or_else(|e| stop(&format!("cannot read {questions}: {e}")));
    let asked = paragraphs(&text);
    if asked.is_empty() {
        stop("the file of questions is empty");
    }

    let tmp = tempfile::tempdir().expect("a temporary folder");
    let root = tmp.path();
    let data = root.join("data");
    let dirs = AppDirs {
        config: root.join("config"),
        logs: data.join("logs"),
        recovery: data.join("recovery"),
        capture: data.join("capture"),
        backups: data.join("backups"),
        cache: data.join("cache"),
        default_library: root.join("library"),
        data,
    };
    let mut settings = cb_settings::recommended(&dirs);
    settings.models.allow_spawn = false;
    settings.models.embedding = None;
    settings.enrichment.auto_enrich = false;
    settings.network.offline = true;
    if let Some(model) = rest.first() {
        settings.models.primary.name = model.clone();
    }
    settings.models.deep = rest.get(1).map(|name| ModelProfile {
        name: name.clone(),
        ..ModelProfile::recommended_deep()
    });
    let model = settings.models.primary.name.clone();

    let recovery = new_recovery_registry(&dirs);
    let core = start(CoreConfig {
        dirs,
        settings,
        secrets: Secrets::default(),
        worker_threads: CoreConfig::DEFAULT_WORKER_THREADS,
        kill: KillSwitch::new(),
        recovery,
        env_ollama_host: std::env::var("OLLAMA_HOST").ok(),
    })
    .unwrap_or_else(|e| stop(&format!("the core did not start: {e}")));
    let api = core.api();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        match block_on(api.system_status()).map(|s| s.host) {
            Ok(HostState::External { .. } | HostState::Owned { .. }) => break,
            _ if Instant::now() > deadline => stop("Ollama is not running"),
            _ => std::thread::sleep(Duration::from_millis(250)),
        }
    }

    let ask = |question: &str, depth: Depth| -> Answer {
        let begun = Instant::now();
        let mut view = match block_on(api.start_dialogue(StartDialogue {
            mode: DialogueMode::Open,
            seed: Seed::None,
            title: None,
            first_message: Some(question.to_owned()),
            challenge: Challenge::Firm,
            use_book: false,
            depth: Some(depth),
        })) {
            Ok(view) => view,
            Err(e) => return Answer::problem(&e.to_string(), begun),
        };
        while begun.elapsed() < PATIENCE {
            if let Some(answer) = finished(&view, begun) {
                return answer;
            }
            std::thread::sleep(Duration::from_millis(200));
            match block_on(api.dialogue(view.id)) {
                Ok(v) => view = v,
                Err(e) => return Answer::problem(&e.to_string(), begun),
            }
        }
        Answer::problem("it took too long", begun)
    };

    // The model is loaded before anything is timed.
    ask("Is a hole a thing?", Depth::RightAway);
    let mut answers = format!("# Four answers each\n\nWritten with {model}. Which is which stands at the end.\n");
    let mut key = String::from("\n## Which is which\n");
    for (i, question) in asked.iter().enumerate() {
        println!("{} of {}", i + 1, asked.len());
        let _ = write!(answers, "\n## {}. {}\n", i + 1, question.replace('\n', " "));
        let _ = write!(key, "\n{}.", i + 1);
        let found: Vec<(Depth, Answer)> = Depth::ALL.into_iter().map(|d| (d, ask(question, d))).collect();
        for (letter, (depth, a)) in ('A'..).zip(in_no_order(found)) {
            let _ = write!(answers, "\n### {letter}\n\n{}\n", a.text);
            let words = a.text.split_whitespace().count();
            let _ = write!(key, " {letter}: {} ({:.0} s, {words} words).", depth.label(), a.seconds);
        }
        key.push('\n');
        // Written after every question, so a run that is stopped keeps what it has.
        save(out, &format!("{answers}{key}"));
    }
    let _ = block_on(api.shutdown(Duration::from_secs(5)));
    core.release_runtime(Duration::from_secs(2));
}

struct Answer {
    text: String,
    seconds: f64,
}

/// Shuffled with the randomness that the standard library gives its hash maps.
fn in_no_order<T>(items: Vec<T>) -> Vec<T> {
    let random = RandomState::new();
    let mut keyed: Vec<(u64, T)> = items.into_iter().enumerate().map(|(i, t)| (random.hash_one(i), t)).collect();
    keyed.sort_by_key(|(k, _)| *k);
    keyed.into_iter().map(|(_, t)| t).collect()
}

impl Answer {
    fn problem(why: &str, begun: Instant) -> Self {
        Self {
            text: format!("(no answer: {why})"),
            seconds: begun.elapsed().as_secs_f64(),
        }
    }
}

/// The reply, once it has been written to its end.
fn finished(view: &DialogueView, begun: Instant) -> Option<Answer> {
    let turn = view.turns.iter().rev().find(|t| t.role == TurnRole::Assistant)?;
    if view.writing.is_some() || turn.status == TurnStatus::Streaming {
        return None;
    }
    let mut text = turn.content.trim().to_owned();
    if let Some(problem) = &turn.problem {
        let _ = write!(text, "\n\n({problem})");
    }
    Some(Answer {
        text,
        seconds: begun.elapsed().as_secs_f64(),
    })
}

/// The questions: paragraphs, without the empty ones.
fn paragraphs(text: &str) -> Vec<String> {
    text.replace("\r\n", "\n")
        .split("\n\n")
        .map(|p| p.trim().to_owned())
        .filter(|p| !p.is_empty())
        .collect()
}

fn save(path: &str, md: &str) {
    if let Err(e) = std::fs::write(path, md) {
        stop(&format!("cannot write {path}: {e}"));
    }
}

fn stop(why: &str) -> ! {
    eprintln!("{why}");
    std::process::exit(1);
}
