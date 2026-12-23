//! Video lecture screen: watch a local video file or a YouTube video beside your essay or notes, with automatic
//! pause/resume while typing, timestamp insertion into the open essay, timeline bookmarks, and keyboard controls that work
//! without leaving the editor.

pub mod auto_pause;
pub mod player;
pub mod settings_view;
pub mod youtube;

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cb_richtext::{Video, VideoTime};
use cb_types::{LessonVideo, NoteSource, NoticeLevel};
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors, px};
use cb_ui_kit::workspace::{Place, Screen, VideoRemote, Workspace, WorkspaceEvent};
use cb_ui_kit::PageCommand;
use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::{
    AnyElement, AnyView, App, Bounds, ClipboardItem, Context, Entity, EntityId, FocusHandle, Focusable, FontWeight, Global,
    InteractiveElement as _, IntoElement, KeyBinding, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ObjectFit, ParentElement as _, Pixels, Render, RenderImage, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Subscription, Task, WeakEntity, Window, actions, canvas, div, img,
    relative,
};

use self::auto_pause::{AutoPauseAction, AutoPauseMachine, PlaybackIntent, format_timestamp, format_timestamp_tag};
use self::player::{EngineState, PlayerSnapshot, VideoFrame, VideoPlayer};
use self::youtube::{News, YouTubePlayer};
use crate::essay::last_essay;
use crate::webview::{self, Event, Show, Web};
use crate::from_lesson::{self, InLesson, lesson_with};
use crate::{lessons, online, set_status, with_workspace};

pub const CONTEXT: &str = "Video";

/// How often the page asks the player for a new picture, the position, and whether to go on: while it plays, so that no
/// picture is late; while it stands still; and while nobody sees it.
const WHILE_PLAYING: Duration = Duration::from_millis(8);
const WHILE_PAUSED: Duration = Duration::from_millis(33);
const WHILE_HIDDEN: Duration = Duration::from_millis(250);

/// YouTube does not want its player shown smaller than this, in either direction.
const LEAST_STAGE: f32 = 200.;

/// The place is written to the session each time it has moved this far.
const REMEMBER_EVERY_SECS: f64 = 5.0;

/// Playback speeds offered in the video bar menu.
const SPEED_CHOICES: [f64; 6] = [0.75, 1.0, 1.25, 1.5, 1.75, 2.0];

/// Volume cycle steps when clicking the volume button (0.0 = muted handled separately).
const VOLUME_STEPS: [f64; 3] = [1.0, 0.6, 0.25];

actions!(
    video,
    [
        VideoPlayPause,
        SpaceInVideo,
        VideoSkipBack,
        VideoSkipForward,
        InsertVideoTimestamp,
        VideoToggleMute,
        VideoSlower,
        VideoFaster,
        VideoToggleAutoPause,
        VideoToggleTimeLinks,
    ]
);

/// Shortcuts active when the video tab itself is focused. Global shortcuts (`Alt+Space`, `Alt+Left/Right`,
/// `Ctrl+Alt+T`) are bound on `Workspace` so they work without leaving the essay editor.
pub fn keymap() -> Vec<KeyBinding> {
    let vid = Some(CONTEXT);
    vec![
        KeyBinding::new("space", SpaceInVideo, vid),
        KeyBinding::new("k", VideoPlayPause, vid),
        KeyBinding::new("left", VideoSkipBack, vid),
        KeyBinding::new("j", VideoSkipBack, vid),
        KeyBinding::new("right", VideoSkipForward, vid),
        KeyBinding::new("l", VideoSkipForward, vid),
        KeyBinding::new("m", VideoToggleMute, vid),
        KeyBinding::new("t", InsertVideoTimestamp, vid),
        KeyBinding::new("[", VideoSlower, vid),
        KeyBinding::new("]", VideoFaster, vid),
    ]
}

/// Commands offered in the palette while a video tab is in front.
pub(crate) fn palette_commands() -> Vec<PageCommand> {
    fn is_video(s: &Screen, _: &App) -> bool {
        s.is_video()
    }
    vec![
        PageCommand {
            label: "Play or pause video",
            about: is_video,
            action: Rc::new(VideoPlayPause),
        },
        PageCommand {
            label: "Insert video timestamp in essay",
            about: is_video,
            action: Rc::new(InsertVideoTimestamp),
        },
        PageCommand {
            label: "Toggle auto-pause while typing",
            about: is_video,
            action: Rc::new(VideoToggleAutoPause),
        },
        PageCommand {
            label: "Toggle time links while typing",
            about: is_video,
            action: Rc::new(VideoToggleTimeLinks),
        },
    ]
}

/// Tracks the most recently focused or visible video screen so shortcuts from the essay pane control it cleanly.
struct LastVideo(WeakEntity<VideoScreen>);
impl Global for LastVideo {}

/// The open videos.
fn all_videos(cx: &App) -> Vec<Entity<VideoScreen>> {
    let Some(ws) = Workspace::global(cx) else { return Vec::new() };
    ws.read(cx).tabs.iter().filter_map(|t| t.view.view.clone().downcast::<VideoScreen>().ok()).collect()
}

/// The video that the shortcuts are for: the page in use, or one in sight, or the one played last. It may be hidden, in
/// focus mode for example, and still be heard.
pub fn active_video(cx: &App) -> Option<Entity<VideoScreen>> {
    let ws = Workspace::global(cx)?;
    let (ws, videos) = (ws.read(cx), all_videos(cx));
    let last = cx.try_global::<LastVideo>().map(|l| l.0.entity_id());
    let first = |wanted: &dyn Fn(EntityId) -> bool| videos.iter().find(|v| wanted(v.entity_id()));
    first(&|id| ws.in_use(id))
        .or_else(|| first(&|id| ws.in_sight(id)))
        .or_else(|| first(&|id| Some(id) == last))
        .or(videos.first())
        .cloned()
}

/// Where the video is that somebody watches while they write, for what they begin to write now. None without a video that
/// is seen or heard, and none while "Time links" is off.
pub fn watched_now(cx: &App) -> Option<VideoTime> {
    if !settings_view::current(cx).time_links {
        return None;
    }
    let ws = Workspace::global(cx)?.read(cx);
    let videos = all_videos(cx);
    let in_sight = |v: &Entity<VideoScreen>| ws.in_sight(v.entity_id());
    let going = |v: &Entity<VideoScreen>| v.read(cx).is_playing() || v.read(cx).is_auto_paused();
    // It may be heard while another stands still in front of it.
    let heard = videos.iter().find(|v| going(v) && in_sight(v)).or_else(|| videos.iter().find(|v| going(v)));
    let video = heard.cloned().or_else(|| active_video(cx))?;
    video.read(cx).now_at(in_sight(&video))
}

/// Goes back to a place in a video and plays it from there. A video that is not open is opened again.
pub fn watch(time: &VideoTime, window: &mut Window, cx: &mut App) {
    let (secs, screen) = match &time.video {
        Video::YouTube(id) => (time.secs, Screen::YouTube { video: id.clone(), title: time.name.clone().into() }),
        Video::File(path) => (time.secs, Screen::Video { path: path.into() }),
    };
    with_workspace(window, cx, move |ws, window, cx| ws.watch_from(screen, secs, window, cx));
}

/// Stops every video that plays and notes where it is: the window is closing, which takes a moment. YouTube's player,
/// which is a window in it, closes before.
pub fn pause_all(cx: &mut App) {
    for video in all_videos(cx) {
        video.update(cx, |v, cx| {
            v.keep_paused(cx);
            v.closing = true;
        });
    }
}

