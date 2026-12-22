//! Real video files through the real player of Windows. Not run by default: it needs files and a sound device.
//!
//!     $env:CB_REAL_VIDEO = "C:\some\folder"     # each video in it is opened and played for two seconds, without sound
//!     tools\scripts\cargo.ps1 "test --workspace --test real_video -- --ignored --nocapture"
//!
//! A file whose name begins with "Broken" has to be refused with a plain sentence.

#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use cb_ui_screens::video::player::{EngineState, PlayerSnapshot, VideoFrame, VideoPlayer};

const PATIENCE: Duration = Duration::from_secs(15);

fn until(player: &VideoPlayer, what: &str, ready: impl Fn(&PlayerSnapshot) -> bool) -> PlayerSnapshot {
    let begun = Instant::now();
    loop {
        let now = player.snapshot();
        if ready(&now) {
            return now;
        }
        assert!(begun.elapsed() < PATIENCE, "waited for {what}: {now:?}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn next_frame(player: &VideoPlayer, seen: &mut u64, what: &str) -> VideoFrame {
    let begun = Instant::now();
    loop {
        if let Some(frame) = player.take_frame_if_newer(seen) {
            return frame;
        }
        assert!(begun.elapsed() < PATIENCE, "waited for a picture: {what}: {:?}", player.snapshot());
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Blue, green and red of the picture at a share of its width, three quarters down.
fn colour(frame: &VideoFrame, across: f32) -> [u8; 3] {
    let (x, y) = ((frame.width as f32 * across) as usize, frame.height as usize * 3 / 4);
    let at = (y * frame.width as usize + x) * 4;
    [frame.bgra[at], frame.bgra[at + 1], frame.bgra[at + 2]]
}

fn plays(file: &Path) {
    let player = VideoPlayer::open(file.to_path_buf(), 0.0, 1.0);
    player.set_muted(true);
    let open = until(&player, "the video to open", |s| s.state != EngineState::Opening);
    assert_eq!(open.state, EngineState::Paused, "{open:?}");
    assert!(open.duration_secs > 3.0, "{open:?}");
    let mut seen = 0;
    let mut first = next_frame(&player, &mut seen, "the first one, before Play");
    // Windows may hand out a black one before it. On the black page nobody sees that, but the real one has to follow.
    // (The one of Windows itself, "oobe", begins in black.)
    let known = !file.file_name().unwrap().to_string_lossy().starts_with("oobe");
    while known && first.bgra.chunks(4).all(|p| p[..3] == [0, 0, 0]) {
        println!("  a black picture came first");
        first = next_frame(&player, &mut seen, "the first one after a black one");
    }
    assert!(first.width <= 1920 && first.height <= 1080, "{} x {}", first.width, first.height);
    assert_eq!(first.bgra.len(), (first.width * first.height * 4) as usize);
    if known {
        let (left, middle, right) = (colour(&first, 0.1), colour(&first, 0.5), colour(&first, 0.9));
        println!("  left {left:?}, middle {middle:?}, right {right:?}");
        assert!(left[0] > 180 && left[2] < 80, "blue on the left: {left:?}");
        assert!(middle[1] > 180, "green in the middle: {middle:?}");
        assert!(right[2] > 180 && right[0] < 80, "red on the right: {right:?}");
    }

    player.play();
    until(&player, "it to play", |s| s.state == EngineState::Playing && s.position_secs > 0.3);
    let _ = player.take_frame_if_newer(&mut seen);
    let (from, begun, was) = (player.snapshot().position_secs, Instant::now(), seen);
    let mut pictures = 0;
    while begun.elapsed() < Duration::from_secs(1) {
        pictures += u32::from(player.take_frame_if_newer(&mut seen).is_some());
        std::thread::sleep(Duration::from_millis(5));
    }
    let went = player.snapshot().position_secs - from;
    println!("  {} x {}, {:.1} s long; in one second it went {went:.2} s, {pictures} pictures seen, {} made", open.width, open.height, open.duration_secs, seen - was);
    assert!((0.7..1.4).contains(&went), "{went}");
    assert!(pictures >= 15, "{pictures} pictures in a second");
    assert!(seen - was <= 34, "each picture is made once: {} in a second of 30", seen - was);

    player.pause();
    until(&player, "it to pause", |s| s.state == EngineState::Paused);
    let stopped = player.snapshot().position_secs;
    std::thread::sleep(Duration::from_millis(400));
    assert!((player.snapshot().position_secs - stopped).abs() < 0.1, "it stays where it was paused");

    // A jump while it is paused shows the picture there, and it goes on from there at the chosen speed.
    while player.take_frame_if_newer(&mut seen).is_some() {}
    player.seek(2.0);
    until(&player, "the jump", |s| (s.position_secs - 2.0).abs() < 0.3);
    let _ = next_frame(&player, &mut seen, "after a jump while paused");
    player.set_rate(2.0);
    player.play();
    until(&player, "it to play again", |s| s.state == EngineState::Playing && s.position_secs > 2.1);
    let (from, begun) = (player.snapshot().position_secs, Instant::now());
    std::thread::sleep(Duration::from_millis(500));
    let speed = (player.snapshot().position_secs - from) / begun.elapsed().as_secs_f64();
    assert!((1.5..2.6).contains(&speed), "twice as fast: {speed}");

    // Three quick skips count as three.
    player.pause();
    until(&player, "it to pause again", |s| s.state == EngineState::Paused);
    player.seek(1.0);
    until(&player, "the start of the skips", |s| (s.position_secs - 1.0).abs() < 0.1);
    for _ in 0..3 {
        player.seek(player.snapshot().position_secs + 0.7);
        std::thread::sleep(Duration::from_millis(30));
    }
    std::thread::sleep(Duration::from_millis(400));
    let at = player.snapshot().position_secs;
    assert!((at - 3.1).abs() < 0.15, "three skips of 0.7 from 1.0 end at {at}");

    // To the end, and from the beginning again.
    player.play();
    player.seek(open.duration_secs - 0.4);
    until(&player, "the end", |s| s.state == EngineState::Ended);
    player.play();
    until(&player, "the beginning", |s| s.state == EngineState::Playing && s.position_secs < 1.5);
}

#[test]
#[ignore = "needs CB_REAL_VIDEO"]
fn real_videos_open_play_jump_and_end() {
    let folder = PathBuf::from(std::env::var("CB_REAL_VIDEO").expect("CB_REAL_VIDEO names a folder with videos"));
    for file in std::fs::read_dir(folder).unwrap().map(|e| e.unwrap().path()) {
        println!("{}", file.display());
        if file.file_name().unwrap().to_string_lossy().starts_with("Broken") {
            let player = VideoPlayer::open(file, 0.0, 1.0);
            let refused = until(&player, "it to be refused", |s| s.state == EngineState::Failed);
            println!("  refused: {:?}", refused.error);
            assert!(refused.error.is_some_and(|e| !e.trim().is_empty()));
        } else {
            plays(&file);
        }
    }
}

/// The place and the speed it is opened with hold, though both are set before Windows has read the file.
#[test]
#[ignore = "needs CB_REAL_VIDEO"]
fn a_video_opens_where_it_was_left_at_the_chosen_speed() {
    let folder = PathBuf::from(std::env::var("CB_REAL_VIDEO").expect("CB_REAL_VIDEO names a folder with videos"));
    let player = VideoPlayer::open(folder.join("Lecture one.mp4"), 12.0, 1.5);
    player.set_muted(true);
    let begun = Instant::now();
    while player.snapshot().state == EngineState::Opening {
        let at = player.snapshot().position_secs;
        assert!((at - 12.0).abs() < 0.3, "it never says another place, which would be kept: {at}");
        assert!(begun.elapsed() < PATIENCE);
    }
    until(&player, "the place", |s| (s.position_secs - 12.0).abs() < 0.3);
    player.play();
    until(&player, "it to play", |s| s.state == EngineState::Playing && s.position_secs > 12.1);
    let (from, begun) = (player.snapshot().position_secs, Instant::now());
    std::thread::sleep(Duration::from_millis(800));
    let speed = (player.snapshot().position_secs - from) / begun.elapsed().as_secs_f64();
    assert!((1.2..1.9).contains(&speed), "one and a half times as fast: {speed}");
}
