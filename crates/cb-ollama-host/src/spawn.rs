//! [`ProcessWrapSpawner`]: exactly `<ollama.exe> serve` inside a Job Object, and nothing else (§7.1 "spawn").
//!
//! `CommandWrap::with_new(exe, |c| { c.arg("serve").envs(env).stdin(null).stdout(log).stderr(log); })
//! .wrap(CreationFlags(CREATE_NO_WINDOW)).wrap(JobObject).wrap(KillOnDrop).spawn()`; the log is rotated
//! (`ollama-serve.log` -> `ollama-serve.1.log`) before each spawn, as housekeeping that never blocks the spawn.

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use process_wrap::std::CommandWrap;

use crate::{HostError, KillTarget, ServerChild, Spawner};

/// The only program this crate ever starts.
pub(crate) const OLLAMA_EXE: &str = "ollama.exe";

/// The only argument it is ever given.
pub(crate) const SERVE_ARG: &str = "serve";

/// Opt-in variables (`settings.models.owned_kv_cache_q8`, §7.1) that our server gets only from the spawn environment,
/// never from the user's inherited one: they change the KV cache the calibration baseline was measured with.
pub(crate) const OPT_IN_ONLY: [&str; 2] = ["OLLAMA_FLASH_ATTENTION", "OLLAMA_KV_CACHE_TYPE"];

/// The real [`Spawner`] (process-wrap with CreationFlags + JobObject + KillOnDrop). Refuses, without starting
/// anything, any exe whose file name is not `ollama.exe` (case-insensitive); the command it builds has exactly one
/// argument, `serve`. `OLLAMA_FLASH_ATTENTION` and `OLLAMA_KV_CACHE_TYPE` come only from `env` (an inherited value is
/// removed). The log is rotated if it can be; if not (a file held open by another program), the new server appends
/// to the current log, and runs without one if even that cannot be opened.
///
/// Additive (not in §4.6, which names it only as `HostDeps::real`'s spawner): public so the gated Windows integration
/// test (`CB_IT_OLLAMA_SPAWN=1`) can use it directly.
#[derive(Debug, Default)]
pub struct ProcessWrapSpawner {
    _priv: (),
}

impl ProcessWrapSpawner {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Spawner for ProcessWrapSpawner {
    fn spawn(
        &self,
        exe: &Path,
        env: &[(String, String)],
        log: &Path,
    ) -> io::Result<(Box<dyn ServerChild>, KillTarget)> {
        ensure_ollama_exe(exe)?;
        let (stdout, stderr) = open_log(log);
        let mut command = serve_command(exe, env, stdout, stderr);
        spawn_in_job(&mut command)
    }
}

/// The new server's stdout and stderr: the rotated log; or, if rotation fails, the current log in append mode (no
/// earlier output is lost); or nothing at all. Never fails: the log is housekeeping and must not stop Ollama.
fn open_log(log: &Path) -> (Stdio, Stdio) {
    let opened = match rotate_log(log) {
        Ok(()) => File::create(log),
        Err(err) => {
            tracing::warn!(%err, path = %log.display(), "cannot rotate the Ollama server log; appending to it");
            OpenOptions::new().create(true).append(true).open(log)
        }
    };
    let pair = opened.and_then(|out| {
        let err = out.try_clone()?;
        Ok((out, err))
    });
    match pair {
        Ok((out, err)) => (out.into(), err.into()),
        Err(err) => {
            tracing::warn!(%err, path = %log.display(), "cannot open the Ollama server log; the server runs without one");
            (Stdio::null(), Stdio::null())
        }
    }
}

/// `Ok` only for a path whose file name is `ollama.exe` (any case). The error wraps [`HostError::SpawnFailed`].
pub(crate) fn ensure_ollama_exe(exe: &Path) -> io::Result<()> {
    let is_ollama = exe
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case(OLLAMA_EXE));
    if is_ollama {
        Ok(())
    } else {
        Err(io::Error::other(HostError::SpawnFailed(format!(
            "refusing to run {}: {} only ever starts {OLLAMA_EXE} {SERVE_ARG}",
            exe.display(),
            cb_types::APP_NAME
        ))))
    }
}