/// Initializes video settings state. Call once from `cb_ui_screens::register`.
pub fn init(cx: &mut App) {
    settings_view::init(cx);
}

/// A timestamp bookmark placed while taking notes on this lecture.
#[derive(Clone, Debug, PartialEq)]
pub struct LectureMark {
    pub secs: f64,
    pub label: SharedString,
}

/// What plays: a file, or a video on YouTube in YouTube's own player. The page gives both the same orders.
enum Player {
    File { path: PathBuf, player: VideoPlayer },
    YouTube(YouTubePlayer),
}

impl Player {
    fn play(&mut self) {
        match self {
            Player::File { player, .. } => player.play(),
            Player::YouTube(player) => player.play(),
        }
    }

    fn pause(&mut self) {
        match self {
            Player::File { player, .. } => player.pause(),
            Player::YouTube(player) => player.pause(),
        }
    }

    fn seek(&mut self, secs: f64) {
        match self {
            Player::File { player, .. } => player.seek(secs),
            Player::YouTube(player) => player.seek(secs),
        }
    }

    fn set_rate(&mut self, rate: f64) {
        match self {
            Player::File { player, .. } => player.set_rate(rate),
            Player::YouTube(player) => player.set_rate(rate),
        }
    }

    fn set_volume(&mut self, volume: f64) {
        match self {
            Player::File { player, .. } => player.set_volume(volume),
            Player::YouTube(player) => player.set_volume(volume),
        }
    }

    fn set_muted(&mut self, muted: bool) {
        match self {
            Player::File { player, .. } => player.set_muted(muted),
            Player::YouTube(player) => player.set_muted(muted),
        }
    }

    fn set_seen(&self, seen: bool) {
        if let Player::File { player, .. } = self {
            player.set_seen(seen);
        }
    }

    fn snapshot(&self) -> PlayerSnapshot {
        match self {
            Player::File { player, .. } => player.snapshot(),
            Player::YouTube(player) => player.snapshot(),
        }
    }

    fn take_frame_if_newer(&self, last_seq: &mut u64) -> Option<VideoFrame> {
        match self {
            Player::File { player, .. } => player.take_frame_if_newer(last_seq),
            Player::YouTube(_) => None,
        }
    }
}

/// What the stage of a YouTube video says in place of the player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InPlace {
    /// Offline mode is on, and nobody asked for this video in spite of it.
    Offline,
    /// There is too little room.
    TooSmall,
}

pub struct VideoScreen {
    pub title: SharedString,
    pub focus: FocusHandle,
    player: Player,
    auto_pause: AutoPauseMachine,
    started_at: Instant,
    frame: Option<Arc<RenderImage>>,
    frame_seq: u64,
    pub snapshot: PlayerSnapshot,
    pub bookmarks: Vec<LectureMark>,
    last_remembered_secs: f64,
    /// The seconds until it goes on, as they are shown.
    shown_countdown: Option<u64>,
    /// The capture box has stopped it, and nothing is written in the box yet.
    capture_untouched: bool,
    scrub_bounds: Rc<Cell<Bounds<Pixels>>>,
    scrubbing: bool,
    stage_bounds: Rc<Cell<Bounds<Pixels>>>,
    /// The stage and the strip under it that says why the video waits. That comes and goes, this stays.
    room: Rc<Cell<Bounds<Pixels>>>,
    /// YouTube's player has been on the stage, and goes on when something lies over it.
    player_shown: bool,
    /// It is to be shown although Offline mode is on.
    in_spite_of_offline: bool,
    in_place: Option<InPlace>,
    /// A menu that may lie over the stage is open.
    under_menu: bool,
    /// The marks of videos that YouTube's player has shown before this one, by their ids.
    other_marks: Vec<(String, Vec<LectureMark>)>,
    /// The lesson it belongs to.
    lesson: Option<InLesson>,
    /// Which of its videos it went on to.
    lesson_ix: Option<usize>,
    closing: bool,
    _poll: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

impl VideoScreen {
    /// A video file.
    pub fn new(path: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let title: SharedString = path
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("Video")
            .to_owned()
            .into();
        let rate = f64::from(settings_view::current(cx).default_speed);
        let player = VideoPlayer::open(path.clone(), 0.0, rate);
        let mut this = Self::with(Player::File { path, player }, title, window, cx);
        this._poll = Some(cx.spawn(async move |this, cx| {
            let mut wait = WHILE_PAUSED;
            loop {
                cx.background_executor().timer(wait).await;
                match this.update(cx, |this, cx| this.poll_tick(cx)) {
                    Ok(next) => wait = next,
                    Err(_) => break,
                }
            }
        }));
        this
    }

    /// The YouTube video with the id `video`.
    pub fn youtube(video: &str, title: SharedString, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let rate = f64::from(settings_view::current(cx).default_speed);
        let mut this = Self::with(Player::YouTube(YouTubePlayer::open(video, 0.0, rate)), title, window, cx);
        this.look_for_lesson(cx);
        // On its own, not kept by the page: the page may go while gpui is at work, and the web view must not be closed
        // then (webview.rs).
        cx.spawn_in(window, async move |this, cx| {
            let mut web = Web::default();
            let mut wait = WHILE_PAUSED;
            loop {
                cx.background_executor().timer(wait).await;
                let (page, events) = web.events();
                let next = this.update_in(cx, |this, window, cx| {
                    this.take_in(page, events, window, cx);
                    let wait = this.poll_tick(cx).max(WHILE_PAUSED);
                    (wait, this.on_stage(window, cx))
                });
                let Ok((next, show)) = next else { break };
                web.show(show);
                wait = next;
            }
        })
        .detach();
        this
    }

    fn with(player: Player, title: SharedString, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = settings_view::current(cx);
        // The workspace cannot be asked while it opens this page.
        cx.defer_in(window, |this, _, cx| this.go_where_it_was_left(cx));
        let focus = cx.focus_handle();

        let me = cx.entity().downgrade();
        cx.set_global(LastVideo(me));

        let mut subs = Vec::new();
        if let Some(sub) = settings_view::observe(cx) {
            subs.push(sub);
        }
        if let Some(ws) = Workspace::global(cx) {
            // Also while the page is hidden: a lecture that is still heard has to stop for typing and for the shortcuts.
            subs.push(cx.subscribe_in(&ws, window, |this, _, ev: &WorkspaceEvent, window, cx| match ev {
                WorkspaceEvent::TypingActivity { in_capture } => this.on_typing(*in_capture, cx),
                WorkspaceEvent::CaptureOpened => this.on_capture_opened(cx),
                WorkspaceEvent::VideoRemote(cmd) => {
                    if active_video(cx).is_none_or(|v| v.entity_id() != cx.entity_id()) {
                        return;
                    }
                    match cmd {
                        VideoRemote::PlayPause => this.toggle_play_pause(cx),
                        VideoRemote::SkipBack => this.skip(false, cx),
                        VideoRemote::SkipForward => this.skip(true, cx),
                        VideoRemote::InsertTimestamp => this.insert_timestamp(window, cx),
                    }
                }
                WorkspaceEvent::VideoAt { screen, secs, play } => {
                    if this.shows(screen) {
                        this.lesson_ix = None;
                        this.seek_to(f64::from(*secs), cx);
                        if *play && !this.auto_pause.is_playing() {
                            this.toggle_play_pause(cx);
                        }
                        // One that is hidden by this one would go on being heard.
                        if *play && this.auto_pause.is_playing() {
                            this.pause_others(|_| true, cx);
                        }
                    }
                }
                WorkspaceEvent::ShowLocalAi | WorkspaceEvent::ShowBackups | WorkspaceEvent::ShowVideo => {}
            }));
        }
        subs.push(cx.on_release(|this, cx| {
            if let Some(frame) = this.frame.take() {
                cx.drop_image(frame, None);
            }
        }));

        Self {
            title,
            focus,
            player,
            auto_pause: AutoPauseMachine::new(),
            started_at: Instant::now(),
            frame: None,
            frame_seq: 0,
            snapshot: PlayerSnapshot {
                rate: f64::from(settings.default_speed),
                ..PlayerSnapshot::default()
            },
            bookmarks: Vec::new(),
            last_remembered_secs: 0.0,
            shown_countdown: None,
            capture_untouched: false,
            scrub_bounds: Rc::new(Cell::new(Bounds::default())),
            scrubbing: false,
            stage_bounds: Rc::new(Cell::new(Bounds::default())),
            room: Rc::new(Cell::new(Bounds::default())),
            player_shown: false,
            in_spite_of_offline: false,
            in_place: None,
            under_menu: false,
            other_marks: Vec::new(),
            lesson: None,
            lesson_ix: None,
            closing: false,
            _poll: None,
            _subs: subs,
        }
    }

