//! Native video playback engine for lecture tabs.
//!
//! On Windows, uses WinRT `Windows.Media.Playback.MediaPlayer` in frame-server mode (`IsVideoFrameServerEnabled = true`)
//! backed by a Direct3D 11 BGRA8 surface and staging texture on a dedicated worker thread. Windows handles hardware
//! decoding, audio output, A/V synchronization, and pitch-preserved playback speed natively without external codecs or
//! bundled binaries. On non-Windows targets (and in headless tests), a quiet stub keeps all UI and state-machine tests
//! compiling and running.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};

/// Maximum frame dimensions read back to the UI surface (preserves aspect ratio).
const MAX_FRAME_WIDTH: u32 = 1920;
const MAX_FRAME_HEIGHT: u32 = 1080;

/// Raw BGRA8 video frame ready for GPUI `RenderImage`.
pub struct VideoFrame {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

/// High-level transport state reported by the native playback engine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EngineState {
    #[default]
    Opening,
    Playing,
    Paused,
    Ended,
    Failed,
}

/// Snapshot of playback telemetry shared between the worker thread and the UI thread.
#[derive(Clone, Debug)]
pub struct PlayerSnapshot {
    pub state: EngineState,
    pub position_secs: f64,
    pub duration_secs: f64,
    pub width: u32,
    pub height: u32,
    pub rate: f64,
    pub volume: f64,
    pub muted: bool,
    pub error: Option<String>,
}

impl Default for PlayerSnapshot {
    fn default() -> Self {
        Self {
            state: EngineState::Opening,
            position_secs: 0.0,
            duration_secs: 0.0,
            width: 0,
            height: 0,
            rate: 1.0,
            volume: 1.0,
            muted: false,
            error: None,
        }
    }
}

/// Control commands sent from the UI thread to the dedicated player thread.
#[derive(Clone, Copy, Debug)]
pub enum PlayerCommand {
    Play,
    Pause,
    Seek(f64),
    SetRate(f64),
    SetVolume(f64),
    SetMuted(bool),
    /// Sent by the player itself: there is a new picture.
    Frame,
    Close,
}

struct SharedState {
    snapshot: Mutex<PlayerSnapshot>,
    latest_frame: Mutex<Option<VideoFrame>>,
    frame_seq: AtomicU64,
    /// Whether anybody sees the pictures. Without that they are not fetched; the sound goes on.
    seen: AtomicBool,
    /// How many jumps were asked for. Until the player has made them all, it does not say where it is: the next skip
    /// would begin at the old place.
    jumps: AtomicU64,
}

/// Handle to a running video player worker. Dropping it closes the native player cleanly.
pub struct VideoPlayer {
    tx: Sender<PlayerCommand>,
    shared: Arc<SharedState>,
}

impl VideoPlayer {
    /// Opens `path`, seeks to `start_pos_secs` once loaded, and sets the initial playback `rate`.
    /// Starts paused so the user can begin watching when ready.
    pub fn open(path: PathBuf, start_pos_secs: f64, initial_rate: f64) -> Self {
        let (tx, rx) = mpsc::channel();
        let rate = initial_rate.clamp(0.5, 2.5);
        let shared = Arc::new(SharedState {
            snapshot: Mutex::new(PlayerSnapshot {
                position_secs: start_pos_secs.max(0.0),
                rate,
                ..PlayerSnapshot::default()
            }),
            latest_frame: Mutex::new(None),
            frame_seq: AtomicU64::new(0),
            seen: AtomicBool::new(true),
            jumps: AtomicU64::new(0),
        });
        let worker_shared = Arc::clone(&shared);
        let frames = tx.clone();
        let _ = std::thread::Builder::new()
            .name("video-player".to_owned())
            .spawn(move || backend::run(path, start_pos_secs.max(0.0), rate, frames, rx, worker_shared));
        Self { tx, shared }
    }

    pub fn play(&self) {
        let _ = self.tx.send(PlayerCommand::Play);
    }

    pub fn pause(&self) {
        let _ = self.tx.send(PlayerCommand::Pause);
    }

