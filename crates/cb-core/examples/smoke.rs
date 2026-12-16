//! Smoke test of the real core against the user's real Ollama, read-only:
//! - all app folders live in a temporary directory (the user's data is never touched);
//! - `allow_spawn = false` (never starts Ollama), offline, no auto-enrichment, no embedding profile;
//! - only `/api/version`, `/api/tags` and `/api/ps` are called (no model is loaded or unloaded by us).
//!
//! Run from PowerShell: `cargo run -p cb-core --example smoke`

use std::time::{Duration, Instant};

use cb_core::{CoreConfig, KillSwitch, new_recovery_registry, start};
use cb_settings::AppDirs;
use cb_types::{HostState, Secrets};
use futures::executor::block_on;

fn main() {
    let tmp = tempfile::tempdir().expect("temp dir");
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

    let kill = KillSwitch::new();
    let recovery = new_recovery_registry(&dirs);
    let cfg = CoreConfig {
        dirs,
        settings,
        secrets: Secrets::default(),
        worker_threads: CoreConfig::DEFAULT_WORKER_THREADS,
        kill,
        recovery,
        env_ollama_host: std::env::var("OLLAMA_HOST").ok(),
    };
    let t0 = Instant::now();
    let core = match start(cfg) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("start failed: {e}");
            std::process::exit(1);
        }
    };
    println!("core started in {} ms", t0.elapsed().as_millis());
    let api = core.api();

    // Wait (up to 20 s) for the host supervisor to settle.
    let deadline = Instant::now() + Duration::from_secs(20);
    let status = loop {
        let s = block_on(api.system_status()).expect("system_status");
        let settled = !matches!(s.host, HostState::Probing | HostState::Starting { .. });
        if settled || Instant::now() > deadline {
            break s;
        }
        std::thread::sleep(Duration::from_millis(250));
    };
    println!("host: {:?}", status.host);
    println!("network enabled: {}", status.network_enabled);

    match block_on(api.model_inventory()) {
        Ok(models) => {
            println!("installed models ({}):", models.len());
            for m in models {
                println!(
                    "  {:<32} role={:<10} loaded={}",
                    m.name,
                    m.role.map(|r| format!("{r:?}")).unwrap_or_default(),
                    m.loaded
                        .map(|l| format!("yes (ours: {})", l.ours))
                        .unwrap_or_else(|| "no".into())
                );
            }
        }
        Err(e) => println!("model inventory unavailable: {e}"),
    }

    let report = block_on(api.shutdown(Duration::from_secs(5))).expect("shutdown");
    println!(
        "shutdown: mode={} killed={} unloaded={:?} in {} ms",
        report.mode, report.killed, report.unloaded, report.elapsed_ms
    );
    core.release_runtime(Duration::from_secs(2));
}
