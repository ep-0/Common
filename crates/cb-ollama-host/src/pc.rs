//! What else the PC is doing, for work that should keep out of the way.

/// What the PC is doing besides running this app.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PcState {
    /// Not plugged in.
    pub on_battery: bool,
    /// Another program fills the screen: a game, a film or a presentation.
    pub full_screen: bool,
}

/// Asks Windows. Takes microseconds, but the second question goes to the shell, so not on a thread that must not wait.
#[must_use]
pub fn pc_state() -> PcState {
    PcState { on_battery: on_battery(), full_screen: full_screen() }
}

#[allow(unsafe_code)]
fn on_battery() -> bool {
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    // SAFETY: a plain struct of integers that the call fills.
    let mut power: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
    // SAFETY: the pointer is valid for the call.
    let known = unsafe { GetSystemPowerStatus(&raw mut power) } != 0;
    // 1 is plugged in, and 255 is unknown, as on some desktop PCs.
    known && power.ACLineStatus == 0
}

#[allow(unsafe_code)]
fn full_screen() -> bool {
    use windows_sys::Win32::UI::Shell::{
        QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    let mut state = 0;
    // SAFETY: the pointer is valid for the call.
    let asked = unsafe { SHQueryUserNotificationState(&raw mut state) };
    if asked < 0 || !matches!(state, QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE) {
        return false;
    }
    let mut owner = 0;
    // SAFETY: a null window (nothing is in front) gives 0, and the pointer is valid for the call.
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &raw mut owner) };
    // This app filling the screen is no reason to stop it.
    owner != std::process::id()
}

#[cfg(test)]
mod tests {
    #[test]
    fn windows_answers_quickly() {
        let started = std::time::Instant::now();
        let _ = super::pc_state();
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
    }
}
