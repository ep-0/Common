//! One copy of the app at a time, for each data folder: two would edit the same notes.
//!
//! The first copy holds a named mutex, which Windows lets go when the process ends however it ends, so a crash never
//! keeps the next start out. It also listens on a named pipe. A second copy sends it the file it was asked to open, if
//! any, and ends; the first one comes to the front. While the first is closing it says so, and the second waits for it
//! to be gone and takes its place.

use std::fs::{File, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::os::windows::fs::OpenOptionsExt as _;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, ERROR_PIPE_CONNECTED, GetLastError, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};

/// How long a second copy waits for a first one that is closing, or does not answer.
pub const PATIENCE: Duration = Duration::from_secs(20);
/// Between two tries.
const PAUSE: Duration = Duration::from_millis(100);
/// Windows' own limit for a path, in UTF-8.
const LONGEST: usize = 32_767 * 3;

/// Answers of the first copy.
const COMING: u8 = 1;
const CLOSING: u8 = 2;

/// What a second copy asks for: to be shown, with this file if there is one.
pub type Asked = Option<PathBuf>;

pub enum Claim {
    /// This is the only copy. Keep it until the process ends.
    First(Instance),
    /// Another copy came to the front.
    HandedOver,
    /// Another copy has the notes open and does not answer.
    NoAnswer,
}

pub struct Instance {
    _mutex: Option<OwnedHandle>,
    pipe: String,
    state: Arc<State>,
    asked: Option<UnboundedReceiver<Asked>>,
}

#[derive(Default)]
struct State {
    closing: AtomicBool,
    over: AtomicBool,
}

/// Tells the first copy that its window is closing.
#[derive(Clone)]
pub struct Closing(Arc<State>);

impl Closing {
    pub fn now(&self) {
        self.0.closing.store(true, Ordering::Release);
    }
}

impl Instance {
    /// What other copies ask for, in order. Once.
    pub fn asked(&mut self) -> Option<UnboundedReceiver<Asked>> {
        self.asked.take()
    }

    pub fn closing(&self) -> Closing {
        Closing(Arc::clone(&self.state))
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        self.state.over.store(true, Ordering::Release);
        // Wakes the thread that waits for other copies.
        drop(connect(&self.pipe));
    }
}

/// Becomes the only copy that uses the data folder `data`, or hands `open` to the one that does.
pub fn claim(data: &Path, open: &Asked, patience: Duration) -> Claim {
    let name = name_for(data);
    let pipe = format!(r"\\.\pipe\{name}");
    let until = Instant::now() + patience;
    loop {
        match take(&name) {
            Ok(mutex) => return Claim::First(serve(mutex, pipe)),
            Err(Taken) => {}
        }
        match ask(&pipe, open) {
            Ok(COMING) => return Claim::HandedOver,
            Ok(_) => {}
            Err(e) => tracing::debug!(%e, "the other copy does not answer yet"),
        }
        if Instant::now() >= until {
            return Claim::NoAnswer;
        }
        std::thread::sleep(PAUSE);
    }
}

