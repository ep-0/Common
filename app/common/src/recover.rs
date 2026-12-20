//! Going back to a backup before the window opens (§9.6): the one asked for in Settings, or the newest good one when
//! the notes cannot be opened. And starting the app again by itself, which a restore needs.

use std::path::Path;
use std::time::Duration;

use cb_core::{AtStart, CoreConfig, CoreHandle, StartError};
use cb_settings::AppDirs;
use cb_types::{APP_NAME, Timestamp, moment};

use crate::{CANNOT_START, ask_box, fatal_box, warning_box};

/// Told to a copy of the app that was started by another one: wait until that process is gone.
const AFTER: &str = "--after";
/// The longest wait for it. Its window is gone by then, and only a hang could take longer.
const WAIT_FOR_OTHER: Duration = Duration::from_secs(30);

/// Restores the backup asked for in Settings. Returns whether one was restored.
pub fn as_asked(dirs: &AppDirs, library: &Path) -> bool {
    match cb_core::restore_if_asked(dirs, library) {
        AtStart::Nothing => false,
        AtStart::Done(done) => {
            tracing::info!(?done, "a backup was restored");
            true
        }
        AtStart::Failed(reason) => {
            tracing::error!(%reason, "the backup could not be restored");
            warning_box(
                APP_NAME,
                &format!("The backup could not be restored. Your notes are as they were.\n\nWhat went wrong: {reason}"),
            );
            false
        }
    }
}

/// Starts the core. When the notes cannot be opened, offers the newest good backup and starts again; without one, or
/// when the person says no, the program ends here. Also returns whether a backup was restored.
pub fn start(dirs: &AppDirs, library: &Path, config: impl Fn() -> CoreConfig) -> (CoreHandle, bool) {
    let error = match cb_core::start_considerate(config()) {
        Ok(core) => return (core, false),
        Err(StartError::Essays { folder, error }) => return (without_their_folder(dirs, &folder, &error, config()), false),
        Err(e) => e,
    };
    tracing::error!(%error, "core start failed");
    let StartError::Database { error } = error else { give_up(&error.to_string()) };
    if matches!(error, cb_core::StoreError::NewerSchema { .. }) {
        give_up(&format!(
            "Your notes were last opened by a newer version of {APP_NAME}. Install that version again to open them. \
             Nothing is lost.\n\nYour notes are in this folder:\n{}",
            dirs.data.display()
        ));
    }
    let Some(backup) = cb_core::newest_good_backup(dirs) else {
        give_up(&format!(
            "{APP_NAME} can't open your notes, and there is no backup to go back to. Don't delete this folder. It \
             holds your notes:\n{}\n\nWhat went wrong: {error}",
            dirs.data.display()
        ));
    };
    let when = moment(backup.taken_at, Timestamp::now());
    let yes = ask_box(
        CANNOT_START,
        &format!(
            "{APP_NAME} can't open your notes. Go back to the backup from {when}?\n\nNotes you have written since then \
             are added to it, and the file that can't be opened is kept. If you choose No, {APP_NAME} closes and \
             nothing changes.\n\nWhat went wrong: {error}"
        ),
    );
    if !yes {
        std::process::exit(1);
    }
    if let Err(reason) = cb_core::restore_backup(dirs, library, &backup.id) {
        give_up(&format!(
            "The backup could not be restored, and nothing was changed. Your notes and the backups are in this \
             folder:\n{}\n\nWhat went wrong: {reason}",
            dirs.data.display()
        ));
    }
    match cb_core::start_considerate(config()) {
        Ok(core) => (core, true),
        Err(e) => give_up(&e.to_string()),
    }
}

/// The folder the person keeps essays in can't be opened: offers the standard one, or the program ends here.
fn without_their_folder(dirs: &AppDirs, folder: &Path, error: &str, mut config: CoreConfig) -> CoreHandle {
    tracing::error!(%error, folder = %folder.display(), "the folder for essays could not be opened");
    let yes = ask_box(
        CANNOT_START,
        &format!(
            "The folder with your essays can't be opened:\n{}\n\nIf it is on another drive, choose No, connect the drive \
             and open {APP_NAME} again.\n\nOpen {APP_NAME} without it, and keep new essays in this folder?\n{}\n\nWhat \
             went wrong: {error}",
            folder.display(),
            dirs.default_library.display()
        ),
    );
    if !yes {
        std::process::exit(1);
    }
    config.settings = cb_core::with_standard_folder(&config.settings, dirs);
    if let Err(e) = cb_settings::SettingsStore::new(dirs).save(&config.settings) {
        give_up(&format!("The folder for essays could not be changed.\n\nWhat went wrong: {e}"));
    }
    match cb_core::start_considerate(config) {
        Ok(core) => core,
        Err(e) => give_up(&e.to_string()),
    }
}

fn give_up(text: &str) -> ! {
    tracing::error!(text, "giving up");
    fatal_box(CANNOT_START, text);
    std::process::exit(1);
}

/// Starts this program again; the new one waits until this one is gone.
pub fn start_again() {
    let started = std::env::current_exe()
        .and_then(|exe| std::process::Command::new(exe).args([AFTER, &std::process::id().to_string()]).spawn());
    if let Err(e) = started {
        tracing::error!(%e, "could not start the app again");
    }
}

/// The other half of [`start_again`].
pub fn wait_for_the_other() {
    let mut args = std::env::args().skip_while(|a| a != AFTER).skip(1);
    if let Some(pid) = args.next().and_then(|pid| pid.parse().ok()) {
        wait_for(pid, WAIT_FOR_OTHER);
    }
}

#[allow(unsafe_code)]
fn wait_for(pid: u32, longest: Duration) {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
    // SAFETY: plain calls; a process that is gone gives a null handle, and a handle is closed once.
    unsafe {
        let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if !process.is_null() {
            WaitForSingleObject(process, u32::try_from(longest.as_millis()).unwrap_or(u32::MAX));
            CloseHandle(process);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_for_a_process_and_not_for_one_that_is_gone() {
        let mut child = std::process::Command::new("cmd").args(["/c", "ping -n 2 127.0.0.1 >nul"]).spawn().expect("cmd");
        let started = std::time::Instant::now();
        wait_for(child.id(), Duration::from_secs(20));
        assert!(child.try_wait().expect("state").is_some(), "it has ended");
        assert!(started.elapsed() > Duration::from_millis(300));
        let started = std::time::Instant::now();
        wait_for(child.id(), Duration::from_secs(20));
        assert!(started.elapsed() < Duration::from_secs(1));
    }
}