/// `ollama-serve.log` -> `ollama-serve.1.log` (an older `.1` is replaced), so exactly the current and the previous log
/// exist. Creates the log's folder if needed. One rename that replaces its target (`MoveFileExW` with
/// `MOVEFILE_REPLACE_EXISTING` / POSIX semantics), so a failure (either file held open without `FILE_SHARE_DELETE`)
/// leaves both logs as they were.
pub(crate) fn rotate_log(log: &Path) -> io::Result<()> {
    if let Some(dir) = log.parent().filter(|d| !d.as_os_str().is_empty()) {
        fs::create_dir_all(dir)?;
    }
    if log.exists() {
        fs::rename(log, previous_log(log))?;
    }
    Ok(())
}

/// `dir\ollama-serve.log` -> `dir\ollama-serve.1.log`.
pub(crate) fn previous_log(log: &Path) -> PathBuf {
    let stem = log.file_stem().map(OsString::from).unwrap_or_default();
    let mut name = stem;
    name.push(".1");
    if let Some(ext) = log.extension() {
        name.push(".");
        name.push(ext);
    }
    log.with_file_name(name)
}

/// `<exe> serve` with `env` added to the inherited environment (minus the [`OPT_IN_ONLY`] variables `env` does not
/// set), stdin closed and both outputs sent to the log, wrapped for a Job Object.
fn serve_command(
    exe: &Path,
    env: &[(String, String)],
    stdout: Stdio,
    stderr: Stdio,
) -> CommandWrap {
    let mut command = CommandWrap::with_new(exe, |c| {
        for key in OPT_IN_ONLY {
            if !env.iter().any(|(k, _)| k.eq_ignore_ascii_case(key)) {
                c.env_remove(key);
            }
        }
        c.arg(SERVE_ARG)
            .envs(env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::null())
            .stdout(stdout)
            .stderr(stderr);
    });
    wrap_for_job(&mut command);
    command
}

/// The wrapper stack, in this order: `CreationFlags(CREATE_NO_WINDOW)`, `JobObject`, `KillOnDrop` (`JobObject` sets
/// `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` only when `KillOnDrop` is present; the returned box is a `KillOnDropChild`
/// whose `inner()` is the `JobObjectChild`).
#[cfg(windows)]
fn wrap_for_job(command: &mut CommandWrap) {
    use process_wrap::std::{CreationFlags, JobObject, KillOnDrop};
    use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
    command
        .wrap(CreationFlags(CREATE_NO_WINDOW))
        .wrap(JobObject)
        .wrap(KillOnDrop);
}

#[cfg(not(windows))]
fn wrap_for_job(command: &mut CommandWrap) {
    command.wrap(process_wrap::std::KillOnDrop);
}

/// Spawns `command` (already wrapped by [`wrap_for_job`]) and finds its Job Object. A stack without a job is never
/// handed out: it is dropped (on the reaper thread, which kills it) and an error returned.
#[cfg(windows)]
fn spawn_in_job(command: &mut CommandWrap) -> io::Result<(Box<dyn ServerChild>, KillTarget)> {
    use crate::OwnedChild;

    let child = OwnedChild::new(command.spawn()?);
    let job = child.wrapper().and_then(find_job_handle).cloned();
    match job {
        Some(job) => {
            tracing::info!(
                pid = child.pid(),
                "started our own Ollama server inside a Job Object"
            );
            Ok((Box::new(child), KillTarget::Job(job)))
        }
        None => {
            drop(child);
            Err(io::Error::other(HostError::SpawnFailed(
                "the spawned server has no Job Object".to_owned(),
            )))
        }
    }
}

#[cfg(not(windows))]
fn spawn_in_job(_command: &mut CommandWrap) -> io::Result<(Box<dyn ServerChild>, KillTarget)> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        HostError::SpawnFailed("spawning Ollama needs Windows Job Objects".to_owned()),
    ))
}