/// The same for the same folder however it is written, and different for another folder. The name is short and says
/// nothing about the folder.
fn name_for(data: &Path) -> String {
    let path = std::path::absolute(data).unwrap_or_else(|_| data.to_path_buf());
    let path = path.to_string_lossy().replace('/', r"\").to_lowercase();
    let hash = path.trim_end_matches('\\').bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{}-{hash:016x}", cb_types::APP_NAME)
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

struct Taken;

/// Takes the mutex. `Ok(None)` if Windows cannot make one: better two copies than none.
#[allow(unsafe_code)]
fn take(name: &str) -> Result<Option<OwnedHandle>, Taken> {
    let name = wide(&format!(r"Local\{name}"));
    // SAFETY: the name is NUL-terminated and outlives the call; a handle that is not null is owned from here on.
    let (handle, error) = unsafe {
        let handle = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        let error = GetLastError();
        ((!handle.is_null()).then(|| OwnedHandle::from_raw_handle(handle)), error)
    };
    match (handle, error) {
        (_, ERROR_ALREADY_EXISTS) | (None, ERROR_ACCESS_DENIED) => Err(Taken),
        (Some(handle), _) => Ok(Some(handle)),
        (None, error) => {
            tracing::warn!(error, "cannot tell whether another copy is open");
            Ok(None)
        }
    }
}

fn connect(pipe: &str) -> io::Result<File> {
    OpenOptions::new().read(true).write(true).security_qos_flags(SECURITY_IDENTIFICATION).open(pipe)
}

/// Asks the copy that listens on `pipe` to show itself and open the file.
#[allow(unsafe_code)]
fn ask(pipe: &str, open: &Asked) -> io::Result<u8> {
    let mut pipe = connect(pipe)?;
    // This copy was just started by the person, so Windows lets it pass the foreground on.
    // SAFETY: no pointers.
    unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    let path = open.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    pipe.write_all(&u32::try_from(path.len()).map_err(io::Error::other)?.to_le_bytes())?;
    pipe.write_all(path.as_bytes())?;
    let mut answer = [0];
    pipe.read_exact(&mut answer)?;
    Ok(answer[0])
}

fn serve(mutex: Option<OwnedHandle>, pipe: String) -> Instance {
    let state = Arc::new(State::default());
    let (tx, asked) = unbounded();
    match open_pipe(&pipe) {
        Ok(listening) => {
            let state = Arc::clone(&state);
            let thread = std::thread::Builder::new().name("other-copies".into());
            if let Err(e) = thread.spawn(move || listen(&listening, &state, &tx)) {
                tracing::warn!(%e, "cannot listen for other copies");
            }
        }
        Err(e) => tracing::warn!(%e, "cannot listen for other copies"),
    }
    Instance { _mutex: mutex, pipe, state, asked: Some(asked) }
}

#[allow(unsafe_code)]
fn open_pipe(pipe: &str) -> io::Result<File> {
    let name = wide(pipe);
    // SAFETY: the name is NUL-terminated and outlives the call; a valid handle is owned by the returned file.
    unsafe {
        let handle = CreateNamedPipeW(
            name.as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            1024,
            1024,
            0,
            std::ptr::null(),
        );
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        Ok(File::from_raw_handle(handle))
    }
}

/// Serves one copy after the other until the instance is dropped.
#[allow(unsafe_code)]
fn listen(mut pipe: &File, state: &State, tx: &UnboundedSender<Asked>) {
    let handle = pipe.as_raw_handle();
    loop {
        // SAFETY: the handle is open as long as `pipe`; without an OVERLAPPED the call waits.
        let connected = unsafe { ConnectNamedPipe(handle, std::ptr::null_mut()) != 0 }
            || io::Error::last_os_error().raw_os_error() == i32::try_from(ERROR_PIPE_CONNECTED).ok();
        if state.over.load(Ordering::Acquire) {
            return;
        }
        if connected {
            if let Err(e) = answer(&mut pipe, state, tx) {
                tracing::debug!(%e, "another copy went away");
            }
        } else {
            std::thread::sleep(PAUSE);
        }
        // SAFETY: as above.
        unsafe { DisconnectNamedPipe(handle) };
    }
}

fn answer(pipe: &mut &File, state: &State, tx: &UnboundedSender<Asked>) -> io::Result<()> {
    let mut length = [0; 4];
    pipe.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length) as usize;
    if length > LONGEST {
        return Err(io::Error::other("not a path"));
    }
    let mut path = vec![0; length];
    pipe.read_exact(&mut path)?;
    let path = String::from_utf8(path).map_err(io::Error::other)?;
    let closing = state.closing.load(Ordering::Acquire);
    if !closing {
        let _ = tx.unbounded_send((!path.is_empty()).then(|| PathBuf::from(path)));
    }
    pipe.write_all(&[if closing { CLOSING } else { COMING }])?;
    // Waits until the answer is read: disconnecting throws away what is not.
    pipe.sync_all()
}

/// The file on the command line, if any.
pub fn file_to_open() -> Asked {
    let first = std::env::args_os().nth(1)?;
    if first.to_string_lossy().starts_with("--") {
        return None;
    }
    std::path::absolute(first).ok()
}

#[cfg(test)]
mod tests {
    use futures::StreamExt as _;
    use futures::executor::block_on;

    use super::*;

    const SOON: Duration = Duration::from_millis(300);

    fn first(data: &Path) -> Instance {
        match claim(data, &None, SOON) {
            Claim::First(i) => i,
            Claim::HandedOver => panic!("handed over"),
            Claim::NoAnswer => panic!("no answer"),
        }
    }

    #[test]
    fn a_second_copy_hands_its_file_to_the_first_and_ends() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut one = first(dir.path());
        let mut asked = one.asked().expect("once");
        // The same folder, written differently.
        let spelled = PathBuf::from(format!("{}/", dir.path().to_string_lossy().to_uppercase()));
        let essay = PathBuf::from(r"C:\Essays\On ästhetik.md");
        assert!(matches!(claim(&spelled, &None, SOON), Claim::HandedOver));
        assert!(matches!(claim(dir.path(), &Some(essay.clone()), SOON), Claim::HandedOver));
        assert_eq!(block_on(asked.next()), Some(None));
        assert_eq!(block_on(asked.next()), Some(Some(essay)));

        // Another data folder is another app.
        let other = tempfile::tempdir().expect("tempdir");
        drop(first(other.path()));
    }

    #[test]
    fn a_copy_that_is_gone_or_going_does_not_block_the_next() {
        let dir = tempfile::tempdir().expect("tempdir");
        drop(first(dir.path()));
        let mut one = first(dir.path());
        let mut asked = one.asked().expect("once");
        one.closing().now();
        assert!(matches!(claim(dir.path(), &None, SOON), Claim::NoAnswer), "it waits for the first to be gone");
        assert!(asked.try_recv().is_err(), "a window that is closing is not shown again");
        let data = dir.path().to_path_buf();
        let waiting = std::thread::spawn(move || matches!(claim(&data, &None, PATIENCE), Claim::First(_)));
        std::thread::sleep(SOON);
        drop(one);
        assert!(waiting.join().expect("thread"), "and takes its place");
    }

    /// Nothing of a killed process stays behind: this one is ended the hard way while it holds the mutex.
    #[test]
    fn a_killed_copy_does_not_block_the_next() {
        let dir = tempfile::tempdir().expect("tempdir");
        if let Some(data) = std::env::var_os("COMMON_TEST_HOLD") {
            let _held = first(Path::new(&data));
            println!("holding");
            std::thread::sleep(Duration::from_secs(60));
            return;
        }
        let mut child = std::process::Command::new(std::env::current_exe().expect("exe"))
            .args(["--exact", "instance::tests::a_killed_copy_does_not_block_the_next", "--nocapture"])
            .env("COMMON_TEST_HOLD", dir.path())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("spawn");
        let mut out = io::BufReader::new(child.stdout.take().expect("stdout"));
        let mut line = String::new();
        while !line.contains("holding") {
            line.clear();
            assert!(io::BufRead::read_line(&mut out, &mut line).expect("read") > 0, "it never held anything");
        }
        assert!(matches!(claim(dir.path(), &None, SOON), Claim::HandedOver));
        child.kill().expect("kill");
        child.wait().expect("wait");
        drop(first(dir.path()));
    }
}