    pub fn seek(&self, secs: f64) {
        let secs = secs.max(0.0);
        {
            // Told at once, and also by a player whose file could not be opened: its place is remembered.
            let mut snapshot = self.shared.snapshot.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            snapshot.position_secs = secs;
            self.shared.jumps.fetch_add(1, Ordering::AcqRel);
        }
        let _ = self.tx.send(PlayerCommand::Seek(secs));
    }

    /// Tells whether the page is in sight.
    pub fn set_seen(&self, seen: bool) {
        self.shared.seen.store(seen, Ordering::Release);
    }

    pub fn set_rate(&self, rate: f64) {
        let _ = self.tx.send(PlayerCommand::SetRate(rate.clamp(0.5, 2.5)));
    }

    pub fn set_volume(&self, volume: f64) {
        let _ = self.tx.send(PlayerCommand::SetVolume(volume.clamp(0.0, 1.0)));
    }

    pub fn set_muted(&self, muted: bool) {
        let _ = self.tx.send(PlayerCommand::SetMuted(muted));
    }

    pub fn snapshot(&self) -> PlayerSnapshot {
        self.shared
            .snapshot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Takes the latest decoded BGRA frame if its sequence number is newer than `last_seq`.
    pub fn take_frame_if_newer(&self, last_seq: &mut u64) -> Option<VideoFrame> {
        let seq = self.shared.frame_seq.load(Ordering::Acquire);
        if seq == *last_seq {
            return None;
        }
        let frame = self
            .shared
            .latest_frame
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()?;
        *last_seq = seq;
        Some(frame)
    }
}

impl Drop for VideoPlayer {
    fn drop(&mut self) {
        let _ = self.tx.send(PlayerCommand::Close);
    }
}

/// Scales natural video dimensions down to fit within `MAX_FRAME_WIDTH x MAX_FRAME_HEIGHT` while keeping aspect ratio.
pub fn scaled_dimensions(width: u32, height: u32) -> (u32, u32) {
    if width == 0 || height == 0 {
        return (0, 0);
    }
    if width <= MAX_FRAME_WIDTH && height <= MAX_FRAME_HEIGHT {
        return (width, height);
    }
    let scale_w = f64::from(MAX_FRAME_WIDTH) / f64::from(width);
    let scale_h = f64::from(MAX_FRAME_HEIGHT) / f64::from(height);
    let scale = scale_w.min(scale_h);
    let w = ((f64::from(width) * scale).round() as u32).max(2);
    let h = ((f64::from(height) * scale).round() as u32).max(2);
    (w, h)
}

/// The path without the `\\?\` that Rust puts in front of some: other parts of Windows do not know it.
pub fn plain_path(path: &Path) -> String {
    let raw = path.to_string_lossy();
    raw.strip_prefix(r"\\?\UNC\")
        .map(|rest| format!(r"\\{rest}"))
        .or_else(|| raw.strip_prefix(r"\\?\").map(str::to_owned))
        .unwrap_or_else(|| raw.into_owned())
}

/// Converts a local filesystem path (including Windows drive letters, verbatim `\\?\` prefixes, and UNC shares)
/// into a percent-encoded `file://` URI suitable for `Windows.Foundation.Uri`.
pub fn path_to_file_uri(path: &Path) -> String {
    let normalized = plain_path(path).replace('\\', "/");
    let (prefix, rest) = if let Some(unc) = normalized.strip_prefix("//") {
        ("file://", unc)
    } else if normalized.starts_with('/') {
        ("file://", normalized.as_str())
    } else {
        ("file:///", normalized.as_str())
    };

    let mut out = String::with_capacity(prefix.len() + rest.len() + 16);
    out.push_str(prefix);
    for (idx, b) in rest.bytes().enumerate() {
        let keep = b.is_ascii_alphanumeric()
            || matches!(b, b'/' | b'-' | b'_' | b'.' | b'~')
            // Preserve the drive letter colon (e.g. `C:`) in Windows paths.
            || (b == b':' && idx == 1 && rest.as_bytes().first().is_some_and(u8::is_ascii_alphabetic));
        if keep {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod backend {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use windows::Foundation::{TimeSpan, TypedEventHandler, Uri};
    use windows::Graphics::DirectX::Direct3D11::IDirect3DSurface;
    use windows::Media::Core::MediaSource;
    use windows::Media::Playback::{MediaPlaybackState, MediaPlayer, MediaPlayerError, MediaPlayerFailedEventArgs};
    use windows::Storage::StorageFile;
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::Graphics::Direct3D::{
        D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0,
    };
    use windows::Win32::Graphics::Direct3D11::{
        D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_CPU_ACCESS_READ,
        D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
        D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING,
        D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
    };
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
    use windows::Win32::Graphics::Dxgi::IDXGISurface;
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
    use windows::Win32::System::Power::{ES_CONTINUOUS, ES_DISPLAY_REQUIRED, SetThreadExecutionState};
    use windows::Win32::System::WinRT::Direct3D11::CreateDirect3D11SurfaceFromDXGISurface;
    use windows::core::{HSTRING, Interface as _, Ref};

    use super::{
        EngineState, PlayerCommand, SharedState, VideoFrame, path_to_file_uri, plain_path, scaled_dimensions,
    };

    const TICKS_PER_SEC: f64 = 10_000_000.0;
    const ACTIVE_POLL: Duration = Duration::from_millis(16);
    const IDLE_POLL: Duration = Duration::from_millis(80);
    /// How long a jump may take. Windows tells the old place until it has arrived.
    const JUMP: Duration = Duration::from_millis(700);

    struct FrameTarget {
        width: u32,
        height: u32,
        gpu_tex: ID3D11Texture2D,
        staging_tex: ID3D11Texture2D,
        surface: IDirect3DSurface,
        /// The picture that was given to the page last.
        shown: Vec<u8>,
    }

    /// Keeps the screen on while a video plays: Windows does not see that somebody watches. It holds for this thread and
    /// ends with it.
    struct ScreenOn(bool);

    impl ScreenOn {
        fn keep(&mut self, on: bool) {
            if self.0 != on {
                self.0 = on;
                let state = if on { ES_CONTINUOUS | ES_DISPLAY_REQUIRED } else { ES_CONTINUOUS };
                // SAFETY: Takes flags only and changes nothing but this thread's own request.
                unsafe { SetThreadExecutionState(state) };
            }
        }
    }

    pub(super) fn run(
        path: PathBuf,
        start_pos_secs: f64,
        initial_rate: f64,
        frames: Sender<PlayerCommand>,
        rx: Receiver<PlayerCommand>,
        shared: Arc<SharedState>,
    ) {
        // SAFETY: Called once on this dedicated worker thread; matched by `CoUninitialize` below after all COM
        // interfaces created in `drive` have been dropped.
        let com_ready = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if let Err(err) = drive(&path, start_pos_secs, initial_rate, frames, &rx, &shared) {
            let mut snap = shared
                .snapshot
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            snap.state = EngineState::Failed;
            snap.error = Some(err);
        }
        if com_ready.is_ok() {
            // SAFETY: Matches `CoInitializeEx` on this same thread after all COM/WinRT objects are dropped.
            unsafe { CoUninitialize() };
        }
    }

    fn create_d3d_device() -> Result<(ID3D11Device, ID3D11DeviceContext), String> {
        let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
        let levels = [D3D_FEATURE_LEVEL_11_0];
        for driver in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
            let mut device: Option<ID3D11Device> = None;
            let mut context: Option<ID3D11DeviceContext> = None;
            // SAFETY: Output pointers are valid stack locals; D3D11CreateDevice initializes them on success.
            let hr = unsafe {
                D3D11CreateDevice(
                    None,
                    driver,
                    HMODULE::default(),
                    flags,
                    Some(&levels),
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    Some(&mut context),
                )
            };
            if hr.is_ok()
                && let (Some(d), Some(c)) = (device, context)
            {
                return Ok((d, c));
            }
        }
        Err("Windows could not start a Direct3D 11 video surface.".to_owned())
    }

    fn create_frame_target(device: &ID3D11Device, width: u32, height: u32) -> Result<FrameTarget, String> {
        let gpu_desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let mut gpu_tex: Option<ID3D11Texture2D> = None;
        // SAFETY: Valid descriptor and output pointer on the thread's D3D11 device.
        unsafe { device.CreateTexture2D(&gpu_desc, None, Some(&mut gpu_tex)) }
            .map_err(|e| format!("Could not allocate video frame texture: {}", e.message()))?;
        let gpu_tex = gpu_tex.ok_or_else(|| "Direct3D returned no video texture".to_owned())?;

        let staging_desc = D3D11_TEXTURE2D_DESC {
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            ..gpu_desc
        };
        let mut staging_tex: Option<ID3D11Texture2D> = None;
        // SAFETY: Valid descriptor and output pointer on the thread's D3D11 device.
        unsafe { device.CreateTexture2D(&staging_desc, None, Some(&mut staging_tex)) }
            .map_err(|e| format!("Could not allocate video staging texture: {}", e.message()))?;
        let staging_tex = staging_tex.ok_or_else(|| "Direct3D returned no staging texture".to_owned())?;

        let dxgi: IDXGISurface = gpu_tex
            .cast()
            .map_err(|e| format!("Could not query DXGI surface: {}", e.message()))?;
        // SAFETY: `dxgi` is a valid IDXGISurface backed by `gpu_tex`.
        let inspectable = unsafe { CreateDirect3D11SurfaceFromDXGISurface(&dxgi) }
            .map_err(|e| format!("Could not wrap video surface for WinRT: {}", e.message()))?;
        let surface: IDirect3DSurface = inspectable
            .cast()
            .map_err(|e| format!("Could not cast WinRT surface: {}", e.message()))?;

        Ok(FrameTarget {
            width,
            height,
            gpu_tex,
            staging_tex,
            surface,
            shown: Vec::new(),
        })
    }

    /// The picture of this moment, or nothing if it is the one that is shown already: Windows announces each one twice,
    /// and a slide stays the same for minutes. Every picture given to the page draws the whole window again.
    fn read_frame(
        player: &MediaPlayer,
        context: &ID3D11DeviceContext,
        target: &mut FrameTarget,
    ) -> Result<Option<VideoFrame>, String> {
        player
            .CopyFrameToVideoSurface(&target.surface)
            .map_err(|e| e.message())?;
        // SAFETY: Both textures share identical dimensions and DXGI_FORMAT_B8G8R8A8_UNORM format.
        unsafe {
            context.CopyResource(&target.staging_tex, &target.gpu_tex);
        }
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: Staging texture was created with D3D11_CPU_ACCESS_READ; unmapped unconditionally below.
        unsafe {
            context.Map(&target.staging_tex, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
        }
        .map_err(|e| e.message())?;

        let row_bytes = target.width as usize * 4;
        let row_pitch = mapped.RowPitch as usize;
        let mut changed = target.shown.is_empty();
        target.shown.resize(row_bytes * target.height as usize, 0);
        if !mapped.pData.is_null() && row_pitch >= row_bytes {
            // SAFETY: `mapped.pData` points to at least `row_pitch * target.height` readable bytes until `Unmap`.
            let src = unsafe {
                std::slice::from_raw_parts(mapped.pData.cast::<u8>(), row_pitch * target.height as usize)
            };
            for y in 0..target.height as usize {
                let s0 = y * row_pitch;
                let d0 = y * row_bytes;
                let (new, old) = (&src[s0..s0 + row_bytes], &mut target.shown[d0..d0 + row_bytes]);
                if new != old {
                    old.copy_from_slice(new);
                    changed = true;
                }
            }
        }
        // SAFETY: Matches the successful `Map` above.
        unsafe {
            context.Unmap(&target.staging_tex, 0);
        }

        Ok(changed.then(|| VideoFrame {
            width: target.width,
            height: target.height,
            bgra: target.shown.clone(),
        }))
    }

    /// The file by its path. The other way, by an address, finds no file with a letter such as ä in its name; it is
    /// there for a path that Windows does not take as one, such as a very long one.
    fn open_source(path: &Path) -> windows::core::Result<MediaSource> {
        let by_path = StorageFile::GetFileFromPathAsync(&HSTRING::from(plain_path(path)))
            .and_then(|asked| asked.join())
            .and_then(|file| MediaSource::CreateFromStorageFile(&file));
        by_path.or_else(|_| MediaSource::CreateFromUri(&Uri::CreateUri(&HSTRING::from(path_to_file_uri(path)))?))
    }

    fn drive(
        path: &PathBuf,
        start_pos_secs: f64,
        initial_rate: f64,
        frames: Sender<PlayerCommand>,
        rx: &Receiver<PlayerCommand>,
        shared: &Arc<SharedState>,
    ) -> Result<(), String> {
        if !path.exists() {
            return Err(format!("The video file could not be found: {}", path.display()));
        }

        let (device, context) = create_d3d_device()?;
        let player = MediaPlayer::new().map_err(|e| format!("Could not create Windows MediaPlayer: {}", e.message()))?;
        player
            .SetIsVideoFrameServerEnabled(true)
            .map_err(|e| format!("Could not enable video frame server: {}", e.message()))?;
        let _ = player.SetAutoPlay(false);
        // Otherwise the media keys and Windows' own media panel play and pause it behind the page's back, which then
        // shows the wrong button and does not know whether typing should pause it.
        if let Ok(manager) = player.CommandManager() {
            let _ = manager.SetIsEnabled(false);
        }

        let frame_dirty = Arc::new(AtomicBool::new(false));
        let opened = Arc::new(AtomicBool::new(false));
        let ended = Arc::new(AtomicBool::new(false));
        let failed_msg: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));

        {
            let _ = player.VideoFrameAvailable(&TypedEventHandler::new(move |_, _| {
                let _ = frames.send(PlayerCommand::Frame);
                Ok(())
            }));
        }
        {
            let opened = Arc::clone(&opened);
            let dirty = Arc::clone(&frame_dirty);
            let _ = player.MediaOpened(&TypedEventHandler::new(move |_, _| {
                opened.store(true, Ordering::Release);
                dirty.store(true, Ordering::Release);
                Ok(())
            }));
        }
        {
            let ended = Arc::clone(&ended);
            let _ = player.MediaEnded(&TypedEventHandler::new(move |_, _| {
                ended.store(true, Ordering::Release);
                Ok(())
            }));
        }
        {
            let failed_msg = Arc::clone(&failed_msg);
            let _ = player.MediaFailed(&TypedEventHandler::new(
                move |_, args: Ref<'_, MediaPlayerFailedEventArgs>| {
                    // What Windows says about it is a code or nothing at all.
                    let why = args.as_ref().and_then(|a| a.Error().ok()).unwrap_or(MediaPlayerError::Unknown);
                    let msg = match why {
                        MediaPlayerError::SourceNotSupported => {
                            "Windows cannot play this kind of file, or the file is damaged. An MP4 file usually works."
                        }
                        MediaPlayerError::DecodingError => "Windows could not read a part of this file. It may be damaged.",
                        MediaPlayerError::NetworkError => "The connection to the place where this file is kept was lost.",
                        _ => "Windows could not play this file.",
                    }
                    .to_owned();
                    let mut slot = failed_msg
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    *slot = Some(msg);
                    Ok(())
                },
            ));
        }

        let source = open_source(path).map_err(|e| format!("Could not open the video: {}", e.message()))?;
        player
            .SetSource(&source)
            .map_err(|e| format!("Could not load video: {}", e.message()))?;

        let session = player
            .PlaybackSession()
            .map_err(|e| format!("Could not access playback session: {}", e.message()))?;
        let _ = session.SetPlaybackRate(initial_rate);

        let mut target: Option<FrameTarget> = None;
        // Where to begin. Until the file is open it is only noted: Windows would forget it, and saying 0 meanwhile would
        // lose the place the person was at.
        let mut begin_at = (start_pos_secs > 0.0).then_some(start_pos_secs);
        let mut rate = initial_rate;
        let mut was_opened = false;
        let mut going_to: Option<(f64, Instant)> = None;
        let mut jumps_made = 0;
        // After a jump the new picture is looked for again and again for a while: while it stands still Windows announces
        // it only once, and sometimes before it can be had. The old one would stay.
        let mut look_until: Option<Instant> = None;
        let mut is_playing = false;
        let mut screen = ScreenOn(false);

        loop {
            look_until = look_until.filter(|until| Instant::now() < *until);
            let timeout = if is_playing || look_until.is_some() { ACTIVE_POLL } else { IDLE_POLL };
            match rx.recv_timeout(timeout) {
                Ok(cmd) => {
                    // Drain any queued commands right away so rapid seeks feel instantaneous.
                    let mut next = Some(cmd);
                    let mut closing = false;
                    while let Some(cmd) = next {
                        if let PlayerCommand::Seek(secs) = cmd {
                            jumps_made += 1;
                            going_to = Some((secs, Instant::now()));
                            look_until = Some(Instant::now() + JUMP * 2);
                        }
                        match cmd {
                            PlayerCommand::Seek(secs) if !was_opened => begin_at = Some(secs.max(0.0)),
                            PlayerCommand::SetRate(r) if !was_opened => rate = r,
                            cmd => {
                                if let PlayerCommand::SetRate(r) = cmd {
                                    rate = r;
                                }
                                if !apply_command(cmd, &player, &session, &ended, &frame_dirty, &mut is_playing) {
                                    closing = true;
                                    break;
                                }
                            }
                        }
                        next = rx.try_recv().ok();
                    }
                    if closing {
                        break;
                    }
                }
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {}
            }

            let failed = failed_msg.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
            if let Some(err) = failed {
                let _ = player.Close();
                return Err(err);
            }

            let is_opened = opened.load(Ordering::Acquire);
            if is_opened && !was_opened {
                was_opened = true;
                look_until = Some(Instant::now() + JUMP * 2);
                let _ = session.SetPlaybackRate(rate);
                if let Some(secs) = begin_at.take() {
                    going_to = Some((secs, Instant::now()));
                    let _ = session.SetPosition(TimeSpan { Duration: (secs * TICKS_PER_SEC).round() as i64 });
                    frame_dirty.store(true, Ordering::Release);
                }
            }

            let nat_w = session.NaturalVideoWidth().unwrap_or(0);
            let nat_h = session.NaturalVideoHeight().unwrap_or(0);

            let wanted = is_opened && nat_w > 0 && nat_h > 0 && shared.seen.load(Ordering::Acquire);
            if wanted && (frame_dirty.swap(false, Ordering::AcqRel) || look_until.is_some()) {
                let (tw, th) = scaled_dimensions(nat_w, nat_h);
                let needs_new = target
                    .as_ref()
                    .is_none_or(|t| t.width != tw || t.height != th);
                if needs_new {
                    target = create_frame_target(&device, tw, th).ok();
                }
                if let Some(t) = &mut target
                    && let Ok(Some(frame)) = read_frame(&player, &context, t)
                {
                    let mut slot = shared
                        .latest_frame
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    *slot = Some(frame);
                    shared.frame_seq.fetch_add(1, Ordering::Release);
                }
            }

            let duration_secs = session
                .NaturalDuration()
                .ok()
                .map(|d| (d.Duration as f64 / TICKS_PER_SEC).max(0.0))
                .unwrap_or(0.0);
            let position_secs = session
                .Position()
                .ok()
                .map(|p| (p.Duration as f64 / TICKS_PER_SEC).max(0.0))
                .unwrap_or(0.0);
            going_to = going_to.filter(|(to, since)| (position_secs - to).abs() > 0.3 && since.elapsed() < JUMP);
            let position_secs = begin_at.or(going_to.map(|(to, _)| to)).unwrap_or(position_secs);
            let volume = player.Volume().unwrap_or(1.0);
            let muted = player.IsMuted().unwrap_or(false);

            let state = if ended.load(Ordering::Acquire) {
                is_playing = false;
                EngineState::Ended
            } else if !is_opened {
                EngineState::Opening
            } else {
                match session.PlaybackState().ok() {
                    Some(MediaPlaybackState::Playing) => {
                        is_playing = true;
                        EngineState::Playing
                    }
                    Some(MediaPlaybackState::Paused) => {
                        is_playing = false;
                        EngineState::Paused
                    }
                    Some(MediaPlaybackState::Opening) | Some(MediaPlaybackState::Buffering) => {
                        EngineState::Opening
                    }
                    _ => {
                        is_playing = false;
                        EngineState::Paused
                    }
                }
            };

            screen.keep(state == EngineState::Playing && nat_w > 0);

            let mut snap = shared
                .snapshot
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            snap.state = state;
            if shared.jumps.load(Ordering::Acquire) == jumps_made {
                snap.position_secs = position_secs;
            }
            snap.duration_secs = duration_secs;
            snap.width = nat_w;
            snap.height = nat_h;
            snap.rate = rate;
            snap.volume = volume;
            snap.muted = muted;
        }

        let _ = player.Pause();
        let _ = player.Close();
        Ok(())
    }

    fn apply_command(
        cmd: PlayerCommand,
        player: &MediaPlayer,
        session: &windows::Media::Playback::MediaPlaybackSession,
        ended: &AtomicBool,
        frame_dirty: &AtomicBool,
        is_playing: &mut bool,
    ) -> bool {
        match cmd {
            PlayerCommand::Play => {
                if ended.swap(false, Ordering::AcqRel) {
                    let _ = session.SetPosition(TimeSpan { Duration: 0 });
                }
                if player.Play().is_ok() {
                    *is_playing = true;
                }
            }
            PlayerCommand::Pause => {
                let _ = player.Pause();
                *is_playing = false;
            }
            PlayerCommand::Seek(secs) => {
                ended.store(false, Ordering::Release);
                let ts = TimeSpan {
                    Duration: (secs.max(0.0) * TICKS_PER_SEC).round() as i64,
                };
                let _ = session.SetPosition(ts);
                frame_dirty.store(true, Ordering::Release);
            }
            PlayerCommand::SetRate(rate) => {
                let _ = session.SetPlaybackRate(rate.clamp(0.5, 2.5));
            }
            PlayerCommand::SetVolume(vol) => {
                let _ = player.SetVolume(vol.clamp(0.0, 1.0));
            }
            PlayerCommand::SetMuted(muted) => {
                let _ = player.SetIsMuted(muted);
            }
            PlayerCommand::Frame => frame_dirty.store(true, Ordering::Release),
            PlayerCommand::Close => return false,
        }
        true
    }
}

#[cfg(not(windows))]
mod backend {
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::mpsc::{Receiver, Sender};

    use super::{EngineState, PlayerCommand, SharedState};

    pub(super) fn run(
        path: PathBuf,
        start_pos_secs: f64,
        initial_rate: f64,
        _frames: Sender<PlayerCommand>,
        rx: Receiver<PlayerCommand>,
        shared: Arc<SharedState>,
    ) {
        {
            let mut snap = shared
                .snapshot
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            snap.state = if path.exists() {
                EngineState::Paused
            } else {
                EngineState::Failed
            };
            snap.position_secs = start_pos_secs;
            snap.rate = initial_rate;
            if !path.exists() {
                snap.error = Some(format!("The video file could not be found: {}", path.display()));
            }
        }
        while let Ok(cmd) = rx.recv() {
            let mut snap = shared
                .snapshot
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            match cmd {
                PlayerCommand::Play => snap.state = EngineState::Playing,
                PlayerCommand::Pause => snap.state = EngineState::Paused,
                PlayerCommand::Seek(secs) => snap.position_secs = secs,
                PlayerCommand::SetRate(rate) => snap.rate = rate,
                PlayerCommand::SetVolume(vol) => snap.volume = vol,
                PlayerCommand::SetMuted(muted) => snap.muted = muted,
                PlayerCommand::Frame => {}
                PlayerCommand::Close => break,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_uri_handles_windows_paths_spaces_and_special_chars() {
        assert_eq!(
            path_to_file_uri(Path::new(r"C:\Users\Alex\Lecture 01 #intro.mp4")),
            "file:///C:/Users/Alex/Lecture%2001%20%23intro.mp4"
        );
        assert_eq!(
            path_to_file_uri(Path::new(r"\\?\D:\Videos\100% Real.mkv")),
            "file:///D:/Videos/100%25%20Real.mkv"
        );
        assert_eq!(
            path_to_file_uri(Path::new(r"\\nas\lectures\hegel.mp4")),
            "file://nas/lectures/hegel.mp4"
        );
        assert_eq!(
            path_to_file_uri(Path::new(r"\\?\UNC\nas\lectures\part 2.webm")),
            "file://nas/lectures/part%202.webm"
        );
    }

    #[test]
    fn scaled_dimensions_preserve_aspect_ratio_and_cap_at_1080p() {
        assert_eq!(scaled_dimensions(1280, 720), (1280, 720));
        assert_eq!(scaled_dimensions(1920, 1080), (1920, 1080));
        assert_eq!(scaled_dimensions(3840, 2160), (1920, 1080));
        assert_eq!(scaled_dimensions(2160, 3840), (608, 1080));
        assert_eq!(scaled_dimensions(0, 720), (0, 0));
    }
}