    /// Whether this is the page for that video.
    fn shows(&self, screen: &Screen) -> bool {
        match (&self.player, screen) {
            (Player::File { path, .. }, Screen::Video { path: other }) => path == other,
            (Player::YouTube(_), Screen::YouTube { video, .. }) => self.youtube_id() == Some(video),
            _ => false,
        }
    }

    /// The place it is at, for what is written meanwhile. None for a video that nobody watches: it does not play and is
    /// not in sight, or was never begun.
    fn now_at(&self, in_sight: bool) -> Option<VideoTime> {
        let going = self.auto_pause.is_playing() || self.auto_pause.is_auto_paused();
        let secs = self.snapshot.position_secs;
        let cannot = self.snapshot.error.is_some() || self.in_place.is_some();
        if cannot || !(going || in_sight && secs >= 1.0) {
            return None;
        }
        let video = match &self.player {
            Player::File { path, .. } => Video::File(path.to_str()?.to_owned()),
            Player::YouTube(_) => Video::YouTube(self.youtube_id()?.to_owned()),
        };
        Some(VideoTime::new(secs.max(0.0) as u32, video, &self.title))
    }

    /// Where it was when the app was last used.
    fn go_where_it_was_left(&mut self, cx: &mut Context<Self>) {
        let me = cx.entity_id();
        let left = Workspace::global(cx).and_then(|ws| ws.update(cx, |ws, _| ws.take_place(me)));
        let secs = left.map_or(0.0, |(_, secs)| f64::from(secs));
        if secs > 0.0 {
            self.snapshot.position_secs = secs;
            self.last_remembered_secs = secs;
            self.player.seek(secs);
            cx.notify();
        }
    }

    /// The place in seconds, for the session: the one that was last noted, not each moment of a video that plays, or the
    /// session would be written every second.
    pub fn place(&self) -> Place {
        Place {
            draft: None,
            caret: 0,
            scrolled: self.last_remembered_secs.max(0.0) as f32,
        }
    }

    fn remember_place(&mut self, cx: &mut Context<Self>) {
        self.last_remembered_secs = self.snapshot.position_secs;
        // Later: the workspace asks every page for its place, and this one is busy now.
        cx.defer(|cx| {
            if let Some(ws) = Workspace::global(cx) {
                ws.update(cx, |ws, cx| ws.remember(cx));
            }
        });
    }

    /// Opens the same video again, for one that was not there: on a disk that is connected only now, for example.
    fn try_again(&mut self, cx: &mut Context<Self>) {
        self.auto_pause = AutoPauseMachine::new();
        let (at, rate) = (self.last_remembered_secs, self.snapshot.rate);
        match &mut self.player {
            Player::File { path, player } => *player = VideoPlayer::open(path.clone(), at, rate),
            Player::YouTube(player) => {
                player.try_again();
                self.snapshot = player.snapshot();
                self.player_shown = false;
                return cx.notify();
            }
        }
        self.frame_seq = 0;
        if let Some(old) = self.frame.take() {
            cx.drop_image(old, None);
        }
        self.snapshot = PlayerSnapshot { position_secs: at, rate, ..PlayerSnapshot::default() };
        cx.notify();
    }

    pub fn is_playing(&self) -> bool {
        self.auto_pause.is_playing()
    }

    pub fn is_auto_paused(&self) -> bool {
        self.auto_pause.is_auto_paused()
    }

    fn now_ms(&self) -> u64 {
        self.started_at.elapsed().as_millis() as u64
    }

    fn apply_action(&mut self, action: AutoPauseAction) {
        match action {
            AutoPauseAction::None => {}
            AutoPauseAction::Play => self.player.play(),
            AutoPauseAction::Pause => self.player.pause(),
            AutoPauseAction::Resume { seek_to } => {
                if let Some(secs) = seek_to {
                    self.player.seek(secs);
                    self.snapshot.position_secs = secs;
                }
                self.player.play();
            }
        }
    }

    pub fn toggle_play_pause(&mut self, cx: &mut Context<Self>) {
        let me = cx.entity().downgrade();
        cx.set_global(LastVideo(me));
        if self.snapshot.state == EngineState::Failed {
            return;
        }
        self.catch_up(cx);
        if !self.auto_pause.is_playing()
            && let Some(why) = self.cannot_play(cx)
        {
            return say(why, cx);
        }
        let action = self.auto_pause.on_user_toggle();
        self.apply_action(action);
        if self.auto_pause.is_playing() {
            self.only_this_one(cx);
        }
        cx.notify();
    }

    pub fn keep_paused(&mut self, cx: &mut Context<Self>) {
        let action = self.auto_pause.on_user_pause();
        self.apply_action(action);
        self.remember_place(cx);
        cx.notify();
    }

    pub fn seek_to(&mut self, secs: f64, cx: &mut Context<Self>) {
        let clamped = if self.snapshot.duration_secs > 0.0 {
            secs.clamp(0.0, self.snapshot.duration_secs)
        } else {
            secs.max(0.0)
        };
        self.auto_pause.on_user_seek(clamped);
        self.snapshot.position_secs = clamped;
        self.player.seek(clamped);
        self.remember_place(cx);
        cx.notify();
    }

    pub fn skip(&mut self, forward: bool, cx: &mut Context<Self>) {
        let step = f64::from(settings_view::current(cx).skip_secs.max(1));
        let delta = if forward { step } else { -step };
        self.seek_to(self.snapshot.position_secs + delta, cx);
    }

    pub fn set_rate(&mut self, rate: f64, cx: &mut Context<Self>) {
        let rate = rate.clamp(0.5, 2.5);
        self.snapshot.rate = rate;
        self.player.set_rate(rate);
        cx.notify();
    }

    fn step_rate(&mut self, faster: bool, cx: &mut Context<Self>) {
        let now = self.snapshot.rate;
        let next = if faster {
            SPEED_CHOICES.into_iter().find(|r| *r > now + 0.01)
        } else {
            SPEED_CHOICES.into_iter().rev().find(|r| *r < now - 0.01)
        };
        if let Some(r) = next {
            self.set_rate(r, cx);
        }
    }

    pub fn toggle_mute(&mut self, cx: &mut Context<Self>) {
        let next = !self.snapshot.muted;
        self.snapshot.muted = next;
        self.player.set_muted(next);
        cx.notify();
    }

