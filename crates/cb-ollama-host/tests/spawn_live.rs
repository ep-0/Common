//! Gated live test of §12 (cb-ollama-host): a real `ollama.exe serve` on 127.0.0.1:11535, started by
//! `ProcessWrapSpawner` inside our Job Object, dies with every process of its Job (serve and any runner) when the
//! `KillSwitch` fires, and when our own process exits without running any destructor (`KILL_ON_JOB_CLOSE`).
//!
//! Skipped unless `CB_IT_OLLAMA_SPAWN=1` (Windows only). The server runs on its own port beside any Ollama the user
//! has running, with its own models folder and pruning off, so it never sees or touches the user's models, and only
//! processes this test started are ever terminated.
//!
//! With `CB_LIVE_NET=1` as well, a runner is started too, so "runners die" is not vacuous: a tiny embedding model
//! ([`RUNNER_MODEL`], about 46 MB) is pulled once into a private cache folder (`%TEMP%\cb-it-ollama-models`, kept
//! between runs) and one embed request loads it in our server only. Without it, only `serve` is checked, and the test
//! says so.
#![cfg(windows)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use cb_ollama::OllamaClient;
use cb_ollama_host::{
    KillSwitch, KillTarget, ProcessScan, ProcessWrapSpawner, Spawner, SystemScan,
};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

const GATE: &str = "CB_IT_OLLAMA_SPAWN";
const NET_GATE: &str = "CB_LIVE_NET";
const HELPER: &str = "CB_IT_OLLAMA_SPAWN_HELPER";
const HELPER_TEST: &str = "helper_spawns_serve_then_exits_without_cleanup";
/// The helper's last line: everything before it was reported (serve may hold the pipe open, so EOF never comes if
/// KILL_ON_JOB_CLOSE failed).
const HELPER_DONE: &str = "CB-HELPER-DONE";
/// Prefix of the helper's lines that report one process of serve's family.
const HELPER_MEMBER: &str = "CB-HELPER-MEMBER ";
const BIND: &str = "127.0.0.1:11535";
const URL: &str = "http://127.0.0.1:11535";
const READY_WITHIN: Duration = Duration::from_secs(60);
const GONE_WITHIN: Duration = Duration::from_secs(30);
/// The helper may pull the runner model first.
const HELPER_WITHIN: Duration = Duration::from_secs(15 * 60);
/// A tiny embedding model, only ever pulled into the private cache folder and loaded in our own test server.
const RUNNER_MODEL: &str = "all-minilm";
const PULL_WITHIN: Duration = Duration::from_secs(10 * 60);
const EMBED_WITHIN: Duration = Duration::from_secs(120);

fn gated() -> bool {
    let on = std::env::var(GATE).is_ok_and(|v| v == "1");
    if !on {
        eprintln!("skipped: set {GATE}=1 to spawn a real `ollama serve` on {BIND}");
    }
    on
}

fn with_runner() -> bool {
    std::env::var(NET_GATE).is_ok_and(|v| v == "1")
}

/// Both tests use port 11535: one server at a time.
fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .expect("a tokio runtime")
}

/// A process: (pid, start time), so a reused pid is never mistaken for ours.
type Member = (u32, u64);

/// The models folder of our test server: the shared private cache when a runner is wanted (the model is pulled
/// once), else an empty folder inside `dir`.
fn models_dir(dir: &Path) -> PathBuf {
    if with_runner() {
        std::env::temp_dir().join("cb-it-ollama-models")
    } else {
        dir.join("models")
    }
}

