//! Pure state machine for lecture auto-pause and auto-resume while taking notes, plus timestamp formatting.
//!
//! Kept completely independent of GPUI and Windows APIs so every edge case can be tested deterministically.

use cb_types::settings::VideoSettings;

/// Gap after which a partial typing burst resets when `pause_after_chars > 1`.
const BURST_WINDOW_MS: u64 = 2_000;

/// What the user or the auto-pause logic currently intends for playback.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PlaybackIntent {
    /// Paused by the user (or freshly opened before pressing Play). Typing never auto-resumes this state.
    ManuallyPaused,
    /// Actively playing.
    Playing,
    /// Paused automatically because the user began typing in another pane or Quick Capture.
    AutoPaused {
        /// Playback position (seconds) when the automatic pause happened (or where the user last seeked).
        paused_at_secs: f64,
        /// Monotonic timestamp (milliseconds) of the most recent typing activity.
        last_typed_ms: u64,
    },
}

/// Command the state machine asks the video player to execute.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AutoPauseAction {
    None,
    Play,
    Pause,
    /// Resume after an automatic pause, optionally rewinding slightly so the speaker's sentence is not missed.
    Resume { seek_to: Option<f64> },
}

/// Tracks whether playback was paused by the user or automatically by typing, and decides when to pause or resume.
#[derive(Clone, Debug)]
pub struct AutoPauseMachine {
    intent: PlaybackIntent,
    burst_count: u32,
    burst_last_ms: Option<u64>,
    /// Where it last went on by itself. The next rewind stops there: otherwise every short pause in the typing would
    /// send the lecture further back.
    resumed_from: Option<f64>,
}

impl Default for AutoPauseMachine {
    fn default() -> Self {
        Self::new()
    }
}

impl AutoPauseMachine {
    pub fn new() -> Self {
        Self {
            intent: PlaybackIntent::ManuallyPaused,
            burst_count: 0,
            burst_last_ms: None,
            resumed_from: None,
        }
    }

    pub fn intent(&self) -> PlaybackIntent {
        self.intent
    }

    pub fn is_auto_paused(&self) -> bool {
        matches!(self.intent, PlaybackIntent::AutoPaused { .. })
    }

    pub fn is_playing(&self) -> bool {
        matches!(self.intent, PlaybackIntent::Playing)
    }

    /// User explicitly pressed Play (or clicked the video to resume).
    pub fn on_user_play(&mut self) -> AutoPauseAction {
        self.reset_burst();
        self.resumed_from = None;
        self.intent = PlaybackIntent::Playing;
        AutoPauseAction::Play
    }

    /// User explicitly pressed Pause, or clicked "Keep paused" while auto-paused.
    pub fn on_user_pause(&mut self) -> AutoPauseAction {
        self.reset_burst();
        self.resumed_from = None;
        let was_playing = matches!(self.intent, PlaybackIntent::Playing);
        self.intent = PlaybackIntent::ManuallyPaused;
        if was_playing {
            AutoPauseAction::Pause
        } else {
            AutoPauseAction::None
        }
    }

    /// User toggled Play/Pause (Space, Alt+Space, or clicking the stage).
    pub fn on_user_toggle(&mut self) -> AutoPauseAction {
        match self.intent {
            PlaybackIntent::Playing => self.on_user_pause(),
            PlaybackIntent::ManuallyPaused | PlaybackIntent::AutoPaused { .. } => self.on_user_play(),
        }
    }

    /// User seeked to a new position: if auto-paused, update the rewind anchor so resuming starts from the chosen spot.
    pub fn on_user_seek(&mut self, pos_secs: f64) {
        self.resumed_from = None;
        if let PlaybackIntent::AutoPaused { paused_at_secs, .. } = &mut self.intent {
            *paused_at_secs = pos_secs.max(0.0);
        }
    }

    /// The video reached its end.
    pub fn on_media_ended(&mut self) {
        self.reset_burst();
        self.resumed_from = None;
        self.intent = PlaybackIntent::ManuallyPaused;
    }