    fn cycle_volume(&mut self, cx: &mut Context<Self>) {
        if self.snapshot.muted {
            self.snapshot.muted = false;
            self.player.set_muted(false);
            self.snapshot.volume = VOLUME_STEPS[0];
            self.player.set_volume(VOLUME_STEPS[0]);
        } else {
            let cur = self.snapshot.volume;
            let next = VOLUME_STEPS
                .into_iter()
                .find(|v| *v < cur - 0.05);
            match next {
                Some(v) => {
                    self.snapshot.volume = v;
                    self.player.set_volume(v);
                }
                None => {
                    self.snapshot.muted = true;
                    self.player.set_muted(true);
                }
            }
        }
        cx.notify();
    }

    /// Inserts `[m:ss] ` at the caret of the open essay (or copies it to clipboard if no essay is open)
    /// and adds a bookmark tick on the video timeline.
    pub fn insert_timestamp(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let secs = self.snapshot.position_secs.max(0.0);
        let label = format_timestamp(secs);
        let tag = format_timestamp_tag(secs);

        // Avoid duplicate bookmark marks within 1.5 seconds of each other.
        if !self.bookmarks.iter().any(|m| (m.secs - secs).abs() < 1.5) {
            self.bookmarks.push(LectureMark {
                secs,
                label: label.clone().into(),
            });
            self.bookmarks
                .sort_by(|a, b| a.secs.partial_cmp(&b.secs).unwrap_or(std::cmp::Ordering::Equal));
        }

        // What is put in an essay that is only shown would be gone when it closes.
        let essay = last_essay(cx);
        let writable = essay.clone().filter(|e| !e.read(cx).editor.read(cx).read_only);
        if let Some(essay) = writable {
            let essay_title = essay.read(cx).title();
            essay.update(cx, |e, cx| {
                e.uncover_text(cx);
                e.editor.update(cx, |v, cx| v.insert_at_caret(&tag, window, cx));
            });
            set_status(window, cx, format!("Inserted [{label}] in {essay_title}"));
        } else {
            cx.write_to_clipboard(ClipboardItem::new_string(format!("[{label}]")));
            let said = match essay {
                Some(_) => format!("Copied [{label}]. The open essay can only be read"),
                None => format!("Copied [{label}]. Open an essay beside to insert it directly"),
            };
            set_status(window, cx, said);
        }
        cx.notify();
    }

    /// Opens Quick Capture pre-filled with this lecture's title and current timestamp as source.
    fn keep_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let settings = settings_view::current(cx);
        let action = self
            .auto_pause
            .on_capture_opened(self.now_ms(), self.snapshot.position_secs, &settings);
        self.capture_untouched |= action == AutoPauseAction::Pause;
        self.apply_action(action);

        let ts = format_timestamp(self.snapshot.position_secs);
        let source = NoteSource {
            author: None,
            work: format!("{} [{}]", self.title, ts),
            year: None,
        };
        let time = settings.time_links.then(|| self.now_at(true)).flatten();
        crate::capture::open_about_video(source, time, window, cx);
        cx.notify();
    }

    /// Opens a fresh essay side by side with this video for taking lecture notes.
    fn take_notes_beside(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(lesson) = &self.lesson {
            return from_lesson::open_notes(lesson.at.clone(), window, cx);
        }
        with_workspace(window, cx, |ws, window, cx| {
            ws.open_beside(Screen::Essay { doc: None }, window, cx);
        });
    }

    fn open_video_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        with_workspace(window, cx, |ws, window, cx| {
            ws.show_video_settings(window, cx);
        });
    }

    /// Called when somebody types in another pane or in Quick Capture.
    pub fn on_typing(&mut self, in_capture: bool, cx: &mut Context<Self>) {
        self.catch_up(cx);
        self.capture_untouched &= !in_capture;
        let settings = settings_view::current(cx);
        let action = self
            .auto_pause
            .on_typing(self.now_ms(), self.snapshot.position_secs, in_capture, &settings);
        if action != AutoPauseAction::None {
            self.apply_action(action);
            cx.notify();
        }
    }

    fn on_capture_opened(&mut self, cx: &mut Context<Self>) {
        self.catch_up(cx);
        let settings = settings_view::current(cx);
        let action = self
            .auto_pause
            .on_capture_opened(self.now_ms(), self.snapshot.position_secs, &settings);
        if action != AutoPauseAction::None {
            self.capture_untouched = true;
            self.apply_action(action);
            cx.notify();
        }
    }

    /// Takes over what the player has done since. Returns how long to wait before the next time.
    fn poll_tick(&mut self, cx: &mut Context<Self>) -> Duration {
        let settings = settings_view::current(cx);
        let workspace = Workspace::global(cx);
        let in_sight = workspace.as_ref().is_none_or(|ws| ws.read(cx).in_sight(cx.entity_id()));
        self.player.set_seen(in_sight);
        // YouTube does not want its videos heard without being seen.
        if self.youtube_id().is_some() && !in_sight && self.auto_pause.intent() != PlaybackIntent::ManuallyPaused {
            self.keep_paused(cx);
        }
        let was_state = self.snapshot.state;
        let prev_sec_whole = self.snapshot.position_secs.floor() as u64;
        self.snapshot = self.player.snapshot();
        let state = self.snapshot.state;
        let state_changed = state != was_state;

        if state_changed && matches!(state, EngineState::Ended | EngineState::Failed) {
            self.auto_pause.on_media_ended();
        }

        // As long as the capture box is open and empty, somebody is thinking about what to write.
        if self.capture_untouched {
            if workspace.is_some_and(|ws| ws.read(cx).capture_open()) {
                self.auto_pause.hold(self.now_ms());
            } else {
                self.capture_untouched = false;
            }
        }

        // Advance the auto-pause/resume state machine.
        let tick_action = self.auto_pause.on_tick(self.now_ms(), &settings);
        let resumed = tick_action != AutoPauseAction::None;
        if resumed {
            self.apply_action(tick_action);
        }

        // Pull any freshly decoded video frame.
        let mut got_frame = false;
        if let Some(raw) = self.player.take_frame_if_newer(&mut self.frame_seq)
            && let Some(buffer) = image::RgbaImage::from_raw(raw.width, raw.height, raw.bgra)
        {
            let next = Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]));
            if let Some(old) = self.frame.replace(next) {
                cx.drop_image(old, None);
            }
            got_frame = true;
        }

        let moved = (self.snapshot.position_secs - self.last_remembered_secs).abs();
        if moved >= REMEMBER_EVERY_SECS || (was_state == EngineState::Playing && state_changed && moved > 0.0) {
            self.remember_place(cx);
        }

        let countdown = self.countdown(&settings);
        let countdown_changed = countdown != self.shown_countdown;
        self.shown_countdown = countdown;
        let sec_changed = (self.snapshot.position_secs.floor() as u64) != prev_sec_whole;
        if got_frame || sec_changed || state_changed || resumed || countdown_changed {
            cx.notify();
        }

        match (in_sight, self.auto_pause.intent()) {
            (true, PlaybackIntent::Playing) => WHILE_PLAYING,
            (false, PlaybackIntent::ManuallyPaused) => WHILE_HIDDEN,
            _ => WHILE_PAUSED,
        }
    }

    /// The whole seconds until it goes on by itself.
    fn countdown(&self, settings: &cb_types::settings::VideoSettings) -> Option<u64> {
        self.auto_pause.resume_countdown_ms(self.now_ms(), settings).map(|ms| ms.div_ceil(1000).max(1))
    }

    fn seek_from_x(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let bounds = self.scrub_bounds.get();
        let width = f32::from(bounds.size.width);
        if width <= 1.0 || self.snapshot.duration_secs <= 0.0 {
            return;
        }
        let frac = ((f32::from(x - bounds.origin.x)) / width).clamp(0.0, 1.0);
        self.seek_to(f64::from(frac) * self.snapshot.duration_secs, cx);
    }

    fn on_scrub_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.scrubbing = true;
        self.seek_from_x(e.position.x, cx);
    }

    fn on_scrub_move(&mut self, e: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if !self.scrubbing {
            return;
        }
        if e.pressed_button != Some(MouseButton::Left) {
            self.scrubbing = false;
            return;
        }
        self.seek_from_x(e.position.x, cx);
    }

    fn on_scrub_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.scrubbing = false;
    }

    fn has_beside(&self, cx: &App) -> bool {
        Workspace::global(cx).is_some_and(|ws| ws.read(cx).beside.is_some())
    }
}

