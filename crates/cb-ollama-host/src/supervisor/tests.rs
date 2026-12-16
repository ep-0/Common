//! State-machine tests of §12 (cb-ollama-host): mock seams from `crate::testing`, tokio's paused clock.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use cb_types::{HostState, NoticeAction, NoticeLevel, UserNotice};
use tokio::sync::broadcast;
use tokio::time::Instant;

use super::{
    MSG_GAVE_UP, MSG_STARTING, MSG_STILL_STOPPING, MSG_TRAY, MSG_TRAY_GUIDANCE, MSG_UPDATING,
    TITLE_PRIVATE_PORT, TITLE_RESTARTED, TITLE_TRAY_GUIDANCE, clamp_timings,
};
use crate::testing::{
    ChildSpec, EXTERNAL_VERSION, Fixture, OWNED_VERSION, is_external, is_owned, is_unreachable,
    pid_of, run_for, unreachable_error, wait_state,
};
use crate::{HostConfig, HostDeps, ModelsDirHint, ProcessWrapSpawner, resolve_host};

const DEFAULT_BIND: &str = "127.0.0.1:11434";
const MODEL: &str = "qwen3.5:9b";

fn secs(s: u64) -> Duration {
    Duration::from_secs(s)
}

fn millis(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

fn starting(message: &str) -> impl FnMut(&HostState) -> bool + '_ {
    move |s| matches!(s, HostState::Starting { message: m } if m == message)
}

/// Polls `cond` on the paused clock; panics after `within`.
async fn wait_until(within: Duration, what: &str, mut cond: impl FnMut() -> bool) {
    let deadline = Instant::now() + within;
    while !cond() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(millis(50)).await;
    }
}

/// A child that never answers and exits `after` its spawn, optionally writing `log`.
fn dies_early(after: Duration, log: &str) -> ChildSpec {
    ChildSpec {
        ready_after: secs(10),
        exit_after: Some(after),
        log: log.to_owned(),
        ..ChildSpec::default()
    }
}

const PORT_IN_USE_LOG: &str = "time=2026-12-16T10:00:00.000-06:00 level=INFO source=routes.go msg=\"server config\"\n\
     Error: listen tcp 127.0.0.1:11434: bind: Only one usage of each socket address (protocol/network address/port) is \
     normally permitted.\n";

const PORT_FORBIDDEN_LOG: &str = "Error: listen tcp 127.0.0.1:11434: bind: An attempt was made to access a socket in a \
     way forbidden by its access permissions.\n";

/// The notices raised so far (the first `notices()` receiver also holds those raised before it was taken).
fn drain_notices(rx: &mut broadcast::Receiver<UserNotice>) -> Vec<UserNotice> {
    let mut notices = Vec::new();
    while let Ok(notice) = rx.try_recv() {
        notices.push(notice);
    }
    notices
}

/// The bind a test marks as held by another program once our first child is running (its bind failed).
async fn hold_after_first_spawn(fx: &Fixture, bind: &str) {
    run_for(millis(50)).await;
    assert_eq!(fx.world.spawn_count(), 1, "the first spawn happened");
    fx.world.lock().held.insert(bind.to_owned());
}

// ---- probing, adopting and spawning

#[tokio::test(start_paused = true)]
async fn an_answering_server_is_adopted_and_nothing_is_spawned() {
    let fx = Fixture::new();
    fx.world.set_external(DEFAULT_BIND, EXTERNAL_VERSION);
    let host = fx.start();
    let state = wait_state(&host, secs(5), "External", is_external).await;
    assert_eq!(
        state,
        HostState::External {
            version: EXTERNAL_VERSION.to_owned()
        }
    );
    assert_eq!(host.instance(), 1);
    run_for(secs(60)).await;
    assert!(is_external(&host.state()));
    assert_eq!(
        host.instance(),
        1,
        "a healthy external server is the same instance"
    );
    assert_eq!(fx.world.spawn_count(), 0);
    assert_eq!(fx.world.lock().locate_calls, 0);
    assert!(!fx.kill.is_armed());
}