    /// A typing keystroke arrived in another pane (or Quick Capture when `in_capture` is true).
    pub fn on_typing(
        &mut self,
        now_ms: u64,
        current_pos_secs: f64,
        in_capture: bool,
        settings: &VideoSettings,
    ) -> AutoPauseAction {
        if !settings.pause_on_typing {
            return AutoPauseAction::None;
        }
        if in_capture && !settings.pause_on_capture {
            return AutoPauseAction::None;
        }
        match self.intent {
            PlaybackIntent::ManuallyPaused => AutoPauseAction::None,
            PlaybackIntent::AutoPaused { paused_at_secs, .. } => {
                // Keep extending the quiet timer while the user is still typing.
                self.intent = PlaybackIntent::AutoPaused {
                    paused_at_secs,
                    last_typed_ms: now_ms,
                };
                AutoPauseAction::None
            }
            PlaybackIntent::Playing => {
                let fresh_burst = self
                    .burst_last_ms
                    .is_none_or(|prev| now_ms.saturating_sub(prev) > BURST_WINDOW_MS);
                if fresh_burst {
                    self.burst_count = 1;
                } else {
                    self.burst_count = self.burst_count.saturating_add(1);
                }
                self.burst_last_ms = Some(now_ms);

                let needed = settings.pause_after_chars.max(1);
                if self.burst_count >= needed {
                    self.reset_burst();
                    self.intent = PlaybackIntent::AutoPaused {
                        paused_at_secs: current_pos_secs.max(0.0),
                        last_typed_ms: now_ms,
                    };
                    AutoPauseAction::Pause
                } else {
                    AutoPauseAction::None
                }
            }
        }
    }

    /// Quick Capture (Ctrl+J) just opened over the workspace.
    pub fn on_capture_opened(
        &mut self,
        now_ms: u64,
        current_pos_secs: f64,
        settings: &VideoSettings,
    ) -> AutoPauseAction {
        if !settings.pause_on_typing || !settings.pause_on_capture {
            return AutoPauseAction::None;
        }
        if matches!(self.intent, PlaybackIntent::Playing) {
            self.reset_burst();
            self.intent = PlaybackIntent::AutoPaused {
                paused_at_secs: current_pos_secs.max(0.0),
                last_typed_ms: now_ms,
            };
            AutoPauseAction::Pause
        } else {
            AutoPauseAction::None
        }
    }

    /// The quiet delay begins anew without anything typed: the capture box is open, and its first word is still to come.
    pub fn hold(&mut self, now_ms: u64) {
        if let PlaybackIntent::AutoPaused { last_typed_ms, .. } = &mut self.intent {
            *last_typed_ms = now_ms;
        }
    }

    /// Called periodically to check whether the quiet delay has elapsed and playback should resume.
    pub fn on_tick(&mut self, now_ms: u64, settings: &VideoSettings) -> AutoPauseAction {
        if !settings.auto_resume {
            return AutoPauseAction::None;
        }
        let PlaybackIntent::AutoPaused {
            paused_at_secs,
            last_typed_ms,
        } = self.intent
        else {
            return AutoPauseAction::None;
        };
        let elapsed = now_ms.saturating_sub(last_typed_ms);
        if elapsed < u64::from(settings.resume_delay_ms) {
            return AutoPauseAction::None;
        }
        let seek_to = (settings.rewind_on_resume_secs > 0).then(|| {
            let earliest = self.resumed_from.filter(|from| *from <= paused_at_secs).unwrap_or(0.0);
            (paused_at_secs - f64::from(settings.rewind_on_resume_secs)).max(earliest)
        });
        self.resumed_from = Some(seek_to.unwrap_or(paused_at_secs));
        self.intent = PlaybackIntent::Playing;
        AutoPauseAction::Resume { seek_to }
    }

    /// Milliseconds remaining before auto-resume fires, if currently auto-paused with auto-resume enabled.
    pub fn resume_countdown_ms(&self, now_ms: u64, settings: &VideoSettings) -> Option<u64> {
        if !settings.auto_resume {
            return None;
        }
        let PlaybackIntent::AutoPaused { last_typed_ms, .. } = self.intent else {
            return None;
        };
        let delay = u64::from(settings.resume_delay_ms);
        let elapsed = now_ms.saturating_sub(last_typed_ms);
        Some(delay.saturating_sub(elapsed))
    }

    fn reset_burst(&mut self) {
        self.burst_count = 0;
        self.burst_last_ms = None;
    }
}

/// Formats seconds as `m:ss` (under an hour) or `h:mm:ss`.
pub fn format_timestamp(secs: f64) -> String {
    if !secs.is_finite() || secs <= 0.0 {
        return "0:00".to_owned();
    }
    let total = secs.floor() as u64;
    let hours = total / 3600;
    let mins = (total % 3600) / 60;
    let s = total % 60;
    if hours > 0 {
        format!("{hours}:{mins:02}:{s:02}")
    } else {
        format!("{mins}:{s:02}")
    }
}

/// Formats a timestamp tag for inserting into lecture notes: `[14:22] `.
pub fn format_timestamp_tag(secs: f64) -> String {
    format!("[{}] ", format_timestamp(secs))
}