/// What only a YouTube video needs.
impl VideoScreen {
    /// Its id, if this is one.
    pub fn youtube_id(&self) -> Option<&str> {
        match &self.player {
            Player::YouTube(player) => Some(player.video()),
            Player::File { .. } => None,
        }
    }

    /// Whether YouTube's player was ordered to play last, or plays because the person said so there.
    pub fn is_told_to_play(&self) -> bool {
        matches!(&self.player, Player::YouTube(player) if player.is_told_to_play())
    }

    /// Whether there is too little room to show it.
    pub fn is_too_small(&self) -> bool {
        self.in_place == Some(InPlace::TooSmall)
    }

    /// Whether there is a page with YouTube's player now.
    pub fn is_connected(&self) -> bool {
        matches!(&self.player, Player::YouTube(player) if player.is_asked_for())
    }

    /// Whether there has ever been one.
    pub fn was_connected(&self) -> bool {
        matches!(&self.player, Player::YouTube(player) if player.was_asked_for())
    }

    /// Why it cannot be started now.
    fn cannot_play(&self, cx: &Context<Self>) -> Option<&'static str> {
        self.youtube_id()?;
        let in_sight = Workspace::global(cx).is_none_or(|ws| ws.read(cx).in_sight(cx.entity_id()));
        match self.in_place {
            // What a page that was hidden knows of it may be old.
            Some(InPlace::Offline) if online::is_offline(cx) && !self.in_spite_of_offline => Some("Offline mode is on"),
            Some(InPlace::TooSmall) => Some("There is too little room for the video"),
            _ if !in_sight => Some("A YouTube video plays only while its page is shown"),
            _ => None,
        }
    }

    /// This one begins to play. YouTube does not want two of its videos to play at once. And one that waits for the typing
    /// but does not go on by itself waits no more: it is not the one that is watched.
    fn only_this_one(&self, cx: &mut Context<Self>) {
        if self.youtube_id().is_some() {
            self.pause_others(|v| v.youtube_id().is_some(), cx);
        }
        if !settings_view::current(cx).auto_resume {
            self.pause_others(VideoScreen::is_auto_paused, cx);
        }
    }

    fn pause_others(&self, which: fn(&VideoScreen) -> bool, cx: &mut Context<Self>) {
        let me = cx.entity_id();
        cx.defer(move |cx| {
            for video in all_videos(cx).into_iter().filter(|v| v.entity_id() != me) {
                video.update(cx, |v, cx| {
                    if which(v) && v.auto_pause.intent() != PlaybackIntent::ManuallyPaused {
                        v.keep_paused(cx);
                    }
                });
            }
        });
    }

    /// Takes over at once what the person did in YouTube's player a moment ago, before something that depends on it.
    fn catch_up(&mut self, cx: &mut Context<Self>) {
        if let Player::YouTube(player) = &mut self.player
            && let Some(news) = player.news(true)
        {
            self.on_news(news, cx);
        }
    }

    /// What the web view reports of its page with this number.
    fn take_in(&mut self, page: u32, events: Vec<Event>, window: &mut Window, cx: &mut Context<Self>) {
        for event in events {
            match event {
                Event::Message(message) => self.hear_from(page, &message, cx),
                _ if page != self.page_now() => {}
                Event::Clicked => {
                    let me = cx.entity().downgrade();
                    cx.set_global(LastVideo(me));
                    window.focus(&self.focus, cx);
                }
                Event::Link(address) => cx.open_url(&address),
                Event::Failed(fault) => {
                    if let Player::YouTube(player) = &mut self.player {
                        player.fail(fault.into());
                    }
                }
                // Only of a page to read.
                Event::At { .. } | Event::Came | Event::Key(_) | Event::OnlyAFile => {}
            }
        }
        if let Player::YouTube(player) = &mut self.player
            && let Some(news) = player.news(false)
        {
            self.on_news(news, cx);
        }
    }

    /// The number of the page that YouTube's player is in: each video that follows another gets a new one.
    pub fn page_now(&self) -> u32 {
        match &self.player {
            Player::YouTube(player) => player.attempt(),
            _ => 0,
        }
    }

    /// What the page with this number tells. That of the video before may still tell something about that.
    pub fn hear_from(&mut self, page: u32, message: &str, cx: &mut Context<Self>) {
        if page == self.page_now() {
            self.hear(message, cx);
        }
    }

    /// Takes in what the page around YouTube's player tells, as it stands in `youtube/player.html`.
    pub fn hear(&mut self, message: &str, cx: &mut Context<Self>) {
        let Player::YouTube(player) = &mut self.player else { return };
        for news in player.hear(message) {
            self.on_news(news, cx);
        }
    }

    fn on_news(&mut self, news: News, cx: &mut Context<Self>) {
        match news {
            // The player does it already.
            News::PlayedThere => {
                self.auto_pause.on_user_play();
                let me = cx.entity().downgrade();
                cx.set_global(LastVideo(me));
                self.only_this_one(cx);
            }
            News::PausedThere => {
                self.auto_pause.on_user_pause();
            }
            News::WentTo(secs) => self.auto_pause.on_user_seek(secs),
            News::Named(title) => {
                self.title = title.into();
                self.name_tab(cx);
            }
            News::OtherVideo { video, title } => {
                let marks = std::mem::take(&mut self.bookmarks);
                if let Some(Screen::YouTube { video: was, .. }) = self.my_screen(cx) {
                    self.other_marks.retain(|(id, _)| *id != was);
                    self.other_marks.push((was, marks));
                }
                if let Some((_, marks)) = self.other_marks.iter().find(|(id, _)| *id == video) {
                    self.bookmarks.clone_from(marks);
                }
                self.title = if title.is_empty() { Screen::YOUTUBE_VIDEO.into() } else { title.into() };
                self.auto_pause.on_user_seek(0.0);
                self.name_tab(cx);
                self.look_for_lesson(cx);
            }
        }
        cx.notify();
    }

    /// Finds out which lesson the video belongs to, for the videos that come after it.
    fn look_for_lesson(&mut self, cx: &mut Context<Self>) {
        let Some(video) = self.youtube_id().map(str::to_owned) else { return };
        if self.lesson.as_ref().is_some_and(|l| l.videos.iter().any(|v| v.youtube == video)) {
            return;
        }
        self.lesson = None;
        let core = cb_ui_kit::core(cx);
        cx.spawn(async move |this, cx| {
            let found = lesson_with(core, |c| c.videos.iter().any(|v| v.youtube == video)).await;
            this.update(cx, |this, cx| {
                // It may show another one by now.
                if found.is_some() && this.youtube_id() == Some(&video) {
                    this.lesson = found;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Which video of its lesson it is, and the one after it.
    pub fn in_lesson(&self) -> Option<(usize, usize, Option<&LessonVideo>)> {
        let (videos, here) = (&self.lesson.as_ref()?.videos, self.youtube_id()?);
        let part = part_at(videos, here, self.snapshot.position_secs);
        // What was gone on to tells apart what the time in the video can't: two that begin at the same place.
        let is_it = |ix: &usize| {
            let begins = part.map(|ix| videos[ix].from_secs);
            videos.get(*ix).is_some_and(|v| v.youtube == here && begins.is_none_or(|at| at == v.from_secs))
        };
        let at = self.lesson_ix.filter(is_it).or(part);
        let at = at.or_else(|| videos.iter().position(|v| v.youtube == here))?;
        Some((at + 1, videos.len(), videos.get(at + 1)))
    }

    /// Plays the next video of the lesson in place of this one.
    pub fn go_on_in_lesson(&mut self, cx: &mut Context<Self>) {
        let Some((ix, next)) = self.in_lesson().and_then(|(ix, _, next)| Some((ix, next?.clone()))) else { return };
        let Player::YouTube(player) = &mut self.player else { return };
        player.go_on_with(&next.youtube);
        let from = f64::from(next.from_secs);
        if from > 0.0 {
            player.seek(from);
        }
        self.snapshot = player.snapshot();
        self.auto_pause = AutoPauseMachine::new();
        self.in_place = None;
        self.lesson_ix = Some(ix);
        self.on_news(News::OtherVideo { video: next.youtube, title: next.title }, cx);
        self.auto_pause.on_user_seek(from);
        self.remember_place(cx);
        self.toggle_play_pause(cx);
    }

    /// Under a video that belongs to a lesson with several: which one it is, and the next.
    fn render_in_lesson(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (n, all, next) = self.in_lesson().filter(|(_, all, _)| *all > 1)?;
        let on = match next {
            Some(next) => Button::new("video-next-in-lesson")
                .label(format!("Next: {}", next.title))
                .on_click(cx.listener(|this, _, _, cx| this.go_on_in_lesson(cx))),
            None => {
                let at = self.lesson.as_ref()?.at.clone();
                Button::new("video-back-to-lesson")
                    .label("Back to the lesson")
                    .on_click(move |_, window, cx| lessons::show(at.clone(), window, cx))
            }
        };
        let row = div()
            .flex_none()
            .px(px(14.))
            .py(px(6.))
            .border_t_1()
            .border_color(c(colors::BORDER))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(shell::muted(format!("Video {n} of {all}")).flex_none())
            .child(div().min_w_0().overflow_hidden().child(on.xsmall().outline()));
        Some(row.into_any_element())
    }

    /// What the workspace has this page for.
    fn my_screen(&self, cx: &Context<Self>) -> Option<Screen> {
        let (ws, me) = (Workspace::global(cx)?, cx.entity_id());
        ws.read(cx).tabs.iter().find(|t| t.id() == me).map(|t| t.screen.clone())
    }

    /// The tab gets the name of the video, and opens this one again the next time.
    fn name_tab(&self, cx: &mut Context<Self>) {
        let Some(video) = self.youtube_id() else { return };
        let (view, title) = (AnyView::from(cx.entity()), self.title.clone());
        let screen = Screen::YouTube { video: video.to_owned(), title: title.clone() };
        cx.defer(move |cx| {
            if let Some(ws) = Workspace::global(cx) {
                ws.update(cx, |ws, cx| {
                    ws.set_screen_for(&view, screen, cx);
                    ws.set_title_for(&view, title, cx);
                });
            }
        });
    }

    /// What the web view is to show, and where. `None` closes it.
    fn on_stage(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<Show> {
        let bounds = self.stage_bounds.get();
        let minimised = !window.is_visible();
        if minimised && self.auto_pause.intent() != PlaybackIntent::ManuallyPaused {
            self.keep_paused(cx);
        }
        let in_sight = !minimised && Workspace::global(cx).is_none_or(|ws| ws.read(cx).in_sight(cx.entity_id()));
        // It was said of the Offline mode that was on then.
        self.in_spite_of_offline &= online::is_offline(cx);
        let offline = (online::is_offline(cx) || !online::is_known(cx)) && !self.in_spite_of_offline;
        let room = self.room.get().size;
        let too_small = room.width.min(room.height) < gpui_kit::px(LEAST_STAGE);
        let in_place = if !in_sight || bounds.size.width <= gpui_kit::px(1.) {
            // It is not drawn, so its size says nothing.
            self.in_place
        } else if offline {
            online::is_offline(cx).then_some(InPlace::Offline)
        } else {
            too_small.then_some(InPlace::TooSmall)
        };
        if in_place != self.in_place {
            self.in_place = in_place;
            if in_place.is_some() && self.auto_pause.intent() != PlaybackIntent::ManuallyPaused {
                self.keep_paused(cx);
            }
            cx.notify();
        }
        let free = in_sight
            && !offline
            && in_place.is_none()
            && !webview::is_covered(&mut self.under_menu, bounds, window, cx);
        let Player::YouTube(player) = &mut self.player else { return None };
        self.player_shown |= free;
        if offline && self.player_shown {
            // Offline mode was turned on meanwhile. The next player begins where this one was.
            player.try_again();
            self.player_shown = false;
        }
        if self.closing || offline || !self.player_shown || player.trouble().is_some() {
            return None;
        }
        Some(Show::new(player.page(), free.then_some(bounds), window))
    }

    /// What stands on the stage of a YouTube video while its player does not.
    fn in_place_of_player(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let text = match self.in_place? {
            InPlace::Offline => "Offline mode is on. This video would come from YouTube.",
            InPlace::TooSmall => "There is too little room for the video here.",
        };
        let watch = (self.in_place == Some(InPlace::Offline)).then(|| {
            Button::new("video-in-spite").label("Watch it anyway").small().outline().on_click(cx.listener(
                |this, _, _, cx| {
                    this.in_spite_of_offline = true;
                    this.in_place = None;
                    cx.notify();
                },
            ))
        });
        Some(message().child(shell::muted(text)).children(watch).into_any_element())
    }
}

/// Says why something was not done.
fn say(text: &'static str, cx: &mut App) {
    // Later: the workspace may be the one that asks.
    cx.defer(move |cx| {
        if let Some(ws) = Workspace::global(cx) {
            // Focus mode has no status bar, but shows this.
            ws.update(cx, |ws, cx| ws.tell(text, NoticeLevel::Warning, cx));
        }
    });
}

/// Which of these the video is in at that time. A long one may be there in parts: the last of them that has begun.
pub(crate) fn part_at(videos: &[LessonVideo], youtube: &str, secs: f64) -> Option<usize> {
    let begun = |v: &LessonVideo| v.youtube == youtube && f64::from(v.from_secs) <= secs + 2.0;
    let parts = videos.iter().enumerate().rev().filter(|(_, v)| begun(v));
    parts.max_by_key(|(_, v)| v.from_secs).map(|(ix, _)| ix)
}

/// A few words in the middle of the stage.
pub(crate) fn message() -> gpui_kit::Div {
    div().size_full().flex().flex_col().items_center().justify_center().text_center().gap(px(10.)).px(px(28.))
}

impl Focusable for VideoScreen {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for VideoScreen {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = settings_view::current(cx);
        let is_playing = self.auto_pause.is_playing() || self.snapshot.state == EngineState::Playing;
        let is_auto_paused = self.auto_pause.is_auto_paused();
        let countdown = self.countdown(&settings);
        let duration = self.snapshot.duration_secs.max(0.0);
        let position = self.snapshot.position_secs.clamp(0.0, duration.max(self.snapshot.position_secs));
        let progress = if duration > 0.0 {
            (position / duration).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        let skip_secs = settings.skip_secs;
        let rate_label = format_speed(self.snapshot.rate);
        let vol_label = if self.snapshot.muted {
            "Muted".to_owned()
        } else {
            format!("{}%", (self.snapshot.volume * 100.0).round() as u32)
        };
        let has_beside = self.has_beside(cx);

        // Top quiet bar: lecture title, Take notes beside, the switches for auto-pause and time links, Video settings.
        let auto_label = if settings.pause_on_typing {
            "Auto-pause: On"
        } else {
            "Auto-pause: Off"
        };
        let auto_pause = Button::new("video-auto-pause-toggle").label(auto_label).xsmall().ghost();
        let links_label = if settings.time_links { "Time links: On" } else { "Time links: Off" };
        let time_links = Button::new("video-time-links-toggle").label(links_label).xsmall().ghost();
        let settings_name = "Video settings";
        // A tooltip would come up under YouTube's player, which lies in front of what Common draws.
        let (auto_pause, time_links, settings_button) = if self.youtube_id().is_some() {
            let button = shell::bare_icon_button("video-settings-btn", IconName::Settings, 26., colors::TEXT_NAV, settings_name);
            (auto_pause, time_links, button)
        } else {
            (
                auto_pause.tooltip("Pause automatically while typing notes in another pane"),
                time_links.tooltip("Put the time in the video beside each paragraph you begin"),
                shell::icon_button("video-settings-btn", IconName::Settings, 26., colors::TEXT_NAV, settings_name),
            )
        };
        let header = div()
            .flex_none()
            .h(px(40.))
            .px(px(14.))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.))
            .border_b_1()
            .border_color(c(colors::BORDER))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(c(colors::TEXT_STRONG))
                    .child(self.title.clone()),
            )
            .children((!has_beside).then(|| {
                Button::new("video-notes-beside")
                    .icon(IconName::FileText)
                    .label("Take notes beside")
                    .xsmall()
                    .outline()
                    .on_click(cx.listener(|this, _, window, cx| this.take_notes_beside(window, cx)))
            }))
            .child(auto_pause.on_click(cx.listener(|_, _, window, cx| {
                settings_view::toggle_pause_on_typing(window, cx);
            })))
            .child(time_links.on_click(cx.listener(|_, _, window, cx| settings_view::toggle_time_links(window, cx))))
            .child(settings_button.on_click(cx.listener(|this, _, window, cx| this.open_video_settings(window, cx))));

        // Stage: decoded video frame (or clean opening/error placeholder). Clicking toggles Play/Pause.
        let on_youtube = match &self.player {
            Player::YouTube(player) => Some(player.on_youtube()),
            Player::File { .. } => None,
        };
        let is_youtube = on_youtube.is_some();
        let in_lesson = self.render_in_lesson(cx);
        let in_place = self.in_place_of_player(cx);
        // A message stands on the page's own colour: dark words would be lost on black.
        let on_paper = self.snapshot.error.is_some() || in_place.is_some();
        let stage_inner = if let Some(ref err) = self.snapshot.error {
            let instead = match on_youtube {
                Some(address) => Button::new("video-on-youtube")
                    .label("Open on YouTube")
                    .on_click(move |_, _, cx| cx.open_url(&address)),
                None => Button::new("video-open-another").label("Open another video…").on_click(cx.listener(
                    |_, _, window, cx| {
                        with_workspace(window, cx, |ws, window, cx| ws.ask_for_video(window, cx));
                    },
                )),
            };
            message()
                .child(
                    div()
                        .text_size(px(15.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(c(colors::TEXT_STRONG))
                        .child("Could not play this video"),
                )
                .child(shell::muted(err.clone()))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(8.))
                        .child(
                            Button::new("video-try-again")
                                .label("Try again")
                                .small()
                                .outline()
                                .on_click(cx.listener(|this, _, _, cx| this.try_again(cx))),
                        )
                        .child(instead.small().outline()),
                )
                .into_any_element()
        } else if let Some(in_place) = in_place {
            in_place
        } else if let Some(ref frame) = self.frame {
            img(frame.clone())
                .size_full()
                .object_fit(ObjectFit::Contain)
                .into_any_element()
        } else {
            let status_text = match self.snapshot.state {
                EngineState::Opening => "Opening video…",
                // YouTube's player says the rest itself.
                _ if is_youtube => "",
                EngineState::Paused | EngineState::Ended => "Click or press Space to play",
                EngineState::Playing => "Playing audio…",
                EngineState::Failed => "Could not play this video",
            };
            div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.))
                // On black in both looks.
                .child(shell::muted(status_text).text_color(gpui_kit::white().opacity(0.6)))
                .into_any_element()
        };

        // Quiet auto-pause status strip above the control bar when paused by typing.
        let auto_banner = is_auto_paused.then(|| {
            let status_msg = match countdown {
                Some(secs) => format!("Paused while typing · resuming in {secs}s"),
                None => "Paused while typing".to_owned(),
            };
            div()
                .flex_none()
                .px(px(14.))
                .py(px(6.))
                .bg(c(colors::SELECTED))
                .border_t_1()
                .border_color(c(colors::BORDER))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(c(colors::TEXT_STRONG))
                        .child(status_msg),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(4.))
                        .child(
                            Button::new("video-resume-now")
                                .label("Resume")
                                .xsmall()
                                .primary()
                                .on_click(cx.listener(|this, _, _, cx| this.toggle_play_pause(cx))),
                        )
                        .child(
                            Button::new("video-keep-paused")
                                .label("Keep paused")
                                .xsmall()
                                .ghost()
                                .on_click(cx.listener(|this, _, _, cx| this.keep_paused(cx))),
                        ),
                )
        });

        // Scrubbable timeline with bookmark ticks.
        let bounds_cell = Rc::clone(&self.scrub_bounds);
        let mark_ticks: Vec<_> = if duration > 0.0 {
            self.bookmarks
                .iter()
                .enumerate()
                .map(|(ix, mark)| {
                    let frac = (mark.secs / duration).clamp(0.0, 1.0) as f32;
                    div()
                        .id(("video-tick", ix))
                        .absolute()
                        .left(relative(frac))
                        .top(px(5.))
                        .w(px(3.))
                        .h(px(10.))
                        .rounded(px(2.))
                        .bg(c(colors::BRAND))
                })
                .collect()
        } else {
            Vec::new()
        };

        let timeline = div()
            .id("video-timeline")
            .role(Role::Slider)
            .aria_label("Playback position")
            .relative()
            .w_full()
            .h(px(20.))
            .flex()
            .items_center()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_scrub_down))
            .on_mouse_move(cx.listener(Self::on_scrub_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_scrub_up))
            .child(
                div()
                    .w_full()
                    .h(px(5.))
                    .rounded(px(3.))
                    .bg(c(colors::BORDER_STRONG))
                    .overflow_hidden()
                    .child(div().h_full().w(relative(progress)).bg(c(colors::BRAND))),
            )
            .children(mark_ticks)
            .child(
                canvas(
                    move |bounds, _, _| bounds_cell.set(bounds),
                    |_, _, _, _| (),
                )
                .absolute()
                .size_full(),
            );

        // Speed dropdown menu.
        let me = cx.entity().downgrade();
        let cur_rate = self.snapshot.rate;
        let speed_menu = Button::new("video-speed")
            .label(rate_label)
            .tooltip("Playback speed ([ / ])")
            .xsmall()
            .ghost()
            .dropdown_menu(move |menu, _, _| {
                SPEED_CHOICES.into_iter().fold(menu, |menu, rate| {
                    let me = me.clone();
                    let label = format_speed(rate);
                    menu.item(
                        PopupMenuItem::new(label)
                            .checked((cur_rate - rate).abs() < 0.01)
                            .on_click(move |_, _, cx| {
                                me.update(cx, |this, cx| this.set_rate(rate, cx)).ok();
                            }),
                    )
                })
            });

        // Main transport + lecture note-taking controls.
        let time_label = format!("{} / {}", format_timestamp(position), format_timestamp(duration));
        let controls = div()
            .flex_none()
            .px(px(14.))
            .pt(px(4.))
            .pb(px(10.))
            .border_t_1()
            .border_color(c(colors::BORDER))
            .bg(c(colors::PANEL))
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(timeline)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(2.))
                            .child(
                                Button::new("video-skip-back")
                                    .icon(IconName::RotateCcw)
                                    .tooltip(format!("Back {skip_secs}s (Alt+Left)"))
                                    .xsmall()
                                    .ghost()
                                    .on_click(cx.listener(|this, _, _, cx| this.skip(false, cx))),
                            )
                            .child(
                                Button::new("video-play-pause")
                                    .icon(if is_playing { IconName::Pause } else { IconName::Play })
                                    .tooltip(if is_playing {
                                        "Pause (Space / Alt+Space)"
                                    } else {
                                        "Play (Space / Alt+Space)"
                                    })
                                    .small()
                                    .primary()
                                    .on_click(cx.listener(|this, _, _, cx| this.toggle_play_pause(cx))),
                            )
                            .child(
                                Button::new("video-skip-fwd")
                                    .icon(IconName::RotateCw)
                                    .tooltip(format!("Forward {skip_secs}s (Alt+Right)"))
                                    .xsmall()
                                    .ghost()
                                    .on_click(cx.listener(|this, _, _, cx| this.skip(true, cx))),
                            )
                            .child(
                                div()
                                    .pl(px(6.))
                                    .text_size(px(12.))
                                    .text_color(c(colors::TEXT_MUTED))
                                    .child(time_label),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(4.))
                            .child(speed_menu)
                            .child(
                                Button::new("video-volume")
                                    .icon(if self.snapshot.muted {
                                        IconName::VolumeX
                                    } else {
                                        IconName::Volume2
                                    })
                                    .label(vol_label)
                                    .tooltip("Volume (click to step, M to mute)")
                                    .xsmall()
                                    .ghost()
                                    .on_click(cx.listener(|this, _, _, cx| this.cycle_volume(cx))),
                            )
                            .child(
                                Button::new("video-insert-ts")
                                    .icon(IconName::Clock)
                                    .label("Timestamp")
                                    .tooltip("Insert current timestamp in essay (Ctrl+Alt+T)")
                                    .xsmall()
                                    .outline()
                                    .on_click(cx.listener(|this, _, window, cx| this.insert_timestamp(window, cx))),
                            )
                            .child(
                                Button::new("video-keep-note")
                                    .icon(IconName::Bookmark)
                                    .label("Note")
                                    .tooltip("Capture a note with this lecture timestamp")
                                    .xsmall()
                                    .ghost()
                                    .on_click(cx.listener(|this, _, window, cx| this.keep_note(window, cx))),
                            ),
                    ),
            );

        // Compact row of lecture timestamp marks (only shown once the user inserts at least one timestamp).
        let marks_bar = (!self.bookmarks.is_empty()).then(|| {
            div()
                .flex_none()
                .px(px(14.))
                .py(px(6.))
                .border_t_1()
                .border_color(c(colors::BORDER))
                .bg(c(colors::APP_BG))
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(6.))
                .child(shell::muted("Marks:"))
                .children(self.bookmarks.iter().enumerate().map(|(ix, mark)| {
                    let secs = mark.secs;
                    Button::new(("video-mark-btn", ix))
                        .label(mark.label.clone())
                        .xsmall()
                        .ghost()
                        .on_click(cx.listener(move |this, _, _, cx| this.seek_to(secs, cx)))
                }))
        });

        let (stage_bounds, room) = (Rc::clone(&self.stage_bounds), Rc::clone(&self.room));
        let stage = div()
            .id("video-stage")
            .flex_1()
            .min_h_0()
            .w_full()
            .relative()
            .bg(if on_paper { c(colors::PANEL) } else { gpui_kit::black() })
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .on_click(cx.listener(|this, _, window, cx| {
                window.focus(&this.focus, cx);
                this.toggle_play_pause(cx);
            }))
            .child(stage_inner)
            .child(canvas(move |bounds, _, _| stage_bounds.set(bounds), |_, _, _, _| ()).absolute().inset_0());
        div()
            .id("video-screen")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(c(colors::APP_BG))
            .on_action(cx.listener(|this, _: &VideoPlayPause, _, cx| this.toggle_play_pause(cx)))
            .on_action(cx.listener(|this, _: &SpaceInVideo, window, cx| {
                // On a button that Tab has reached, Space presses the button.
                if this.focus.is_focused(window) { this.toggle_play_pause(cx) } else { cx.propagate() }
            }))
            .on_action(cx.listener(|this, _: &VideoSkipBack, _, cx| this.skip(false, cx)))
            .on_action(cx.listener(|this, _: &VideoSkipForward, _, cx| this.skip(true, cx)))
            .on_action(cx.listener(|this, _: &InsertVideoTimestamp, window, cx| this.insert_timestamp(window, cx)))
            .on_action(cx.listener(|this, _: &VideoToggleMute, _, cx| this.toggle_mute(cx)))
            .on_action(cx.listener(|this, _: &VideoSlower, _, cx| this.step_rate(false, cx)))
            .on_action(cx.listener(|this, _: &VideoFaster, _, cx| this.step_rate(true, cx)))
            .on_action(cx.listener(|_, _: &VideoToggleAutoPause, window, cx| {
                settings_view::toggle_pause_on_typing(window, cx);
            }))
            .on_action(cx.listener(|_, _: &VideoToggleTimeLinks, window, cx| settings_view::toggle_time_links(window, cx)))
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| {
                if !e.keystroke.modifiers.modified() && e.keystroke.key == "0" {
                    this.seek_to(0.0, cx);
                    cx.stop_propagation();
                }
            }))
            .child(header)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .relative()
                    .flex()
                    .flex_col()
                    .child(canvas(move |bounds, _, _| room.set(bounds), |_, _, _, _| ()).absolute().inset_0())
                    .child(stage)
                    .children(auto_banner),
            )
            .child(controls)
            .children(in_lesson)
            .children(marks_bar)
    }
}

fn format_speed(rate: f64) -> String {
    if (rate - rate.round()).abs() < 0.01 {
        format!("{}×", rate.round() as u32)
    } else {
        let s = format!("{rate:.2}");
        let trimmed = s.trim_end_matches('0').trim_end_matches('.');
        format!("{trimmed}×")
    }
}

#[cfg(test)]
mod tests {
    use super::format_speed;

    #[test]
    fn speed_labels_are_clean() {
        assert_eq!(format_speed(1.0), "1×");
        assert_eq!(format_speed(2.0), "2×");
        assert_eq!(format_speed(1.5), "1.5×");
        assert_eq!(format_speed(0.75), "0.75×");
        assert_eq!(format_speed(1.25), "1.25×");
    }
}