/// Our spawn's environment: its own port and a private models folder with pruning off.
fn serve_env(dir: &Path) -> Vec<(String, String)> {
    [
        ("OLLAMA_HOST", BIND.to_owned()),
        ("OLLAMA_NO_CLOUD", "1".to_owned()),
        ("OLLAMA_NUM_PARALLEL", "1".to_owned()),
        ("OLLAMA_MAX_LOADED_MODELS", "3".to_owned()),
        (
            "OLLAMA_MODELS",
            models_dir(dir).to_string_lossy().into_owned(),
        ),
        ("OLLAMA_NOPRUNE", "1".to_owned()),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect()
}

fn processes() -> System {
    let mut system = System::new().expect("sysinfo can list processes");
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    system
}

/// `root` and every process descending from it (the runners serve starts), as seen now.
fn family(root: u32) -> Vec<Member> {
    let system = processes();
    let procs = system.processes();
    let mut members: Vec<Member> = Vec::new();
    let mut frontier = vec![Pid::from_u32(root)];
    while let Some(pid) = frontier.pop() {
        let Some(process) = procs.get(&pid) else {
            continue;
        };
        if members.iter().any(|(p, _)| *p == pid.as_u32()) {
            continue;
        }
        members.push((pid.as_u32(), process.start_time()));
        frontier.extend(
            procs
                .iter()
                .filter(|(_, p)| p.parent() == Some(pid))
                .map(|(child, _)| *child),
        );
    }
    members
}

fn alive(members: &[Member]) -> Vec<Member> {
    let system = processes();
    members
        .iter()
        .copied()
        .filter(|(pid, start)| {
            system
                .process(Pid::from_u32(*pid))
                .is_some_and(|p| p.start_time() == *start)
        })
        .collect()
}

fn assert_all_gone(members: &[Member], what: &str) {
    let deadline = Instant::now() + GONE_WITHIN;
    loop {
        let left = alive(members);
        if left.is_empty() {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "{what}: still running after {GONE_WITHIN:?}: {left:?}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn merge(into: &mut Vec<Member>, more: Vec<Member>) {
    for member in more {
        if !into.contains(&member) {
            into.push(member);
        }
    }
}

async fn wait_ready(client: &OllamaClient) -> String {
    let deadline = Instant::now() + READY_WITHIN;
    loop {
        match client.version(Duration::from_secs(10)).await {
            Ok(version) => return version,
            Err(err) => assert!(
                Instant::now() < deadline,
                "our serve did not answer on {BIND} within {READY_WITHIN:?}: {err}"
            ),
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

fn locate() -> PathBuf {
    SystemScan::new()
        .locate_exe(None)
        .expect("ollama.exe is installed (the gated test needs it)")
}

/// One `POST` to our test server (HTTP/1.1, `Connection: close`): the status code and the body.
fn post(path: &str, body: &str, within: Duration) -> std::io::Result<(u16, String)> {
    let mut stream = TcpStream::connect(BIND)?;
    stream.set_read_timeout(Some(within))?;
    write!(
        stream,
        "POST {path} HTTP/1.1\r\nHost: {BIND}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n{body}",
        body.len()
    )?;
    stream.flush()?;
    let mut reply = String::new();
    stream.read_to_string(&mut reply)?;
    let status = reply
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or(0);
    let body = reply
        .split_once("\r\n\r\n")
        .map_or(String::new(), |(_, b)| b.to_owned());
    Ok((status, body))
}

/// Pulls [`RUNNER_MODEL`] into our server's private folder (a no-op once cached) and loads it with one embed
/// request, so serve starts a runner inside its Job.
fn start_runner() {
    let pull = format!(r#"{{"model":"{RUNNER_MODEL}","stream":false}}"#);
    let (status, body) = post("/api/pull", &pull, PULL_WITHIN).expect("the pull request");
    assert_eq!(status, 200, "pulling {RUNNER_MODEL} failed: {body}");
    let embed = format!(r#"{{"model":"{RUNNER_MODEL}","input":["hello"],"keep_alive":"5m"}}"#);
    let (status, body) = post("/api/embed", &embed, EMBED_WITHIN).expect("the embed request");
    assert_eq!(status, 200, "embedding with {RUNNER_MODEL} failed: {body}");
}

/// serve's family once its runner is up (the runner process may appear a moment after the embed returns).
fn family_with_runner(serve: u32) -> Vec<Member> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let members = family(serve);
        if members.len() > 1 || Instant::now() >= deadline {
            return members;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn serve_and_its_runners_die_when_the_switch_fires() {
    if !gated() {
        return;
    }
    let _serial = serial();
    let runtime = runtime();
    let exe = locate();
    let dir = tempfile::Builder::new()
        .prefix("cb spawn live ")
        .tempdir()
        .unwrap();
    let log = dir.path().join("logs").join("ollama-serve.log");
    let (mut child, target) = ProcessWrapSpawner::new()
        .spawn(&exe, &serve_env(dir.path()), &log)
        .expect("spawned ollama.exe serve");
    assert!(
        matches!(target, KillTarget::Job(_)),
        "the job handle is reached through the inner() downcast"
    );
    let kill = KillSwitch::new();
    kill.arm(target);
    let serve = child.pid();
    let mut members = family(serve);

    let client = OllamaClient::new(URL).unwrap();
    let version = runtime.block_on(wait_ready(&client));
    eprintln!("our serve (pid {serve}) answers with version {version}");
    merge(&mut members, family(serve));
    if with_runner() {
        start_runner();
        merge(&mut members, family_with_runner(serve));
        assert!(
            members.len() > 1,
            "serve started a runner for {RUNNER_MODEL}: {members:?}"
        );
    } else {
        eprintln!("only serve is checked: set {NET_GATE}=1 as well to start a runner");
    }
    assert!(members.iter().any(|(pid, _)| *pid == serve));
    assert_eq!(child.try_wait().unwrap(), None, "serve is in the Job");
    assert!(log.is_file(), "serve writes its log");

    assert!(kill.fire(), "fire() terminated the live job");
    let deadline = Instant::now() + GONE_WITHIN;
    let code = loop {
        if let Some(code) = child.try_wait().unwrap() {
            break code;
        }
        assert!(
            Instant::now() < deadline,
            "the Job did not empty after fire()"
        );
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(code, 1, "TerminateJobObject's exit code");
    assert_all_gone(&members, "after fire()");
    assert!(
        runtime
            .block_on(client.version(Duration::from_secs(10)))
            .is_err()
    );
    drop(child);
}

#[test]
fn serve_dies_when_our_process_exits() {
    if !gated() {
        return;
    }
    let _serial = serial();
    let me = std::env::current_exe().unwrap();
    let mut helper = Command::new(me)
        .args([
            "--exact",
            HELPER_TEST,
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(HELPER, "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap();
    let stdout = helper.stdout.take().unwrap();
    // Read on a thread: if KILL_ON_JOB_CLOSE failed, serve (which inherited the pipe) keeps it open and a read would
    // never end; the sentinel and the deadline below turn that into a failure instead of a hang.
    let (lines_tx, lines) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if lines_tx.send(line).is_err() {
                break;
            }
        }
    });
    let deadline = Instant::now() + HELPER_WITHIN;
    let mut members: Vec<Member> = Vec::new();
    let mut done = false;
    while !done {
        let left = deadline.saturating_duration_since(Instant::now());
        match lines.recv_timeout(left) {
            // libtest may print "test <name> ... " in front of the helper's first line.
            Ok(line) if line.trim_end().ends_with(HELPER_DONE) => done = true,
            Ok(line) => {
                if let Some((_, rest)) = line.split_once(HELPER_MEMBER) {
                    let (pid, start) = rest.trim().split_once(' ').unwrap();
                    members.push((pid.parse().unwrap(), start.parse().unwrap()));
                }
            }
            Err(_) => break,
        }
    }
    let status = loop {
        if let Some(status) = helper.try_wait().unwrap() {
            break Some(status);
        }
        if Instant::now() >= deadline {
            break None;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let Some(status) = status else {
        // Our own helper process (never an Ollama process); its Job takes its serve with it.
        let _ = helper.kill();
        let _ = helper.wait();
        panic!("the helper did not finish within {HELPER_WITHIN:?} (reported: {members:?})");
    };
    assert!(
        done,
        "the helper exited ({status}) without reporting {HELPER_DONE}"
    );
    assert!(status.success(), "the helper exited with {status}");
    assert!(
        !members.is_empty(),
        "the helper reported its serve before exiting"
    );
    if with_runner() {
        assert!(
            members.len() > 1,
            "the helper's serve started a runner: {members:?}"
        );
    }
    assert_all_gone(&members, "after our process exited (KILL_ON_JOB_CLOSE)");
}

/// Run only by `serve_dies_when_our_process_exits`, as a separate process: spawns serve, waits until it answers (and,
/// with `CB_LIVE_NET=1`, until it runs a runner), reports its process family, then [`HELPER_DONE`], and calls
/// `std::process::exit`, so no destructor (KillOnDrop, the reaper, the KillSwitch) runs. Only the operating system
/// closing our Job handle can stop serve then.
#[test]
#[ignore = "helper process of serve_dies_when_our_process_exits"]
fn helper_spawns_serve_then_exits_without_cleanup() {
    if std::env::var(HELPER).is_err() {
        return;
    }
    let exe = locate();
    let dir = tempfile::Builder::new()
        .prefix("cb spawn live helper ")
        .tempdir()
        .unwrap();
    let log = dir.path().join("ollama-serve.log");
    let (child, target) = ProcessWrapSpawner::new()
        .spawn(&exe, &serve_env(dir.path()), &log)
        .expect("spawned ollama.exe serve");
    let kill = KillSwitch::new();
    kill.arm(target);
    let serve = child.pid();
    let client = OllamaClient::new(URL).unwrap();
    runtime().block_on(wait_ready(&client));
    let members = if with_runner() {
        start_runner();
        family_with_runner(serve)
    } else {
        family(serve)
    };
    let mut out = std::io::stdout().lock();
    // Ends libtest's "test <name> ... " line first.
    writeln!(out).unwrap();
    for (pid, start) in &members {
        writeln!(out, "{HELPER_MEMBER}{pid} {start}").unwrap();
    }
    writeln!(out, "{HELPER_DONE}").unwrap();
    out.flush().unwrap();
    // The temp folder is left behind on purpose (its destructor must not run either); it lives under %TEMP%.
    std::process::exit(0);
}
