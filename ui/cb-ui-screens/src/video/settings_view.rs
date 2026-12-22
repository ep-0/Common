//! Shared live `VideoSettings` state and the Settings -> Video page.
//!
//! Mirrors `essay_look.rs`: one global entity follows `CoreEvent::SettingsChanged`, so every open video tab updates
//! immediately when the user adjusts pause/resume timing, rewind step, or playback speed in Settings.

use cb_types::CoreEvent;
use cb_types::settings::{SettingsEdit, SettingsOp, VideoSettings};
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors, px};
use gpui_kit::{
    App, AppContext as _, Context, Entity, FontWeight, Global, IntoElement,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div,
};

use crate::set_status;
use crate::settings::{choice, choices, page_title};
use crate::toggle::Toggle;

/// Resume behavior presets: `(label, auto_resume, resume_delay_ms)`.
const RESUME_MODES: [(&str, bool, u32); 5] = [
    ("Manual", false, 2_500),
    ("1.5 s", true, 1_500),
    ("2.5 s", true, 2_500),
    ("4 s", true, 4_000),
    ("6 s", true, 6_000),
];

/// Rewind-on-resume options in seconds.
const REWIND_OPTIONS: [(&str, u32); 5] = [
    ("Off", 0),
    ("1 s", 1),
    ("2 s", 2),
    ("3 s", 3),
    ("5 s", 5),
];

/// Printable keystrokes needed in a burst before auto-pausing.
const PAUSE_TRIGGERS: [(&str, u32); 3] = [
    ("First keystroke", 1),
    ("After 3 characters", 3),
    ("After 5 characters", 5),
];

/// Skip back/forward step in seconds.
const SKIP_STEPS: [(&str, u32); 3] = [("5 s", 5), ("10 s", 10), ("15 s", 15)];

/// Default playback speeds offered for lectures.
const SPEEDS: [(&str, f32); 6] = [
    ("0.75×", 0.75),
    ("1×", 1.0),
    ("1.25×", 1.25),
    ("1.5×", 1.5),
    ("1.75×", 1.75),
    ("2×", 2.0),
];

struct SharedState {
    settings: VideoSettings,
}

struct Shared(Entity<SharedState>);
impl Global for Shared {}

/// Begins following `CoreEvent::SettingsChanged` for video settings. Call once from `cb_ui_screens::register`.
pub fn init(cx: &mut App) {
    let entity = cx.new(|cx: &mut Context<SharedState>| {
        cb_ui_kit::events::subscribe(cx, |s: &mut SharedState, ev, cx| {
            if let CoreEvent::SettingsChanged(settings) = ev
                && s.settings != settings.video
            {
                s.settings = settings.video.clone();
                cx.notify();
            }
        })
        .detach();
        let pending = cb_ui_kit::core(cx).settings();
        cx.spawn(async move |this, cx| {
            if let Ok(settings) = pending.await {
                this.update(cx, |s: &mut SharedState, cx| {
                    if s.settings != settings.video {
                        s.settings = settings.video;
                        cx.notify();
                    }
                })
                .ok();
            }
        })
        .detach();
        SharedState {
            settings: VideoSettings::default(),
        }
    });
    cx.set_global(Shared(entity));
}

/// The current `VideoSettings` (falls back to defaults if called in a test before `init`).
pub fn current(cx: &App) -> VideoSettings {
    cx.try_global::<Shared>()
        .map(|s| s.0.read(cx).settings.clone())
        .unwrap_or_default()
}

/// Redraws a view whenever `VideoSettings` changes.
pub fn observe<T: 'static>(cx: &mut Context<T>) -> Option<Subscription> {
    let entity = cx.try_global::<Shared>()?.0.clone();
    Some(cx.observe(&entity, |_, _, cx| cx.notify()))
}

/// Toggles `/video/pause_on_typing` immediately and saves it.
pub fn toggle_pause_on_typing(window: &mut Window, cx: &mut App) {
    let says = ("Video will pause automatically while you type", "Auto-pause while typing turned off");
    flip("/video/pause_on_typing", |s| &mut s.pause_on_typing, says, window, cx);
}