#[tokio::test(start_paused = true)]
async fn nothing_answering_spawns_exactly_ollama_serve_with_the_fixed_environment() {
    let mut fx = Fixture::new();
    fx.cfg.exe_override = Some(PathBuf::from(r"D:\Tools\Ollama\ollama.exe"));
    fx.cfg.extra_env = vec![
        ("OLLAMA_FLASH_ATTENTION".to_owned(), "1".to_owned()),
        ("OLLAMA_KV_CACHE_TYPE".to_owned(), "q8_0".to_owned()),
        // May not override what the supervisor sets itself.
        ("ollama_host".to_owned(), "0.0.0.0:9".to_owned()),
    ];
    let host = fx.start();
    let state = wait_state(&host, secs(5), "Owned", is_owned).await;
    assert_eq!(
        state,
        HostState::Owned {
            version: OWNED_VERSION.to_owned(),
            pid: pid_of(0)
        }
    );
    assert_eq!(host.instance(), 1);
    assert!(fx.kill.is_armed());
    assert!(host.has_child());

    assert_eq!(fx.world.spawn_count(), 1);
    let call = fx.world.spawn(0);
    assert_eq!(call.exe, PathBuf::from(r"C:\Ollama\ollama.exe"));
    assert_eq!(call.log, fx.cfg.serve_log);
    let env: Vec<(&str, &str)> = call
        .env
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    assert_eq!(
        env,
        vec![
            ("OLLAMA_HOST", DEFAULT_BIND),
            ("OLLAMA_NO_CLOUD", "1"),
            ("OLLAMA_NUM_PARALLEL", "1"),
            ("OLLAMA_MAX_LOADED_MODELS", "3"),
            ("OLLAMA_NOPRUNE", "1"),
            ("OLLAMA_FLASH_ATTENTION", "1"),
            ("OLLAMA_KV_CACHE_TYPE", "q8_0"),
        ]
    );
    assert_eq!(
        fx.world.lock().locate_overrides,
        vec![Some(PathBuf::from(r"D:\Tools\Ollama\ollama.exe"))]
    );

    // A connected server of ours stays as it is: no more spawns, no kills.
    run_for(secs(120)).await;
    assert!(is_owned(&host.state()));
    assert_eq!(fx.world.spawn_count(), 1);
    assert_eq!(fx.world.total_kills(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_running_tray_is_given_time_to_start_its_own_server() {
    let fx = Fixture::new();
    fx.world.lock().tray_running = true;
    let host = fx.start();
    wait_state(&host, secs(1), "the tray wait", starting(MSG_TRAY)).await;
    run_for(secs(5)).await;
    assert_eq!(
        fx.world.spawn_count(),
        0,
        "never spawn beside the tray while it starts"
    );
    fx.world.set_external(DEFAULT_BIND, EXTERNAL_VERSION);
    wait_state(&host, secs(1), "External", is_external).await;
    assert_eq!(fx.world.spawn_count(), 0);
    assert!(!fx.kill.is_armed());
}

#[tokio::test(start_paused = true)]
async fn a_tray_whose_server_never_answers_is_waited_for_15_s_then_we_spawn() {
    let fx = Fixture::new();
    fx.world.lock().tray_running = true;
    let host = fx.start();
    run_for(secs(14)).await;
    assert_eq!(fx.world.spawn_count(), 0);
    assert_eq!(
        host.state(),
        HostState::Starting {
            message: MSG_TRAY.to_owned()
        }
    );
    // It re-probed every 250 ms meanwhile.
    assert!(fx.world.probes() >= 50, "probes: {}", fx.world.probes());
    wait_state(&host, secs(5), "Owned", is_owned).await;
    assert_eq!(fx.world.spawn_count(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_running_installer_is_waited_for_with_backoff() {
    let fx = Fixture::new();
    fx.world.lock().installer_running = true;
    let host = fx.start();
    wait_state(&host, secs(1), "Ollama is updating", starting(MSG_UPDATING)).await;
    run_for(secs(31)).await;
    // Probes at 0, 2, 6, 14 and 30 s (backoff 2 s doubling, capped at 30 s).
    assert_eq!(fx.world.probes(), 5);
    assert_eq!(
        host.state(),
        HostState::Starting {
            message: MSG_UPDATING.to_owned()
        }
    );
    run_for(secs(120)).await;
    // Then every 30 s: 60, 90, 120 and 150 s.
    assert_eq!(fx.world.probes(), 9);
    assert_eq!(fx.world.spawn_count(), 0);

    // The update finishes and the new server comes up.
    {
        let mut world = fx.world.lock();
        world.installer_running = false;
        world.external = Some((DEFAULT_BIND.to_owned(), EXTERNAL_VERSION.to_owned()));
    }
    wait_state(&host, secs(31), "External", is_external).await;
    assert_eq!(fx.world.spawn_count(), 0);
}

#[tokio::test(start_paused = true)]
async fn an_installer_that_finishes_without_a_server_leads_to_our_own() {
    let fx = Fixture::new();
    fx.world.lock().installer_running = true;
    let host = fx.start();
    wait_state(&host, secs(1), "Ollama is updating", starting(MSG_UPDATING)).await;
    run_for(secs(3)).await;
    fx.world.lock().installer_running = false;
    wait_state(&host, secs(10), "Owned", is_owned).await;
    assert_eq!(fx.world.spawn_count(), 1);
}

#[tokio::test(start_paused = true)]
async fn not_installed_waits_and_retry_now_spawns_once_installed() {
    let fx = Fixture::new();
    fx.world.lock().exe = None;
    let host = fx.start();
    wait_state(&host, secs(5), "NotInstalled", |s| {
        *s == HostState::NotInstalled
    })
    .await;
    run_for(secs(300)).await;
    assert_eq!(host.state(), HostState::NotInstalled);
    assert_eq!(
        fx.world.spawn_count(),
        0,
        "background re-probes never spawn"
    );
    assert!(!fx.kill.is_armed());

    fx.world.lock().exe = Some(PathBuf::from(r"C:\Ollama\ollama.exe"));
    host.retry_now().await;
    wait_state(&host, secs(5), "Owned", is_owned).await;
    assert_eq!(fx.world.spawn_count(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_server_that_appears_while_parked_is_found_without_a_click() {
    let fx = Fixture::new();
    fx.world.lock().exe = None;
    let host = fx.start();
    wait_state(&host, secs(5), "NotInstalled", |s| {
        *s == HostState::NotInstalled
    })
    .await;
    fx.world.set_external(DEFAULT_BIND, EXTERNAL_VERSION);
    wait_state(&host, secs(31), "External", is_external).await;
    assert_eq!(fx.world.spawn_count(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_lan_host_is_probe_only() {
    let fx = Fixture::with_host(resolve_host(None, Some("192.168.1.20")));
    let host = fx.start();
    let state = wait_state(&host, secs(15), "Unreachable", is_unreachable).await;
    assert_eq!(
        unreachable_error(&state),
        "Ollama at 192.168.1.20:11434 is not answering"
    );
    host.retry_now().await;
    run_for(secs(1)).await;
    assert!(is_unreachable(&host.state()));
    assert_eq!(fx.world.spawn_count(), 0);
    assert_eq!(
        fx.world.lock().locate_calls,
        0,
        "never even looks for ollama.exe"
    );

    // The remote server comes back: found by the background re-probe.
    fx.world
        .set_external("192.168.1.20:11434", EXTERNAL_VERSION);
    wait_state(&host, secs(31), "External", is_external).await;
    assert_eq!(fx.world.spawn_count(), 0);
}

#[tokio::test(start_paused = true)]
async fn allow_spawn_off_never_spawns() {
    let mut fx = Fixture::new();
    fx.cfg.allow_spawn = false;
    let host = fx.start();
    let state = wait_state(&host, secs(15), "Unreachable", is_unreachable).await;
    assert_eq!(
        unreachable_error(&state),
        "Ollama at 127.0.0.1:11434 is not answering"
    );
    host.retry_now().await;
    run_for(secs(120)).await;
    assert_eq!(fx.world.spawn_count(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_failed_spawn_is_unreachable_and_never_arms_the_switch() {
    let fx = Fixture::new();
    fx.world.lock().default_spec.fail_spawn = true;
    let host = fx.start();
    let state = wait_state(&host, secs(5), "Unreachable", is_unreachable).await;
    let error = unreachable_error(&state);
    assert!(error.starts_with("Could not start Ollama"), "{error}");
    assert!(!fx.kill.is_armed());
    assert!(!host.has_child());
}

#[tokio::test(start_paused = true)]
async fn never_launch_anything_else() {
    // The real spawner behind a scan that "finds" the tray app: refused before anything starts.
    let fx = Fixture::new();
    let tray = fx.dir.path().join("ollama app.exe");
    std::fs::write(&tray, b"").unwrap();
    fx.world.lock().exe = Some(tray);
    let deps = HostDeps {
        spawner: Arc::new(ProcessWrapSpawner::new()),
        ..fx.deps()
    };
    let host = crate::HostHandle::start(
        fx.cfg.clone(),
        deps,
        fx.kill.clone(),
        &tokio::runtime::Handle::current(),
    );
    let state = wait_state(&host, secs(15), "Unreachable", is_unreachable).await;
    let error = unreachable_error(&state);
    assert!(error.contains("refusing to run"), "{error}");
    assert!(error.contains("ollama app.exe"), "{error}");
    assert!(
        !fx.cfg.serve_log.exists(),
        "nothing was started, not even the log"
    );
    assert!(!fx.kill.is_armed());

    // retry_now goes through the same single spawn path.
    host.retry_now().await;
    let state = wait_state(&host, secs(15), "Unreachable", is_unreachable).await;
    assert!(unreachable_error(&state).contains("refusing to run"));
    assert!(!fx.cfg.serve_log.exists());
}

// ---- Starting

#[tokio::test(start_paused = true)]
async fn an_early_exit_respawns_at_once_not_after_the_readiness_timeout() {
    let fx = Fixture::new();
    fx.world.push_spec(dies_early(millis(300), "crashed"));
    let started = Instant::now();
    let host = fx.start();
    let state = wait_state(&host, secs(5), "Owned", is_owned).await;
    assert!(started.elapsed() < secs(3), "took {:?}", started.elapsed());
    assert_eq!(
        state,
        HostState::Owned {
            version: OWNED_VERSION.to_owned(),
            pid: pid_of(1)
        }
    );
    assert_eq!(fx.world.spawn_count(), 2);
    assert_eq!(host.instance(), 1, "the first child never answered");
    assert_eq!(fx.world.total_kills(), 0);
}

#[tokio::test(start_paused = true)]
async fn early_exits_count_against_the_respawn_limit() {
    let fx = Fixture::new();
    fx.world.lock().default_spec = dies_early(millis(300), "crashed again");
    let host = fx.start();
    let state = wait_state(&host, secs(10), "Unreachable", is_unreachable).await;
    let error = unreachable_error(&state);
    assert!(error.contains("3 times in 10 minutes"), "{error}");
    assert!(
        error.contains("crashed again"),
        "the log tail is shown: {error}"
    );
    assert_eq!(
        fx.world.spawn_count(),
        4,
        "the first spawn and three respawns"
    );
    assert!(!fx.kill.is_armed());
}

#[tokio::test(start_paused = true)]
async fn our_child_exiting_while_another_server_takes_the_port_is_external() {
    let fx = Fixture::new();
    fx.world.push_spec(dies_early(millis(300), ""));
    let host = fx.start();
    run_for(millis(400)).await;
    // The tray won the race for the port; our child exited at 300 ms.
    fx.world.set_external(DEFAULT_BIND, EXTERNAL_VERSION);
    wait_state(&host, secs(2), "External", is_external).await;
    assert_eq!(fx.world.spawn_count(), 1);
    assert!(!fx.kill.is_armed(), "disarmed");
    assert!(!host.has_child(), "reaped");
    assert_eq!(fx.world.total_kills(), 0);
    assert_eq!(host.instance(), 1);
}

#[tokio::test(start_paused = true)]
async fn port_in_use_moves_a_default_host_to_a_free_loopback_port() {
    let fx = Fixture::new();
    let clone = fx.client.clone();
    fx.world.push_spec(dies_early(millis(100), PORT_IN_USE_LOG));
    let host = fx.start();
    let mut notices = host.notices();
    // Another program took the port between our port check and our child's bind.
    hold_after_first_spawn(&fx, DEFAULT_BIND).await;
    let state = wait_state(&host, secs(5), "Owned", is_owned).await;
    assert_eq!(
        state,
        HostState::Owned {
            version: OWNED_VERSION.to_owned(),
            pid: pid_of(1)
        }
    );
    assert_eq!(fx.world.spawn_count(), 2);
    assert_eq!(
        fx.world.spawn(1).var("OLLAMA_HOST"),
        Some("127.0.0.1:54321")
    );
    assert_eq!(fx.client.base_url(), "http://127.0.0.1:54321");
    assert_eq!(
        clone.base_url(),
        "http://127.0.0.1:54321",
        "every clone follows"
    );
    assert_eq!(
        drain_notices(&mut notices),
        vec![UserNotice::new(
            NoticeLevel::Info,
            TITLE_PRIVATE_PORT,
            "Port 11434 is used by another program; Common Book runs its own Ollama on 54321"
        )]
    );
}

#[tokio::test(start_paused = true)]
async fn a_bind_error_whose_holder_has_gone_respawns_on_the_same_port() {
    // §7.1: the log tail leads to the port check, not straight to a private port.
    let fx = Fixture::new();
    fx.world.push_spec(dies_early(millis(100), PORT_IN_USE_LOG));
    let host = fx.start();
    let mut notices = host.notices();
    wait_state(&host, secs(5), "Owned", is_owned).await;
    assert_eq!(fx.world.spawn_count(), 2);
    assert_eq!(fx.world.spawn(1).var("OLLAMA_HOST"), Some(DEFAULT_BIND));
    assert_eq!(fx.client.base_url(), "http://127.0.0.1:11434");
    assert!(drain_notices(&mut notices).is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_port_reserved_by_windows_is_reported_as_reserved() {
    // A host the user chose: Unreachable, with the reason.
    let fx = Fixture::with_host(resolve_host(None, Some("127.0.0.1:11500")));
    fx.world.push_spec(dies_early(
        millis(100),
        &PORT_FORBIDDEN_LOG.replace("11434", "11500"),
    ));
    let host = fx.start();
    hold_after_first_spawn(&fx, "127.0.0.1:11500").await;
    let state = wait_state(&host, secs(5), "Unreachable", is_unreachable).await;
    assert_eq!(
        unreachable_error(&state),
        "Port 11500 is reserved by Windows; choose another port"
    );
    assert_eq!(fx.world.spawn_count(), 1);

    // The default host moves to a private port, and says why.
    let fx = Fixture::new();
    fx.world
        .push_spec(dies_early(millis(100), PORT_FORBIDDEN_LOG));
    let host = fx.start();
    let mut notices = host.notices();
    hold_after_first_spawn(&fx, DEFAULT_BIND).await;
    wait_state(&host, secs(5), "Owned", is_owned).await;
    assert_eq!(
        fx.world.spawn(1).var("OLLAMA_HOST"),
        Some("127.0.0.1:54321")
    );
    let notices = drain_notices(&mut notices);
    assert_eq!(notices.len(), 1);
    assert_eq!(
        notices[0].body,
        "Port 11434 is reserved by Windows; Common Book runs its own Ollama on 54321"
    );
}

#[tokio::test(start_paused = true)]
async fn port_in_use_on_a_host_the_user_chose_is_unreachable() {
    for (host, port) in [
        (resolve_host(Some("http://127.0.0.1:11434"), None), 11434),
        (resolve_host(None, Some("127.0.0.1:11500")), 11500),
    ] {
        let fx = Fixture::with_host(host);
        let log = PORT_IN_USE_LOG.replace("11434", &port.to_string());
        fx.world.push_spec(dies_early(millis(100), &log));
        let original = fx.client.base_url();
        let handle = fx.start();
        hold_after_first_spawn(&fx, &format!("127.0.0.1:{port}")).await;
        let state = wait_state(&handle, secs(5), "Unreachable", is_unreachable).await;
        assert_eq!(
            unreachable_error(&state),
            format!("Port {port} is used by another program")
        );
        assert_eq!(fx.world.spawn_count(), 1);
        assert_eq!(
            fx.client.base_url(),
            original,
            "a chosen host is never moved"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_held_port_before_spawning_behaves_the_same_way() {
    // Default host: our server goes to a private port.
    let fx = Fixture::new();
    fx.world.lock().held.insert(DEFAULT_BIND.to_owned());
    let clone = fx.client.clone();
    let host = fx.start();
    wait_state(&host, secs(5), "Owned", is_owned).await;
    assert_eq!(fx.world.spawn_count(), 1);
    assert_eq!(
        fx.world.spawn(0).var("OLLAMA_HOST"),
        Some("127.0.0.1:54321")
    );
    assert_eq!(clone.base_url(), "http://127.0.0.1:54321");

    // Settings and OLLAMA_HOST: Unreachable, nothing spawned.
    for (resolved, bind, port) in [
        (resolve_host(Some("127.0.0.1"), None), DEFAULT_BIND, 11434),
        (
            resolve_host(None, Some("0.0.0.0:11500")),
            "127.0.0.1:11500",
            11500,
        ),
    ] {
        let fx = Fixture::with_host(resolved);
        fx.world.lock().held.insert(bind.to_owned());
        let host = fx.start();
        let state = wait_state(&host, secs(15), "Unreachable", is_unreachable).await;
        assert_eq!(
            unreachable_error(&state),
            format!("Port {port} is used by another program")
        );
        assert_eq!(fx.world.spawn_count(), 0);
    }

    // Default host but no free port at all: Unreachable.
    let fx = Fixture::new();
    {
        let mut world = fx.world.lock();
        world.held.insert(DEFAULT_BIND.to_owned());
        world.free_port = None;
    }
    let host = fx.start();
    let state = wait_state(&host, secs(15), "Unreachable", is_unreachable).await;
    assert_eq!(
        unreachable_error(&state),
        "Port 11434 is used by another program"
    );
    assert_eq!(fx.world.spawn_count(), 0);
}

#[tokio::test(start_paused = true)]
async fn not_installed_wins_over_a_held_port_and_the_client_stays_put() {
    let fx = Fixture::new();
    {
        let mut world = fx.world.lock();
        world.held.insert(DEFAULT_BIND.to_owned());
        world.exe = None;
    }
    let host = fx.start();
    wait_state(&host, secs(5), "NotInstalled", |s| {
        *s == HostState::NotInstalled
    })
    .await;
    assert_eq!(fx.client.base_url(), "http://127.0.0.1:11434");
}

#[tokio::test(start_paused = true)]
async fn a_slow_server_on_the_port_is_probed_again_not_treated_as_another_program() {
    // The user's own `ollama serve` (no tray) is still discovering GPUs: it holds the port, and its first probe times
    // out instead of answering.
    let fx = Fixture::new();
    {
        let mut world = fx.world.lock();
        world.external = Some((DEFAULT_BIND.to_owned(), EXTERNAL_VERSION.to_owned()));
        world.slow_external = 2;
        world.held.insert(DEFAULT_BIND.to_owned());
    }
    let host = fx.start();
    wait_state(&host, secs(60), "External", is_external).await;
    assert_eq!(fx.world.spawn_count(), 0, "no second server beside it");
    assert_eq!(fx.client.base_url(), "http://127.0.0.1:11434");
}

#[tokio::test(start_paused = true)]
async fn a_port_holder_that_never_answers_is_another_program_after_two_rechecks() {
    let fx = Fixture::new();
    {
        let mut world = fx.world.lock();
        world.external = Some((DEFAULT_BIND.to_owned(), EXTERNAL_VERSION.to_owned()));
        world.slow_external = u32::MAX;
        world.held.insert(DEFAULT_BIND.to_owned());
    }
    let host = fx.start();
    wait_state(&host, secs(60), "Owned", is_owned).await;
    assert_eq!(
        fx.world.lock().slow_external,
        u32::MAX - 3,
        "the first probe and two rechecks"
    );
    assert_eq!(fx.world.spawn_count(), 1);
    assert_eq!(
        fx.world.spawn(0).var("OLLAMA_HOST"),
        Some("127.0.0.1:54321")
    );
    assert_eq!(fx.client.base_url(), "http://127.0.0.1:54321");
}

#[tokio::test(start_paused = true)]
async fn a_bind_error_after_a_timed_out_probe_rechecks_before_moving() {
    // Our child lost the port race to a server that is still starting (its probe timed out).
    let fx = Fixture::new();
    fx.world.push_spec(dies_early(millis(100), PORT_IN_USE_LOG));
    let host = fx.start();
    run_for(millis(150)).await;
    {
        let mut world = fx.world.lock();
        world.external = Some((DEFAULT_BIND.to_owned(), EXTERNAL_VERSION.to_owned()));
        world.slow_external = 1;
        world.held.insert(DEFAULT_BIND.to_owned());
    }
    wait_state(&host, secs(60), "External", is_external).await;
    assert_eq!(fx.world.spawn_count(), 1);
    assert_eq!(fx.client.base_url(), "http://127.0.0.1:11434");
    assert!(!fx.kill.is_armed());
}

#[tokio::test(start_paused = true)]
async fn no_answer_within_the_readiness_timeout_is_unreachable_with_the_log_tail() {
    let fx = Fixture::new();
    fx.world.lock().default_spec = ChildSpec {
        ready_after: secs(600),
        log: "loading GPU libraries\nstill discovering GPUs".to_owned(),
        ..ChildSpec::default()
    };
    let started = Instant::now();
    let host = fx.start();
    wait_state(&host, secs(1), "Starting", starting(MSG_STARTING)).await;
    let state = wait_state(&host, secs(70), "Unreachable", is_unreachable).await;
    assert!(
        started.elapsed() >= secs(60),
        "gave up after {:?}",
        started.elapsed()
    );
    let error = unreachable_error(&state);
    assert!(error.contains("did not start within 60 s"), "{error}");
    assert!(error.contains("still discovering GPUs"), "{error}");
    assert_eq!(fx.world.kills(0), 1, "our unresponsive server is stopped");
    assert!(!host.has_child());
    assert!(!fx.kill.is_armed());
    assert_eq!(fx.world.spawn_count(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_server_answering_while_our_terminated_child_drains_is_external_never_owned() {
    // Ours never answers, and its Job does not empty after the terminate (a process stuck in a driver call).
    let fx = Fixture::new();
    fx.world.lock().default_spec = ChildSpec {
        ready_after: secs(600),
        ignores_kill: true,
        ..ChildSpec::default()
    };
    let host = fx.start();
    let state = wait_state(&host, secs(80), "Unreachable", is_unreachable).await;
    assert!(
        unreachable_error(&state).contains("did not start within 60 s"),
        "{state:?}"
    );
    assert_eq!(fx.world.kills(0), 1);
    assert!(host.has_child(), "still draining");
    assert!(fx.kill.is_armed(), "the KillSwitch still covers it");

    // The tray's own server comes up on the port.
    fx.world.set_external(DEFAULT_BIND, EXTERNAL_VERSION);
    let state = wait_state(&host, secs(35), "External", |s| {
        is_external(s) || is_owned(s)
    })
    .await;
    assert_eq!(
        state,
        HostState::External {
            version: EXTERNAL_VERSION.to_owned()
        }
    );
    assert_eq!(host.instance(), 1);

    // Our child finally leaves its Job: reaped while External, and nothing else happens.
    fx.world.kill_externally(0);
    wait_until(secs(10), "the reap", || !host.has_child()).await;
    assert!(!fx.kill.is_armed());
    assert!(is_external(&host.state()));
    assert_eq!(fx.world.spawn_count(), 1);
}

#[tokio::test(start_paused = true)]
async fn after_a_private_port_fallback_a_tray_takeover_is_found_on_the_configured_host() {
    let fx = Fixture::new();
    fx.world.lock().held.insert(DEFAULT_BIND.to_owned());
    let host = fx.start();
    wait_state(&host, secs(5), "Owned", is_owned).await;
    assert_eq!(fx.client.base_url(), "http://127.0.0.1:54321");

    // The tray starts; its reapServers kills our serve and its own server answers on the configured port.
    fx.world.set_external(DEFAULT_BIND, EXTERNAL_VERSION);
    fx.world.kill_externally(0);
    wait_state(&host, secs(5), "External", is_external).await;
    assert_eq!(fx.client.base_url(), "http://127.0.0.1:11434");
    assert_eq!(host.instance(), 2);
    assert_eq!(fx.world.spawn_count(), 1, "no respawn beside the tray");
    assert!(!fx.kill.is_armed());
}

#[tokio::test(start_paused = true)]
async fn a_failed_spawn_on_a_private_port_does_not_keep_the_client_there() {
    let fx = Fixture::new();
    {
        let mut world = fx.world.lock();
        world.held.insert(DEFAULT_BIND.to_owned());
        world.default_spec.fail_spawn = true;
    }
    let host = fx.start();
    let state = wait_state(&host, secs(5), "Unreachable", is_unreachable).await;
    assert!(unreachable_error(&state).starts_with("Could not start Ollama"));
    assert_eq!(
        fx.world.spawn(0).var("OLLAMA_HOST"),
        Some("127.0.0.1:54321")
    );

    // An Ollama answers on the configured host later: the background re-probe looks there and adopts it.
    fx.world.set_external(DEFAULT_BIND, EXTERNAL_VERSION);
    wait_state(&host, secs(5), "External", is_external).await;
    assert_eq!(fx.client.base_url(), "http://127.0.0.1:11434");

    // And retry_now probes the configured host too.
    fx.world.clear_external();
    wait_state(&host, secs(120), "Unreachable again", is_unreachable).await;
    fx.world.set_external(DEFAULT_BIND, EXTERNAL_VERSION);
    host.retry_now().await;
    wait_state(&host, secs(1), "External", is_external).await;
    assert_eq!(fx.client.base_url(), "http://127.0.0.1:11434");
}

#[tokio::test(start_paused = true)]
async fn a_refused_respawn_does_not_move_the_client() {
    let fx = Fixture::new();
    {
        let mut world = fx.world.lock();
        world.held.insert(DEFAULT_BIND.to_owned());
        world.default_spec = dies_early(millis(300), "crashed");
    }
    let host = fx.start();
    let state = wait_state(&host, secs(10), "Unreachable", is_unreachable).await;
    assert!(
        unreachable_error(&state).contains("3 times in 10 minutes"),
        "{state:?}"
    );
    assert_eq!(fx.world.spawn_count(), 4);
    assert_eq!(
        fx.client.base_url(),
        "http://127.0.0.1:11434",
        "the refused respawn left the client on the configured host"
    );
}

// ---- Owned: takeover, respawn, shutdown

#[tokio::test(start_paused = true)]
async fn takeover_after_reap_servers_resets_ours_and_bumps_the_instance() {
    let fx = Fixture::new();
    let host = fx.start();
    wait_state(&host, secs(5), "Owned", is_owned).await;
    let first = host.instance();
    assert_eq!(first, 1);
    host.note_loaded_by_us(MODEL, first);
    host.note_loaded_by_us("qwen3.5:4b", first);
    assert!(host.is_ours(MODEL));
    assert_eq!(host.ours(), vec!["qwen3.5:4b".to_owned(), MODEL.to_owned()]);

    // The tray starts, its reapServers kills our serve, and its own server takes the port.
    fx.world.set_external(DEFAULT_BIND, EXTERNAL_VERSION);
    fx.world.kill_externally(0);
    let state = wait_state(&host, secs(5), "External", is_external).await;
    assert_eq!(
        state,
        HostState::External {
            version: EXTERNAL_VERSION.to_owned()
        }
    );
    assert_eq!(host.instance(), first + 1);
    assert!(host.ours().is_empty(), "\"ours\" is reset on takeover");
    assert!(!host.is_ours(MODEL));
    assert!(!fx.kill.is_armed(), "disarmed");
    assert!(!host.has_child());
    assert_eq!(fx.world.total_kills(), 0, "nothing was killed by us");
    assert_eq!(fx.world.spawn_count(), 1);

    // A load noted for the old instance is ignored; one for the current instance counts.
    host.note_loaded_by_us(MODEL, first);
    assert!(host.ours().is_empty());
    host.note_loaded_by_us(MODEL, first + 1);
    assert_eq!(host.ours(), vec![MODEL.to_owned()]);
    host.note_unloaded(MODEL);
    assert!(!host.is_ours(MODEL));

    // Quit in EXTERNAL mode never touches the tray's server.
    let report = host.graceful_shutdown(millis(1500)).await;
    assert_eq!(report.mode, "external");
    assert!(!report.killed);
    assert!(report.unloaded.is_empty());
    assert_eq!(fx.world.total_kills(), 0);
}

#[tokio::test(start_paused = true)]
async fn an_unexpected_exit_with_nothing_answering_respawns() {
    let fx = Fixture::new();
    let host = fx.start();
    wait_state(&host, secs(5), "Owned", is_owned).await;
    host.note_loaded_by_us(MODEL, host.instance());
    fx.world.kill_externally(0);
    wait_until(secs(5), "a respawn", || host.instance() == 2).await;
    assert_eq!(
        host.state(),
        HostState::Owned {
            version: OWNED_VERSION.to_owned(),
            pid: pid_of(1)
        }
    );
    assert!(
        host.ours().is_empty(),
        "a new server has none of our models"
    );
    assert_eq!(fx.world.spawn_count(), 2);
    assert!(fx.kill.is_armed());
}

#[tokio::test(start_paused = true)]
async fn respawns_are_limited_to_three_per_ten_minutes() {
    let fx = Fixture::new();
    fx.world.lock().default_spec = ChildSpec {
        exit_after: Some(secs(30)),
        log: "fatal: CUDA error".to_owned(),
        ..ChildSpec::default()
    };
    let host = fx.start();
    let state = wait_state(&host, secs(600), "Unreachable", is_unreachable).await;
    let error = unreachable_error(&state);
    assert!(error.contains("3 times in 10 minutes"), "{error}");
    assert!(error.contains("fatal: CUDA error"), "{error}");
    assert_eq!(fx.world.spawn_count(), 4);
    assert!(!fx.kill.is_armed());

    // Parked: background re-probes never spawn.
    run_for(secs(20 * 60)).await;
    assert_eq!(fx.world.spawn_count(), 4);
    assert!(is_unreachable(&host.state()));

    // Retry starts a fresh attempt.
    host.retry_now().await;
    wait_state(&host, secs(5), "Owned", is_owned).await;
    assert_eq!(fx.world.spawn_count(), 5);
}

#[tokio::test(start_paused = true)]
async fn respawns_spread_over_more_than_ten_minutes_are_not_limited() {
    let fx = Fixture::new();
    fx.world.lock().default_spec = ChildSpec {
        exit_after: Some(secs(4 * 60)),
        ..ChildSpec::default()
    };
    let host = fx.start();
    run_for(secs(30 * 60 + 30)).await;
    assert!(is_owned(&host.state()), "state: {:?}", host.state());
    assert_eq!(fx.world.spawn_count(), 8);
}

#[tokio::test(start_paused = true)]
async fn begin_shutdown_then_child_exit_is_deliberate() {
    let fx = Fixture::new();
    let host = fx.start();
    wait_state(&host, secs(5), "Owned", is_owned).await;
    let probes = fx.world.probes();

    host.begin_shutdown();
    assert_eq!(host.state(), HostState::Stopping, "published synchronously");
    host.begin_shutdown();
    assert_eq!(host.state(), HostState::Stopping, "idempotent");

    // The server exits (as the KillSwitch would make it): no re-probe, no takeover, no respawn.
    fx.world.kill_externally(0);
    run_for(secs(120)).await;
    assert_eq!(host.state(), HostState::Stopping);
    assert_eq!(fx.world.spawn_count(), 1);
    assert_eq!(fx.world.probes(), probes);
    assert!(
        !host.has_child(),
        "the exit is confirmed and the child reaped"
    );
    assert!(!fx.kill.is_armed());

    // retry_now is a no-op while Stopping.
    tokio::time::timeout(secs(1), host.retry_now())
        .await
        .expect("retry_now returns at once while Stopping");
    run_for(secs(10)).await;
    assert_eq!(fx.world.spawn_count(), 1);
    assert_eq!(fx.world.probes(), probes);
}

#[tokio::test(start_paused = true)]
async fn a_fired_kill_switch_alone_is_treated_as_deliberate() {
    // The panic hook's path: it can fire the switch but cannot reach the HostHandle.
    let fx = Fixture::new();
    let host = fx.start();
    wait_state(&host, secs(5), "Owned", is_owned).await;
    let probes = fx.world.probes();
    assert!(fx.kill.fire());
    assert_eq!(fx.world.kills(0), 1);
    wait_state(&host, secs(5), "Stopping", |s| *s == HostState::Stopping).await;
    run_for(secs(120)).await;
    assert_eq!(host.state(), HostState::Stopping);
    assert_eq!(fx.world.spawn_count(), 1);
    assert_eq!(fx.world.probes(), probes);
    assert!(!host.has_child());
}

#[tokio::test(start_paused = true)]
async fn a_switch_fired_before_start_never_probes_or_spawns() {
    let fx = Fixture::new();
    fx.kill.fire();
    let host = fx.start();
    run_for(secs(30)).await;
    assert_eq!(host.state(), HostState::Stopping);
    assert_eq!(fx.world.probes(), 0);
    assert_eq!(fx.world.spawn_count(), 0);
}

#[tokio::test(start_paused = true)]
async fn graceful_shutdown_owned_fires_the_switch_and_sends_nothing() {
    let fx = Fixture::new();
    let host = fx.start();
    wait_state(&host, secs(5), "Owned", is_owned).await;
    host.note_loaded_by_us(MODEL, host.instance());
    let (probes, tags) = {
        let world = fx.world.lock();
        (world.probes, world.tags_calls)
    };

    let report = host.graceful_shutdown(millis(1500)).await;
    assert_eq!(report.mode, "owned");
    assert!(report.killed);
    assert!(report.unloaded.is_empty(), "the host never unloads models");
    assert!(report.elapsed_ms <= 1500, "{report:?}");
    assert_eq!(fx.world.kills(0), 1);
    assert!(fx.kill.is_fired());
    assert!(!fx.kill.is_armed());
    assert!(
        !host.has_child(),
        "the child left its Job before the report"
    );
    assert_eq!(host.state(), HostState::Stopping);

    run_for(secs(60)).await;
    let world = fx.world.lock();
    assert_eq!(
        (world.probes, world.tags_calls),
        (probes, tags),
        "no request of any kind"
    );
    assert_eq!(world.spawns.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn graceful_shutdown_external_and_none() {
    let fx = Fixture::new();
    fx.world.set_external(DEFAULT_BIND, EXTERNAL_VERSION);
    let host = fx.start();
    wait_state(&host, secs(5), "External", is_external).await;
    let probes = fx.world.probes();
    let report = host.graceful_shutdown(millis(1500)).await;
    assert_eq!(report.mode, "external");
    assert!(!report.killed);
    assert!(report.unloaded.is_empty());
    assert_eq!(fx.world.probes(), probes);
    assert_eq!(host.state(), HostState::Stopping);

    let fx = Fixture::new();
    fx.world.lock().exe = None;
    let host = fx.start();
    wait_state(&host, secs(5), "NotInstalled", |s| {
        *s == HostState::NotInstalled
    })
    .await;
    let report = host.graceful_shutdown(millis(1500)).await;
    assert_eq!(report.mode, "none");
    assert!(!report.killed);
}

#[tokio::test(start_paused = true)]
async fn retry_now_while_connected_changes_nothing() {
    let fx = Fixture::new();
    let host = fx.start();
    wait_state(&host, secs(5), "Owned", is_owned).await;
    tokio::time::timeout(secs(1), host.retry_now())
        .await
        .expect("acknowledged at the next tick");
    run_for(secs(5)).await;
    assert!(is_owned(&host.state()));
    assert_eq!(fx.world.spawn_count(), 1);
    assert_eq!(host.instance(), 1);
}

// ---- External

#[tokio::test(start_paused = true)]
async fn an_external_server_that_disappears_is_reprobed_with_backoff_then_replaced_by_ours() {
    let fx = Fixture::new();
    fx.world.set_external(DEFAULT_BIND, EXTERNAL_VERSION);
    let host = fx.start();
    wait_state(&host, secs(5), "External", is_external).await;
    host.note_loaded_by_us(MODEL, host.instance());
    fx.world.clear_external();
    // Lost after the 5 s health probe and its confirmation 250 ms later.
    wait_state(&host, secs(10), "Probing", |s| *s == HostState::Probing).await;
    let lost_at = fx.world.probes();
    // Re-probed after 2, 4, 8, 16 and 30 s (about a minute) before anything is spawned: a user restarting their own
    // `ollama serve` gets the port back.
    run_for(secs(55)).await;
    assert_eq!(
        fx.world.probes() - lost_at,
        4,
        "probes at +2, +6, +14 and +30 s"
    );
    assert_eq!(fx.world.spawn_count(), 0);
    assert_eq!(host.state(), HostState::Probing);
    wait_state(&host, secs(10), "Owned", is_owned).await;
    assert_eq!(host.instance(), 2);
    assert!(host.ours().is_empty());
    assert_eq!(fx.world.spawn_count(), 1);
}

#[tokio::test(start_paused = true)]
async fn an_external_server_back_during_the_reprobes_is_a_new_instance() {
    let fx = Fixture::new();
    fx.world.set_external(DEFAULT_BIND, EXTERNAL_VERSION);
    let host = fx.start();
    wait_state(&host, secs(5), "External", is_external).await;
    host.note_loaded_by_us(MODEL, host.instance());
    fx.world.clear_external();
    wait_state(&host, secs(10), "Probing", |s| *s == HostState::Probing).await;
    run_for(secs(10)).await;
    fx.world.set_external(DEFAULT_BIND, EXTERNAL_VERSION);
    wait_state(&host, secs(20), "External", is_external).await;
    assert_eq!(host.instance(), 2);
    assert!(host.ours().is_empty());
    assert_eq!(fx.world.spawn_count(), 0);
}

#[tokio::test(start_paused = true)]
async fn retry_now_while_a_lost_server_is_reprobed_goes_on_at_once() {
    let fx = Fixture::new();
    fx.world.set_external(DEFAULT_BIND, EXTERNAL_VERSION);
    let host = fx.start();
    wait_state(&host, secs(5), "External", is_external).await;
    fx.world.clear_external();
    wait_state(&host, secs(10), "Probing", |s| *s == HostState::Probing).await;
    tokio::time::timeout(secs(1), host.retry_now())
        .await
        .expect("taken at once");
    wait_state(&host, secs(3), "Owned", is_owned).await;
    assert_eq!(fx.world.spawn_count(), 1);
}

#[tokio::test(start_paused = true)]
async fn an_external_restart_with_another_version_is_a_new_instance() {
    let fx = Fixture::new();
    fx.world.set_external(DEFAULT_BIND, EXTERNAL_VERSION);
    let host = fx.start();
    wait_state(&host, secs(5), "External", is_external).await;
    host.note_loaded_by_us(MODEL, 1);
    fx.world.set_external(DEFAULT_BIND, "0.31.0");
    let state = wait_state(&host, secs(10), "the new version", |s| {
        *s == HostState::External {
            version: "0.31.0".to_owned(),
        }
    })
    .await;
    assert!(is_external(&state));
    assert_eq!(host.instance(), 2);
    assert!(host.ours().is_empty());
    assert_eq!(fx.world.spawn_count(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_refused_health_probe_then_an_answer_is_a_restarted_server() {
    // §4.6: the instance bumps on "an external server reappearing". A refused probe means nothing listened: the
    // process that answers 250 ms later is a new one, even with the same version, and has none of our models.
    let fx = Fixture::new();
    fx.world.set_external(DEFAULT_BIND, EXTERNAL_VERSION);
    let host = fx.start();
    wait_state(&host, secs(5), "External", is_external).await;
    host.note_loaded_by_us(MODEL, 1);
    run_for(millis(4950)).await;
    fx.world.clear_external();
    run_for(millis(100)).await;
    fx.world.set_external(DEFAULT_BIND, EXTERNAL_VERSION);
    run_for(secs(20)).await;
    assert!(is_external(&host.state()));
    assert_eq!(host.instance(), 2);
    assert!(host.ours().is_empty(), "\"ours\" was cleared");
    assert_eq!(fx.world.spawn_count(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_timed_out_health_probe_is_a_busy_server_not_a_new_one() {
    let fx = Fixture::new();
    fx.world.set_external(DEFAULT_BIND, EXTERNAL_VERSION);
    let host = fx.start();
    wait_state(&host, secs(5), "External", is_external).await;
    host.note_loaded_by_us(MODEL, 1);
    run_for(millis(4950)).await;
    // The 5 s health probe times out; the confirming probe 250 ms later is answered.
    fx.world.lock().slow_external = 1;
    run_for(secs(20)).await;
    assert_eq!(fx.world.lock().slow_external, 0, "the timeout happened");
    assert!(is_external(&host.state()));
    assert_eq!(host.instance(), 1);
    assert_eq!(host.ours(), vec![MODEL.to_owned()]);
    assert_eq!(fx.world.spawn_count(), 0);
}

// ---- the empty /api/tags decision tree (§7.1)

fn expect_models(fx: &mut Fixture) {
    fx.cfg.expected_models = vec![MODEL.to_owned(), "qwen3.5:4b".to_owned()];
}

#[tokio::test(start_paused = true)]
async fn tray_custom_folder_causes_exactly_one_respawn_with_ollama_models() {
    let mut fx = Fixture::new();
    expect_models(&mut fx);
    let custom = r"D:\Ollama Models";
    {
        let mut world = fx.world.lock();
        world.models_by_dir.insert(String::new(), Vec::new());
        world
            .models_by_dir
            .insert(custom.to_owned(), vec![MODEL.to_owned()]);
        world.hint = ModelsDirHint::TrayCustom(PathBuf::from(custom));
    }
    let host = fx.start();
    wait_until(secs(30), "the models respawn", || host.instance() == 2).await;
    assert_eq!(fx.world.spawn_count(), 2);
    assert_eq!(fx.world.spawn(0).var("OLLAMA_MODELS"), None);
    assert_eq!(fx.world.spawn(1).var("OLLAMA_MODELS"), Some(custom));
    assert_eq!(fx.world.kills(0), 1, "our first server was stopped once");
    assert_eq!(fx.world.kills(1), 0);
    assert_eq!(
        host.state(),
        HostState::Owned {
            version: OWNED_VERSION.to_owned(),
            pid: pid_of(1)
        }
    );
    assert!(fx.kill.is_armed());
    run_for(secs(120)).await;
    assert_eq!(fx.world.spawn_count(), 2);
    assert!(is_owned(&host.state()));
}

#[tokio::test(start_paused = true)]
async fn the_models_respawn_happens_at_most_once_per_session() {
    let mut fx = Fixture::new();
    expect_models(&mut fx);
    let custom = r"D:\Ollama Models";
    {
        let mut world = fx.world.lock();
        world.models_by_dir.insert(String::new(), Vec::new());
        world.hint = ModelsDirHint::TrayCustom(PathBuf::from(custom));
        // The custom folder turns out to be empty as well.
    }
    let host = fx.start();
    wait_until(secs(30), "the models respawn", || host.instance() == 2).await;
    run_for(secs(30)).await;
    assert_eq!(fx.world.spawn_count(), 2, "no second kill-and-respawn");
    assert!(is_owned(&host.state()));

    // Even when the hint names another folder and our server is respawned for another reason.
    fx.world.lock().hint = ModelsDirHint::TrayCustom(PathBuf::from(r"E:\Other"));
    fx.world.kill_externally(1);
    wait_until(secs(30), "the crash respawn", || host.instance() == 3).await;
    run_for(secs(30)).await;
    assert_eq!(fx.world.spawn_count(), 3);
    assert_eq!(
        fx.world.spawn(2).var("OLLAMA_MODELS"),
        Some(custom),
        "later spawns keep the folder"
    );
    assert_eq!(fx.world.kills(2), 0);
    assert_eq!(fx.world.kills(0), 1);
    assert!(is_owned(&host.state()));
}

#[tokio::test(start_paused = true)]
async fn empty_tags_with_the_default_folder_stays_owned_and_launches_nothing() {
    for hint in [
        ModelsDirHint::Default { has_models: false },
        ModelsDirHint::Default { has_models: true },
        ModelsDirHint::EnvVar(PathBuf::from(r"F:\models")),
    ] {
        let mut fx = Fixture::new();
        expect_models(&mut fx);
        {
            let mut world = fx.world.lock();
            world.models_by_dir.insert(String::new(), Vec::new());
            world.hint = hint.clone();
            // The tray is installed but not running: guidance only, never a launch.
            world.tray_installed = true;
        }
        let host = fx.start();
        let mut notices = host.notices();
        wait_state(&host, secs(5), "Owned", is_owned).await;
        run_for(secs(120)).await;
        assert!(is_owned(&host.state()), "{hint:?}");
        assert_eq!(fx.world.spawn_count(), 1, "{hint:?}");
        assert_eq!(fx.world.total_kills(), 0, "{hint:?}");
        assert_eq!(
            fx.world.spawn(0).exe,
            PathBuf::from(r"C:\Ollama\ollama.exe")
        );
        assert_eq!(fx.world.lock().tags_calls, 1, "checked once per spawn");
        // Step 2's guidance, in words only, when the hint is inconclusive (no custom folder of the tray was found).
        // With the user's own OLLAMA_MODELS the tray sees the same folder, so there is nothing to suggest.
        let expected = match hint {
            ModelsDirHint::Default { .. } => vec![
                UserNotice::new(NoticeLevel::Info, TITLE_TRAY_GUIDANCE, MSG_TRAY_GUIDANCE)
                    .with_action(NoticeAction::StartOllama),
            ],
            _ => Vec::new(),
        };
        assert_eq!(drain_notices(&mut notices), expected, "{hint:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn no_guidance_while_the_tray_runs_or_when_it_is_not_installed() {
    for (installed, running) in [(true, true), (false, false)] {
        let mut fx = Fixture::new();
        expect_models(&mut fx);
        {
            let mut world = fx.world.lock();
            world.models_by_dir.insert(String::new(), Vec::new());
            world.hint = ModelsDirHint::Default { has_models: false };
            world.tray_installed = installed;
            // A running tray would be waited for first; its server never answers here.
            world.tray_running = running;
        }
        let host = fx.start();
        let mut notices = host.notices();
        wait_state(&host, secs(30), "Owned", is_owned).await;
        run_for(secs(5)).await;
        assert!(drain_notices(&mut notices).is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn a_models_respawn_whose_kill_does_not_drain_waits_for_it() {
    let mut fx = Fixture::new();
    expect_models(&mut fx);
    let custom = r"D:\Ollama Models";
    {
        let mut world = fx.world.lock();
        world.models_by_dir.insert(String::new(), Vec::new());
        world
            .models_by_dir
            .insert(custom.to_owned(), vec![MODEL.to_owned()]);
        world.hint = ModelsDirHint::TrayCustom(PathBuf::from(custom));
        world.script.push_back(ChildSpec {
            ignores_kill: true,
            ..ChildSpec::default()
        });
    }
    let host = fx.start();
    let state = wait_state(&host, secs(30), "still stopping", is_unreachable).await;
    assert_eq!(unreachable_error(&state), MSG_STILL_STOPPING);
    assert_eq!(fx.world.kills(0), 1);
    run_for(secs(60)).await;
    assert_eq!(fx.world.spawn_count(), 1, "never a second server beside it");

    // It finally leaves its Job: reaped, then our server starts with the tray's folder.
    fx.world.kill_externally(0);
    wait_state(&host, secs(40), "Owned", is_owned).await;
    assert_eq!(fx.world.spawn_count(), 2);
    assert_eq!(fx.world.spawn(1).var("OLLAMA_MODELS"), Some(custom));
    assert_eq!(host.instance(), 2);
}

#[tokio::test(start_paused = true)]
async fn configured_models_present_skip_the_hint() {
    let mut fx = Fixture::new();
    expect_models(&mut fx);
    fx.world.lock().hint = ModelsDirHint::TrayCustom(PathBuf::from(r"D:\Ollama Models"));
    let host = fx.start();
    wait_state(&host, secs(5), "Owned", is_owned).await;
    run_for(secs(30)).await;
    assert_eq!(fx.world.spawn_count(), 1);
    assert_eq!(fx.world.total_kills(), 0);
}

// ---- supervisor panics

#[tokio::test(start_paused = true)]
async fn a_supervisor_panic_restarts_it_without_terminating_the_job() {
    let fx = Fixture::new();
    let host = fx.start();
    wait_state(&host, secs(5), "Owned", is_owned).await;
    let mut notices = host.notices();
    fx.world.lock().panics_left = 1;
    run_for(secs(2)).await;
    assert_eq!(fx.world.lock().panics_left, 0, "the panic happened");
    assert_eq!(fx.world.kills(0), 0, "the job was never terminated");
    assert!(host.has_child(), "the child slot is still Some");
    assert!(fx.kill.is_armed());
    assert!(is_owned(&host.state()));
    let notices = drain_notices(&mut notices);
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert_eq!(notices[0].level, NoticeLevel::Info);
    assert_eq!(notices[0].title, TITLE_RESTARTED);

    // The restarted supervisor keeps polling: it notices the next exit and respawns.
    fx.world.kill_externally(0);
    wait_until(secs(5), "a respawn", || host.instance() == 2).await;
    assert_eq!(fx.world.spawn_count(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_fourth_panic_within_ten_minutes_goes_unreachable_and_leaves_the_child_running() {
    let fx = Fixture::new();
    let host = fx.start();
    wait_state(&host, secs(5), "Owned", is_owned).await;
    fx.world.lock().panics_left = 4;
    let state = wait_state(&host, secs(5), "Unreachable", is_unreachable).await;
    assert_eq!(unreachable_error(&state), MSG_GAVE_UP);
    assert_eq!(fx.world.lock().panics_left, 0);
    assert_eq!(fx.world.kills(0), 0, "still not terminated");
    assert!(host.has_child());
    assert!(fx.kill.is_armed(), "the KillSwitch still kills it at quit");

    // No supervisor: retry_now returns instead of hanging.
    tokio::time::timeout(secs(1), host.retry_now())
        .await
        .expect("retry_now does not hang without a supervisor");

    // Quit still kills our server and confirms its exit.
    let report = host.graceful_shutdown(millis(1500)).await;
    assert_eq!(report.mode, "owned");
    assert!(report.killed);
    assert_eq!(fx.world.kills(0), 1);
    assert!(!host.has_child());
}

#[tokio::test(start_paused = true)]
async fn panics_spread_over_more_than_ten_minutes_keep_restarting() {
    let fx = Fixture::new();
    let host = fx.start();
    wait_state(&host, secs(5), "Owned", is_owned).await;
    fx.world.lock().panics_left = 3;
    run_for(secs(11 * 60)).await;
    assert!(is_owned(&host.state()));
    fx.world.lock().panics_left = 3;
    run_for(secs(5)).await;
    assert!(is_owned(&host.state()), "state: {:?}", host.state());
    assert_eq!(fx.world.kills(0), 0);
    fx.world.kill_externally(0);
    wait_until(secs(5), "a respawn", || host.instance() == 2).await;
}

// ---- configuration and notices

#[test]
fn out_of_range_timings_are_clamped() {
    let mut cfg = HostConfig::new(resolve_host(None, None), PathBuf::from("ollama-serve.log"));
    cfg.poll_interval = Duration::ZERO;
    cfg.probe_timeout = Duration::MAX;
    cfg.readiness_timeout = Duration::MAX;
    cfg.tray_wait = Duration::MAX;
    let cfg = clamp_timings(cfg);
    assert_eq!(cfg.poll_interval, millis(10));
    assert_eq!(cfg.probe_timeout, secs(600));
    assert_eq!(cfg.readiness_timeout, secs(3600));
    assert_eq!(cfg.tray_wait, secs(3600));

    // The design's values are kept as they are.
    let design = HostConfig::new(resolve_host(None, None), PathBuf::from("ollama-serve.log"));
    let kept = clamp_timings(design.clone());
    assert_eq!(kept.poll_interval, design.poll_interval);
    assert_eq!(kept.probe_timeout, design.probe_timeout);
    assert_eq!(kept.readiness_timeout, design.readiness_timeout);
    assert_eq!(kept.tray_wait, design.tray_wait);
}

#[tokio::test(start_paused = true)]
async fn the_first_notices_receiver_gets_what_was_raised_before_it_asked() {
    let fx = Fixture::new();
    fx.world.lock().held.insert(DEFAULT_BIND.to_owned());
    let host = fx.start();
    wait_state(&host, secs(5), "Owned", is_owned).await;
    // Taken only after the fallback happened.
    let mut first = host.notices();
    let mut later = host.notices();
    assert_eq!(drain_notices(&mut first).len(), 1);
    assert!(drain_notices(&mut later).is_empty());
}