/// Parses `m:ss`, `h:mm:ss`, `[m:ss]`, or `[h:mm:ss]` into seconds.
pub fn parse_timestamp(input: &str) -> Option<f64> {
    let trimmed = input.trim().trim_start_matches('[').trim_end_matches(']').trim();
    let parts: Vec<&str> = trimmed.split(':').collect();
    match parts.as_slice() {
        [m, s] => {
            let mins: u64 = m.parse().ok()?;
            let secs: u64 = s.parse().ok()?;
            if secs >= 60 {
                return None;
            }
            Some(mins.checked_mul(60)?.checked_add(secs)? as f64)
        }
        [h, m, s] => {
            let hours: u64 = h.parse().ok()?;
            let mins: u64 = m.parse().ok()?;
            let secs: u64 = s.parse().ok()?;
            if mins >= 60 || secs >= 60 {
                return None;
            }
            Some(hours.checked_mul(3600)?.checked_add(mins * 60 + secs)? as f64)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn defaults() -> VideoSettings {
        VideoSettings::default()
    }

    #[test]
    fn typing_pauses_immediately_and_resumes_with_rewind() {
        let s = defaults();
        let mut m = AutoPauseMachine::new();
        assert_eq!(m.on_user_play(), AutoPauseAction::Play);
        assert!(m.is_playing());

        // First keystroke pauses immediately (pause_after_chars = 1).
        assert_eq!(m.on_typing(1_000, 42.5, false, &s), AutoPauseAction::Pause);
        assert!(m.is_auto_paused());

        // Still typing at 2.5s extends the quiet window.
        assert_eq!(m.on_typing(2_500, 42.5, false, &s), AutoPauseAction::None);
        assert_eq!(m.on_tick(4_000, &s), AutoPauseAction::None);
        assert_eq!(m.resume_countdown_ms(4_000, &s), Some(1_000));

        // After 2.5s of quiet (at 5_000ms), resumes rewound by 2 seconds.
        assert_eq!(
            m.on_tick(5_000, &s),
            AutoPauseAction::Resume { seek_to: Some(40.5) }
        );
        assert!(m.is_playing());
    }

    #[test]
    fn rewind_clamps_to_zero_near_start_of_video() {
        let s = VideoSettings {
            rewind_on_resume_secs: 5,
            resume_delay_ms: 1_000,
            ..defaults()
        };
        let mut m = AutoPauseMachine::new();
        m.on_user_play();
        assert_eq!(m.on_typing(100, 1.5, false, &s), AutoPauseAction::Pause);
        assert_eq!(
            m.on_tick(1_200, &s),
            AutoPauseAction::Resume { seek_to: Some(0.0) }
        );
    }

    #[test]
    fn short_pauses_in_the_typing_do_not_wind_the_lecture_back() {
        let s = defaults();
        let mut m = AutoPauseMachine::new();
        m.on_user_play();
        // Three seconds between the phrases: it plays for half a second each time.
        let (mut at, mut now) = (100.0, 1_000);
        for _ in 0..20 {
            assert_eq!(m.on_typing(now, at, false, &s), AutoPauseAction::Pause);
            let AutoPauseAction::Resume { seek_to: Some(from) } = m.on_tick(now + 2_500, &s) else { panic!("it goes on") };
            assert!(from >= 98.0, "back to {from}");
            (at, now) = (from + 0.5, now + 3_000);
        }
        // After a while of listening it steps back as far as was asked for, and a jump by hand forgets the last start.
        m.on_typing(now, 150.0, false, &s);
        assert_eq!(m.on_tick(now + 2_500, &s), AutoPauseAction::Resume { seek_to: Some(148.0) });
        m.on_user_seek(148.5);
        m.on_typing(now + 3_000, 148.75, false, &s);
        assert_eq!(m.on_tick(now + 5_500, &s), AutoPauseAction::Resume { seek_to: Some(146.75) });
    }

    #[test]
    fn it_waits_as_long_as_it_is_held() {
        let s = defaults();
        let mut m = AutoPauseMachine::new();
        m.hold(500);
        assert_eq!(m.intent(), PlaybackIntent::ManuallyPaused);
        m.on_user_play();
        assert_eq!(m.on_capture_opened(1_000, 12.0, &s), AutoPauseAction::Pause);
        m.hold(9_000);
        assert_eq!(m.on_tick(9_100, &s), AutoPauseAction::None);
        assert_eq!(m.on_tick(11_500, &s), AutoPauseAction::Resume { seek_to: Some(10.0) });
    }

    #[test]
    fn manually_paused_video_never_auto_resumes() {
        let s = defaults();
        let mut m = AutoPauseMachine::new();
        m.on_user_play();
        assert_eq!(m.on_user_pause(), AutoPauseAction::Pause);

        assert_eq!(m.on_typing(1_000, 20.0, false, &s), AutoPauseAction::None);
        assert_eq!(m.on_tick(10_000, &s), AutoPauseAction::None);
        assert_eq!(m.intent(), PlaybackIntent::ManuallyPaused);
    }

    #[test]
    fn keep_paused_cancels_auto_resume() {
        let s = defaults();
        let mut m = AutoPauseMachine::new();
        m.on_user_play();
        assert_eq!(m.on_typing(1_000, 30.0, false, &s), AutoPauseAction::Pause);
        assert_eq!(m.on_user_pause(), AutoPauseAction::None);
        assert_eq!(m.on_tick(10_000, &s), AutoPauseAction::None);
        assert_eq!(m.intent(), PlaybackIntent::ManuallyPaused);
    }

    #[test]
    fn manual_resume_mode_pauses_but_waits_for_user() {
        let s = VideoSettings {
            auto_resume: false,
            ..defaults()
        };
        let mut m = AutoPauseMachine::new();
        m.on_user_play();
        assert_eq!(m.on_typing(1_000, 30.0, false, &s), AutoPauseAction::Pause);
        assert_eq!(m.resume_countdown_ms(1_500, &s), None);
        assert_eq!(m.on_tick(60_000, &s), AutoPauseAction::None);
        assert!(m.is_auto_paused());
        assert_eq!(m.on_user_toggle(), AutoPauseAction::Play);
        assert!(m.is_playing());
    }

    #[test]
    fn pause_after_chars_ignores_isolated_taps_and_pauses_on_burst() {
        let s = VideoSettings {
            pause_after_chars: 3,
            ..defaults()
        };
        let mut m = AutoPauseMachine::new();
        m.on_user_play();

        // Single stray keystroke, then long gap -> resets burst.
        assert_eq!(m.on_typing(1_000, 10.0, false, &s), AutoPauseAction::None);
        assert_eq!(m.on_typing(4_000, 13.0, false, &s), AutoPauseAction::None);
        assert_eq!(m.on_typing(4_200, 13.2, false, &s), AutoPauseAction::None);
        // Third character within burst window triggers pause.
        assert_eq!(m.on_typing(4_400, 13.4, false, &s), AutoPauseAction::Pause);
    }

    #[test]
    fn capture_setting_is_respected() {
        let off = VideoSettings {
            pause_on_capture: false,
            ..defaults()
        };
        let mut m = AutoPauseMachine::new();
        m.on_user_play();
        assert_eq!(m.on_capture_opened(1_000, 12.0, &off), AutoPauseAction::None);
        assert_eq!(m.on_typing(1_100, 12.1, true, &off), AutoPauseAction::None);

        let on = defaults();
        assert_eq!(m.on_capture_opened(1_200, 12.2, &on), AutoPauseAction::Pause);
    }

    #[test]
    fn seek_while_auto_paused_updates_rewind_anchor() {
        let s = VideoSettings {
            rewind_on_resume_secs: 2,
            resume_delay_ms: 1_000,
            ..defaults()
        };
        let mut m = AutoPauseMachine::new();
        m.on_user_play();
        m.on_typing(1_000, 10.0, false, &s);
        m.on_user_seek(100.0);
        assert_eq!(
            m.on_tick(2_100, &s),
            AutoPauseAction::Resume { seek_to: Some(98.0) }
        );
    }

    #[test]
    fn disabled_pause_on_typing_does_nothing() {
        let s = VideoSettings {
            pause_on_typing: false,
            ..defaults()
        };
        let mut m = AutoPauseMachine::new();
        m.on_user_play();
        assert_eq!(m.on_typing(1_000, 20.0, false, &s), AutoPauseAction::None);
        assert_eq!(m.on_capture_opened(1_100, 20.1, &s), AutoPauseAction::None);
        assert!(m.is_playing());
    }

    #[test]
    fn timestamps_format_and_parse_cleanly() {
        assert_eq!(format_timestamp(-3.0), "0:00");
        assert_eq!(format_timestamp(f64::NAN), "0:00");
        assert_eq!(format_timestamp(0.0), "0:00");
        assert_eq!(format_timestamp(65.9), "1:05");
        assert_eq!(format_timestamp(3661.0), "1:01:01");
        assert_eq!(format_timestamp_tag(862.4), "[14:22] ");

        assert_eq!(parse_timestamp("0:00"), Some(0.0));
        assert_eq!(parse_timestamp("14:22"), Some(862.0));
        assert_eq!(parse_timestamp("[1:04:15]"), Some(3855.0));
        assert_eq!(parse_timestamp("1:75"), None);
        assert_eq!(parse_timestamp("not a time"), None);
        assert_eq!(parse_timestamp("400000000000000000:12"), None);
    }
}