/// The same for `/video/time_links`. What has a time already keeps it.
pub fn toggle_time_links(window: &mut Window, cx: &mut App) {
    let says = ("What you begin to write will get its time in the video", "Time links turned off. Those you have stay");
    flip("/video/time_links", |s| &mut s.time_links, says, window, cx);
}

/// Turns the setting at `pointer` on or off, and says which of the two.
fn flip(
    pointer: &str,
    setting: fn(&mut VideoSettings) -> &mut bool,
    (on, off): (&'static str, &'static str),
    window: &mut Window,
    cx: &mut App,
) {
    let next = !*setting(&mut current(cx));
    if let Some(shared) = cx.try_global::<Shared>().map(|s| s.0.clone()) {
        shared.update(cx, |s, cx| {
            *setting(&mut s.settings) = next;
            cx.notify();
        });
    }
    set_status(window, cx, if next { on } else { off });
    let saved = cb_ui_kit::core(cx).update_settings(SettingsEdit::set(pointer, next.into()));
    window
        .spawn(cx, async move |cx| {
            if let Err(e) = saved.await {
                cx.update(|window, cx| set_status(window, cx, format!("Couldn't save the setting: {}", e.title)))
                    .ok();
            }
        })
        .detach();
}

/// Settings -> Video page.
pub struct VideoSettingsPage {
    shared: Option<Entity<SharedState>>,
    pub pause_on_typing: Entity<Toggle>,
    pub pause_on_capture: Entity<Toggle>,
    pub time_links: Entity<Toggle>,
    _sub: Option<Subscription>,
}

impl VideoSettingsPage {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let shared = cx.try_global::<Shared>().map(|s| s.0.clone());
        let sub = shared.as_ref().map(|e| cx.observe(e, |_, _, cx| cx.notify()));
        Self {
            shared,
            pause_on_typing: cx.new(|cx| {
                Toggle::new(
                    "Pause video while typing notes",
                    "Pauses the lecture when you start typing in an essay, note, or dialogue.",
                    "/video/pause_on_typing",
                    |s| s.video.pause_on_typing,
                    cx,
                )
            }),
            pause_on_capture: cx.new(|cx| {
                Toggle::new(
                    "Pause when Quick Capture opens",
                    "Pauses playback as soon as you open Capture (Ctrl+J) to jot a note.",
                    "/video/pause_on_capture",
                    |s| s.video.pause_on_capture,
                    cx,
                )
            }),
            time_links: cx.new(|cx| {
                Toggle::new(
                    "Link what you write to the time in the video",
                    "Each paragraph you begin while a video is open gets its time in the right margin. Click the time to watch from there.",
                    "/video/time_links",
                    |s| s.video.time_links,
                    cx,
                )
            }),
            _sub: sub,
        }
    }

    fn save(&mut self, edit: SettingsEdit, window: &mut Window, cx: &mut Context<Self>) {
        let saved = cb_ui_kit::core(cx).update_settings(edit);
        cx.spawn_in(window, async move |this, cx| {
            let saved = saved.await;
            this.update_in(cx, |this, window, cx| match saved {
                Ok(s) => {
                    if let Some(shared) = &this.shared {
                        shared.update(cx, |st, cx| {
                            st.settings = s.video.clone();
                            cx.notify();
                        });
                    }
                    cx.notify();
                }
                Err(e) => set_status(window, cx, format!("Couldn't save the setting: {}", e.title)),
            })
            .ok();
        })
        .detach();
    }
}