/// Walks the wrapper stack through `inner()` and downcasts each layer through `&dyn Any` (`ChildWrapper: Any`) until
/// it reaches the `JobObjectChild`. Stops at the terminal layer (whose `inner()` is itself).
#[cfg(windows)]
fn find_job_handle(
    top: &dyn process_wrap::std::ChildWrapper,
) -> Option<&process_wrap::std::JobObjectHandle> {
    use std::any::Any;

    use process_wrap::std::JobObjectChild;

    let mut layer = top;
    loop {
        if let Some(job_child) = (layer as &dyn Any).downcast_ref::<JobObjectChild>() {
            return Some(job_child.job_handle());
        }
        let next = layer.inner();
        if std::ptr::addr_eq(layer, next) {
            return None;
        }
        layer = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_ollama_exe_may_be_started() {
        for ok in [
            r"C:\Users\me\AppData\Local\Programs\Ollama\ollama.exe",
            r"C:\Program Files\Ollama\OLLAMA.EXE",
            "ollama.exe",
        ] {
            assert!(ensure_ollama_exe(Path::new(ok)).is_ok(), "{ok}");
        }
        for refused in [
            r"C:\Users\me\AppData\Local\Programs\Ollama\ollama app.exe",
            r"C:\Users\me\AppData\Local\Programs\Ollama\ollama.exe.bak",
            r"C:\Windows\System32\cmd.exe",
            r"C:\Temp\ollama",
            r"C:\Temp\not-ollama.exe",
            "",
        ] {
            let err = ensure_ollama_exe(Path::new(refused)).unwrap_err();
            let host_err = err
                .get_ref()
                .and_then(|e| e.downcast_ref::<HostError>())
                .unwrap_or_else(|| panic!("{refused}: {err}"));
            assert!(matches!(host_err, HostError::SpawnFailed(_)), "{refused}");
        }
    }

    #[test]
    fn spawner_refuses_other_programs_without_starting_anything() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("logs").join("ollama-serve.log");
        for exe in [
            dir.path().join("ollama app.exe"),
            dir.path().join("OllamaSetup.exe"),
            PathBuf::from(r"C:\Windows\System32\notepad.exe"),
        ] {
            let Err(err) = ProcessWrapSpawner::new().spawn(&exe, &[], &log) else {
                panic!("{} was accepted", exe.display());
            };
            assert!(
                err.get_ref()
                    .and_then(|e| e.downcast_ref::<HostError>())
                    .is_some_and(|e| matches!(e, HostError::SpawnFailed(_))),
                "{err}"
            );
            // Refused before anything happened: not even the log was touched.
            assert!(!log.exists());
            assert!(!log.parent().unwrap().exists());
        }
    }

    #[test]
    fn the_command_is_exactly_exe_serve() {
        let env = vec![
            ("OLLAMA_HOST".to_owned(), "127.0.0.1:11434".to_owned()),
            ("OLLAMA_NO_CLOUD".to_owned(), "1".to_owned()),
        ];
        let exe = Path::new(r"C:\Ollama\ollama.exe");
        let command = serve_command(exe, &env, Stdio::null(), Stdio::null());
        let std_command = command.command();
        assert_eq!(std_command.get_program(), exe.as_os_str());
        let args: Vec<_> = std_command.get_args().collect();
        assert_eq!(args, vec![SERVE_ARG]);
        let envs: Vec<_> = std_command
            .get_envs()
            .map(|(k, v)| (k.to_owned(), v.map(ToOwned::to_owned)))
            .collect();
        assert_eq!(envs.iter().filter(|(_, v)| v.is_some()).count(), 2);
        assert!(envs.contains(&("OLLAMA_HOST".into(), Some("127.0.0.1:11434".into()))));
        // The KV-cache opt-in is never inherited from the user's environment.
        for key in OPT_IN_ONLY {
            assert!(envs.contains(&(key.into(), None)), "{key} is removed");
        }
        #[cfg(windows)]
        {
            use process_wrap::std::{CreationFlags, JobObject, KillOnDrop};
            assert!(command.has_wrap::<CreationFlags>());
            assert!(command.has_wrap::<JobObject>());
            assert!(command.has_wrap::<KillOnDrop>());
            assert_eq!(
                command.get_wrap::<CreationFlags>().map(|f| f.0),
                Some(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
            );
        }
    }

    #[test]
    fn log_rotation_keeps_exactly_two_files() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("ollama-serve.log");
        assert_eq!(previous_log(&log), dir.path().join("ollama-serve.1.log"));
        // No log yet: nothing to rotate.
        rotate_log(&log).unwrap();
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
        for generation in 1..=4 {
            fs::write(&log, format!("generation {generation}")).unwrap();
            rotate_log(&log).unwrap();
            fs::write(&log, format!("generation {}", generation + 1)).unwrap();
            let mut names: Vec<_> = fs::read_dir(dir.path())
                .unwrap()
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            assert_eq!(names, vec!["ollama-serve.1.log", "ollama-serve.log"]);
            assert_eq!(
                fs::read_to_string(dir.path().join("ollama-serve.1.log")).unwrap(),
                format!("generation {generation}")
            );
        }
    }

    #[test]
    fn opt_in_variables_pass_when_the_spawn_sets_them() {
        let env = vec![
            ("OLLAMA_HOST".to_owned(), "127.0.0.1:11434".to_owned()),
            ("OLLAMA_KV_CACHE_TYPE".to_owned(), "q8_0".to_owned()),
        ];
        let command = serve_command(
            Path::new(r"C:\Ollama\ollama.exe"),
            &env,
            Stdio::null(),
            Stdio::null(),
        );
        let envs: Vec<_> = command
            .command()
            .get_envs()
            .map(|(k, v)| (k.to_owned(), v.map(ToOwned::to_owned)))
            .collect();
        assert!(envs.contains(&("OLLAMA_KV_CACHE_TYPE".into(), Some("q8_0".into()))));
        assert!(envs.contains(&("OLLAMA_FLASH_ATTENTION".into(), None)));
    }

    /// A previous log held open without FILE_SHARE_DELETE (a log viewer) blocks the rotation; the new server then
    /// appends to the current log, and neither file is lost.
    #[cfg(windows)]
    #[test]
    fn a_locked_previous_log_falls_back_to_appending() {
        use std::io::Write;
        use std::os::windows::fs::OpenOptionsExt;

        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("ollama-serve.log");
        let previous = previous_log(&log);
        fs::write(&log, "current\n").unwrap();
        fs::write(&previous, "older\n").unwrap();
        let viewer = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&previous)
            .unwrap();
        assert!(rotate_log(&log).is_err());
        let (stdout, stderr) = open_log(&log);
        drop((stdout, stderr));
        // open_log kept the current log (no truncation); the new server's output goes after it.
        let mut appended = OpenOptions::new().append(true).open(&log).unwrap();
        writeln!(appended, "new server").unwrap();
        drop(appended);
        drop(viewer);
        assert_eq!(fs::read_to_string(&log).unwrap(), "current\nnew server\n");
        assert_eq!(fs::read_to_string(&previous).unwrap(), "older\n");
    }

    #[test]
    fn rotation_creates_the_log_folder() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("a").join("b").join("ollama-serve.log");
        rotate_log(&log).unwrap();
        assert!(log.parent().unwrap().is_dir());
    }

    /// The real wrapper stack around a harmless, local, long-running program (ping to loopback): the job handle is
    /// reached through the `inner()` downcast, the KillSwitch terminates the live job without touching the child, the
    /// child reports the exit only once the job is empty, and its box is then dropped on the reaper thread.
    #[cfg(windows)]
    #[test]
    fn job_handle_is_reached_by_inner_downcast_and_fire_kills_the_job() {
        use std::time::{Duration, Instant};

        use crate::KillSwitch;

        let system_root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        let ping = PathBuf::from(system_root).join("System32").join("PING.EXE");
        let mut command = CommandWrap::with_new(&ping, |c| {
            c.args(["-n", "60", "127.0.0.1"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
        });
        wrap_for_job(&mut command);
        let (mut child, target) = spawn_in_job(&mut command).unwrap();
        assert!(matches!(target, KillTarget::Job(_)));
        assert_eq!(child.try_wait().unwrap(), None, "ping is still running");

        let kill = KillSwitch::new();
        kill.arm(target);
        assert!(kill.fire(), "fire terminated the live job");
        let deadline = Instant::now() + Duration::from_secs(20);
        let code = loop {
            if let Some(code) = child.try_wait().unwrap() {
                break code;
            }
            assert!(
                Instant::now() < deadline,
                "the job did not empty after fire()"
            );
            std::thread::sleep(Duration::from_millis(20));
        };
        assert_eq!(code, 1, "TerminateJobObject exit code");
        drop(child);
    }
}
