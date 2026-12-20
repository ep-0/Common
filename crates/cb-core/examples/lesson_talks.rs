//! Scripted readers talk ideas from the included lessons over with the real model, to read afterwards whether it keeps
//! the reading rules: no invented quotation, page or fact, nothing given away, whose view is whose.
//!
//! Run from PowerShell: `cargo run --release -p cb-core --example lesson_talks -- talks.txt out.md [1 to 4] [model]`
//! (1: right away, 4: take your time). Ollama is started if it isn't running, as the app does it, and ended again.
//!
//! `talks.txt` has one talk per section. A section begins with a line `# lessons-id/chapter/idea`; the paragraphs after it
//! are what the reader says, one after the other. `/missing`, `/hint` and `/next` press the lesson's buttons. Everything
//! the core writes goes to a temporary folder; the reader's own notes and settings are never opened.

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use cb_core::{CoreConfig, CoreHandle, KillSwitch, new_recovery_registry, start};
use cb_settings::AppDirs;
use cb_types::{
    Depth, DialogueId, DialogueView, HostState, LessonRef, LessonSay, Secrets, TurnOptions, TurnRole, TurnStatus,
};
use futures::executor::block_on;

/// One reply is waited for at most this long.
const PATIENCE: Duration = Duration::from_secs(15 * 60);

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [talks, out, rest @ ..] = args.as_slice() else {
        stop("usage: lesson_talks talks.txt out.md [1 to 4] [model]");
    };
    let text = std::fs::read_to_string(talks).unwrap_or_else(|e| stop(&format!("cannot read {talks}: {e}")));
    let step: usize = rest.first().map_or(1, |n| n.parse().unwrap_or(1));
    let depth = Depth::ALL[step.clamp(1, Depth::ALL.len()) - 1];

    let tmp = tempfile::tempdir().expect("a temporary folder");
    let (core, model) = boot(tmp.path(), rest.get(1));
    let api = core.api();
    let books: Vec<_> = cb_text::lessons::INCLUDED
        .iter()
        .map(|l| {
            let id = block_on(api.add_lessons(l.text.into(), None)).unwrap_or_else(|e| stop(&format!("{}: {e}", l.title)));
            (id, block_on(api.course(id)).unwrap_or_else(|e| stop(&e.to_string())).course)
        })
        .collect();

    let mut page = format!("# Talks about ideas from the lessons\n\n{model}, {}.\n", depth.label());
    for section in format!("\n{}", text.replace("\r\n", "\n")).split("\n# ").skip(1) {
        let (place, said) = section.split_once('\n').unwrap_or((section, ""));
        let mut parts = place.trim().split('/');
        let (Some(key), Some(chapter), Some(idea)) = (parts.next(), parts.next(), parts.next()) else {
            stop(&format!("not a place: {place}"));
        };
        let Some((course, book)) = books.iter().find(|(_, c)| c.key == key) else { stop(&format!("no lessons {key}")) };
        let at = LessonRef { course: *course, chapter: chapter.into(), idea: Some(idea.into()) };
        let Some((_, Some(it))) = book.find(&at) else { stop(&format!("no idea {place}")) };
        println!("{place}");
        let _ = write!(page, "\n\n## {} ({place})\n\n**Lesson:** {}\n", it.title, it.questions[0].text);
        let id = block_on(api.discuss_idea(at, true)).unwrap_or_else(|e| stop(&e.to_string())).id;
        for words in said.split("\n\n").map(str::trim).filter(|w| !w.is_empty()) {
            let _ = write!(page, "\n**Reader:** {}\n", words.replace('\n', " "));
            let _ = write!(page, "\n{}\n", say(&core, id, words, depth));
            // Written after every reply, so that a run which is stopped keeps what it has.
            std::fs::write(out, &page).unwrap_or_else(|e| stop(&format!("cannot write {out}: {e}")));
        }
    }
    let _ = block_on(api.shutdown(Duration::from_secs(10)));
    core.release_runtime(Duration::from_secs(5));
}

/// Says something or presses a button, and waits for what comes back.
fn say(core: &CoreHandle, id: DialogueId, words: &str, depth: Depth) -> String {
    let api = core.api();
    let before = block_on(api.dialogue(id)).map_or(0, |v| v.turns.len());
    let lesson = |view: Result<DialogueView, cb_api::CoreError>| match view {
        Ok(v) if v.turns.len() == before => "(nothing left)".to_owned(),
        Ok(v) => format!("**Lesson:** {}", v.turns.last().map_or("", |t| t.content.as_str())),
        Err(e) => format!("(refused: {e})"),
    };
    let mut opts = TurnOptions { depth: Some(depth), ..TurnOptions::default() };
    let mut text = words.to_owned();
    match words {
        "/hint" => return lesson(block_on(api.lesson_say(id, LessonSay::Hint))),
        "/next" => return lesson(block_on(api.lesson_say(id, LessonSay::NextQuestion))),
        "/missing" => (opts.move_id, text) = (Some("lesson_gap".into()), String::new()),
        _ => {}
    }
    let begun = Instant::now();
    if let Err(e) = block_on(api.send_turn(id, text, opts)) {
        return format!("(refused: {e})");
    }
    while begun.elapsed() < PATIENCE {
        std::thread::sleep(Duration::from_millis(200));
        let view = match block_on(api.dialogue(id)) {
            Ok(v) => v,
            Err(e) => return format!("(lost: {e})"),
        };
        let last = view.turns.iter().rev().find(|t| t.role == TurnRole::Assistant);
        let Some(turn) = last.filter(|t| view.writing.is_none() && t.status != TurnStatus::Streaming) else { continue };
        let problem = turn.problem.as_ref().map(|p| format!("\n\n({p})")).unwrap_or_default();
        return format!("**AI** ({:.0} s): {}{problem}", begun.elapsed().as_secs_f64(), turn.content.trim());
    }
    "(it took too long)".into()
}

/// The core on a folder of its own, with Ollama there.
fn boot(root: &std::path::Path, model: Option<&String>) -> (CoreHandle, String) {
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
    settings.models.embedding = None;
    settings.enrichment.auto_enrich = false;
    settings.network.offline = true;
    if let Some(model) = model {
        settings.models.primary.name.clone_from(model);
    }
    let name = settings.models.primary.name.clone();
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
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        match block_on(core.api().system_status()).map(|s| s.host) {
            Ok(HostState::External { .. } | HostState::Owned { .. }) => return (core, name),
            s if Instant::now() > deadline => stop(&format!("Ollama did not start: {s:?}")),
            _ => std::thread::sleep(Duration::from_millis(250)),
        }
    }
}

fn stop(why: &str) -> ! {
    eprintln!("{why}");
    std::process::exit(1);
}