impl Render for VideoSettingsPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = current(cx);

        let resume_opts: Vec<_> = RESUME_MODES
            .into_iter()
            .map(|(label, auto, delay)| {
                let selected = if !auto {
                    !now.auto_resume
                } else {
                    now.auto_resume && now.resume_delay_ms == delay
                };
                choice(label, "Resume after typing", selected).on_click(cx.listener(move |s, _, window, cx| {
                    let edit = if auto {
                        SettingsEdit::set("/video/auto_resume", true.into()).then(SettingsOp::Set {
                            pointer: "/video/resume_delay_ms".into(),
                            value: delay.into(),
                        })
                    } else {
                        SettingsEdit::set("/video/auto_resume", false.into())
                    };
                    s.save(edit, window, cx);
                }))
            })
            .collect();

        let rewind_opts: Vec<_> = REWIND_OPTIONS
            .into_iter()
            .map(|(label, secs)| {
                choice(label, "Rewind on resume", now.rewind_on_resume_secs == secs).on_click(cx.listener(
                    move |s, _, window, cx| {
                        s.save(SettingsEdit::set("/video/rewind_on_resume_secs", secs.into()), window, cx);
                    },
                ))
            })
            .collect();

        let trigger_opts: Vec<_> = PAUSE_TRIGGERS
            .into_iter()
            .map(|(label, chars)| {
                choice(label, "Pause trigger", now.pause_after_chars == chars).on_click(cx.listener(
                    move |s, _, window, cx| {
                        s.save(SettingsEdit::set("/video/pause_after_chars", chars.into()), window, cx);
                    },
                ))
            })
            .collect();

        let skip_opts: Vec<_> = SKIP_STEPS
            .into_iter()
            .map(|(label, secs)| {
                choice(label, "Skip step", now.skip_secs == secs).on_click(cx.listener(move |s, _, window, cx| {
                    s.save(SettingsEdit::set("/video/skip_secs", secs.into()), window, cx);
                }))
            })
            .collect();

        let speed_opts: Vec<_> = SPEEDS
            .into_iter()
            .map(|(label, speed)| {
                choice(label, "Default playback speed", (now.default_speed - speed).abs() < 0.01).on_click(
                    cx.listener(move |s, _, window, cx| {
                        let val = speed.to_string().parse::<f64>().unwrap_or(1.0);
                        s.save(SettingsEdit::set("/video/default_speed", val.into()), window, cx);
                    }),
                )
            })
            .collect();

        let shortcuts = [
            ("Alt + Space", "Play or pause the video without leaving your notes"),
            ("Alt + Left / Right", "Skip back or forward without leaving your notes"),
            ("Ctrl + Alt + T", "Insert the current timestamp into your essay"),
            ("Ctrl + Alt + V", "Open a video file beside your notes"),
            ("Ctrl + Alt + Y", "Open a YouTube video beside your notes"),
        ];

        div()
            .flex()
            .flex_col()
            .gap(px(22.))
            .child(page_title("Video"))
            .child(shell::muted(
                "Watch lectures beside your essays and notes. A video you pause by hand stays paused until you press Play.",
            ))
            .child(self.pause_on_typing.clone())
            .child(self.pause_on_capture.clone())
            .child(self.time_links.clone())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(choices("Resume after typing", resume_opts))
                    .child(shell::muted(
                        "How long to wait after your last keystroke before resuming. Choose Manual to pause while typing and resume yourself.",
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(choices("Rewind on resume", rewind_opts))
                    .child(shell::muted(
                        "Steps back slightly when playback resumes automatically so you don't miss the start of a sentence.",
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(choices("Pause trigger", trigger_opts))
                    .child(shell::muted(
                        "Wait for a few characters if you don't want accidental single key taps to interrupt playback.",
                    )),
            )
            .child(choices("Skip step", skip_opts))
            .child(choices("Default playback speed", speed_opts))
            .child(
                shell::card()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(c(colors::TEXT_STRONG))
                            .child("Shortcuts while taking notes"),
                    )
                    .children(shortcuts.into_iter().map(|(keys, desc)| {
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .justify_between()
                            .gap(px(12.))
                            .child(div().text_color(c(colors::TEXT_NAV)).child(desc))
                            .child(
                                div()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(c(colors::TEXT_STRONG))
                                    .child(keys),
                            )
                    })),
            )
    }
}
