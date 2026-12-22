//! Settings (studio-ui.md §4.8): Appearance (theme, text size), Writing (spell check, the folder for essays, the capture
//! shortcut), Local AI (is it running, what goes online; the models and their speed behind "Details"), Backups
//! (`backups.rs`) and About (licenses). Every change is saved as it is made.

use cb_types::settings::{SettingsEdit, ThemeChoice, UiSettings};
use cb_types::{CalibrationResult, CoreEvent, HostState, ModelStatus, SystemStatus};
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors, px};
use cb_ui_kit::workspace::{Workspace, WorkspaceEvent};
use gpui_kit::assets::IconName;
use gpui_kit::component::{Disableable as _, Sizable as _};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{
    AppContext as _, Context, Entity, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Render, Role,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window, div,
};

use crate::anywhere::ShortcutPicker;
use crate::backups::BackupsPage;
use crate::meaning::Meaning;
use crate::essay_look::EssayLookPage;
use crate::essays_folder::EssaysFolderPicker;
use crate::online::Online;
use crate::citing::CitationStyle;
use crate::set_status;
use crate::toggle::Toggle;
use crate::video::settings_view::VideoSettingsPage;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Appearance,
    Writing,
    Video,
    LocalAi,
    Backups,
    About,
}

/// The text sizes offered, as `ui.ui_scale`.
const TEXT_SIZES: [(&str, f32); 4] = [("Small", 0.9), ("Normal", 1.0), ("Large", 1.15), ("Larger", 1.3)];

pub struct SettingsScreen {
    pub page: Page,
    /// The saved look; `None` until it is loaded.
    pub ui: Option<UiSettings>,
    pub models: Vec<ModelStatus>,
    pub status: Option<SystemStatus>,
    pub calibration: Option<CalibrationResult>,
    calibrating: bool,
    details: bool,
    pub backups: Entity<BackupsPage>,
    /// Local AI: notes wait while the PC is busy.
    pub pause: Entity<Toggle>,
    /// Local AI: the extra model that matches notes by meaning.
    pub meaning: Entity<Meaning>,
    /// Writing: the shortcut that opens the capture box over any program.
    pub shortcut: Entity<ShortcutPicker>,
    pub essays_folder: Entity<EssaysFolderPicker>,
    /// Writing: font, size and width of essays, and what typing does.
    pub essay_look: Entity<EssayLookPage>,
    online: Entity<Online>,
    /// The model that is being downloaded: how much of it is here, in percent.
    pub downloading: Option<u64>,
    /// What went wrong with that.
    download_failed: Option<String>,
    _download: Option<Task<()>>,
    /// Writing: how footnotes and the bibliography are written.
    pub citations: Entity<CitationStyle>,
    /// Writing: the note to come back to on the welcome page.
    pub earlier: Entity<Toggle>,
    /// Video: lecture playback and auto-pause while typing.
    pub video: Entity<VideoSettingsPage>,
    _subs: Vec<Subscription>,
}

impl SettingsScreen {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut subs = vec![cb_ui_kit::events::subscribe(cx, |this: &mut SettingsScreen, ev, cx| {
            match ev {
                CoreEvent::SettingsChanged(s) => this.ui = Some(s.ui.clone()),
                CoreEvent::System(s) => this.status = Some(s.clone()),
                _ => return,
            }
            cx.notify();
        })];
        if let Some(ws) = Workspace::global(cx) {
            subs.push(cx.subscribe(&ws, |this, _, ev, cx| match ev {
                WorkspaceEvent::ShowLocalAi => {
                    this.page = Page::LocalAi;
                    cx.notify();
                }
                WorkspaceEvent::ShowBackups => {
                    this.page = Page::Backups;
                    cx.notify();
                }
                WorkspaceEvent::ShowVideo => {
                    this.page = Page::Video;
                    cx.notify();
                }
                WorkspaceEvent::TypingActivity { .. }
                | WorkspaceEvent::CaptureOpened
                | WorkspaceEvent::VideoRemote(_)
                | WorkspaceEvent::YouTubeAt { .. } => {}
            }));
        }
        let pending = cb_ui_kit::core(cx).settings();
        cx.spawn(async move |this, cx| {
            if let Ok(s) = pending.await {
                this.update(cx, |this, cx| {
                    this.ui = Some(s.ui);
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
        let mut s = SettingsScreen {
            page: Page::Appearance,
            ui: None,
            models: Vec::new(),
            status: None,
            calibration: None,
            calibrating: false,
            details: false,
            backups: cx.new(BackupsPage::new),
            pause: cx.new(|cx| {
                Toggle::new(
                    "Pause when the PC is busy",
                    "New notes wait while it runs on battery, or while a game or film fills the screen.",
                    "/enrichment/pause_when_busy",
                    |s| s.enrichment.pause_when_busy,
                    cx,
                )
            }),
            meaning: Meaning::shared(cx),
            shortcut: cx.new(ShortcutPicker::new),
            essays_folder: cx.new(EssaysFolderPicker::new),
            essay_look: cx.new(EssayLookPage::new),
            online: cx.new(|cx| Online::new(true, cx)),
            downloading: None,
            download_failed: None,
            _download: None,
            citations: cx.new(CitationStyle::new),
            earlier: cx.new(|cx| {
                Toggle::new(
                    "Show an earlier note when nothing is open",
                    "One a day, from more than two weeks ago.",
                    "/ui/earlier_note",
                    |s| s.ui.earlier_note,
                    cx,
                )
            }),
            video: cx.new(VideoSettingsPage::new),
            _subs: subs,
        };
        s.reload(cx);
        s
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        self.meaning.update(cx, |m, cx| m.look(cx));
        let core = cb_ui_kit::core(cx);
        let (inv, st) = (core.model_inventory(), core.system_status());
        cx.spawn(async move |this, cx| {
            let models = inv.await.unwrap_or_default();
            let status = st.await.ok();
            this.update(cx, |s, cx| {
                s.models = models;
                s.status = status;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Saves a change; the look follows when the core confirms it (`CoreEvent::SettingsChanged`).
    fn save(&mut self, edit: SettingsEdit, window: &mut Window, cx: &mut Context<Self>) {
        let pending = cb_ui_kit::core(cx).update_settings(edit);
        cx.spawn_in(window, async move |this, cx| {
            let r = pending.await;
            this.update_in(cx, |s, window, cx| {
                match r {
                    Ok(new) => s.ui = Some(new.ui.clone()),
                    Err(e) => set_status(window, cx, format!("Couldn't save the setting: {}", e.title)),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn set_theme(&mut self, theme: ThemeChoice, window: &mut Window, cx: &mut Context<Self>) {
        let value = match theme {
            ThemeChoice::Dark => "dark",
            ThemeChoice::Light => "light",
            ThemeChoice::System => "system",
        };
        self.save(SettingsEdit::set("/ui/theme", value.into()), window, cx);
    }

    pub fn set_text_size(&mut self, scale: f32, window: &mut Window, cx: &mut Context<Self>) {
        // Through a string, so 1.15 is stored as 1.15 and not as its nearest f32.
        let value = scale.to_string().parse::<f64>().unwrap_or(1.0);
        self.save(SettingsEdit::set("/ui/ui_scale", value.into()), window, cx);
    }

    /// Downloads the model the AI needs here. What has arrived is kept if that is cut off.
    pub fn download(&mut self, model: String, cx: &mut Context<Self>) {
        if self.downloading.is_some() {
            return;
        }
        self.downloading = Some(0);
        self.download_failed = None;
        cx.notify();
        let progress = cb_ui_kit::core(cx).pull_model(model);
        self._download = Some(cx.spawn(async move |this, cx| {
            let mut failed = Some("The download stopped. Try again to go on with it.".to_string());
            while let Some(p) = progress.next().await {
                if p.done {
                    failed = p.error;
                    break;
                }
                // The small files that come with it would make the number jump.
                let Some(percent) = (p.total > 100_000_000).then(|| p.completed * 100 / p.total) else { continue };
                let shown = this.update(cx, |s, cx| {
                    s.downloading = Some(percent);
                    cx.notify();
                });
                if shown.is_err() {
                    return;
                }
            }
            this.update(cx, |s, cx| {
                s.downloading = None;
                s.download_failed = failed;
                s.reload(cx);
                cx.notify();
            })
            .ok();
        }));
    }

    pub fn recalibrate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.calibrating {
            return;
        }
        self.calibrating = true;
        set_status(window, cx, "Measuring…");
        let p = cb_ui_kit::core(cx).calibrate();
        cx.spawn_in(window, async move |this, cx| {
            let r = p.await;
            this.update_in(cx, |s, window, cx| {
                s.calibrating = false;
                match r {
                    Ok(c) => {
                        set_status(window, cx, "Measured");
                        s.calibration = Some(c);
                    }
                    Err(e) => set_status(window, cx, format!("Couldn't measure: {}", e.title)),
                }
                s.reload(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn render_appearance(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = self.ui.clone().unwrap_or_default();
        let themes = [(ThemeChoice::Dark, "Dark"), (ThemeChoice::Light, "Light"), (ThemeChoice::System, "Match Windows")]
            .into_iter()
            .map(|(t, label)| {
                choice(label, "Theme", ui.theme == t)
                    .on_click(cx.listener(move |s, _, window, cx| s.set_theme(t, window, cx)))
            });
        let themes: Vec<_> = themes.collect();
        let sizes = TEXT_SIZES.into_iter().map(|(label, scale)| {
            choice(label, "Text size", (ui.ui_scale - scale).abs() < 0.01)
                .on_click(cx.listener(move |s, _, window, cx| s.set_text_size(scale, window, cx)))
        });
        let sizes: Vec<_> = sizes.collect();
        div()
            .flex()
            .flex_col()
            .gap(px(22.))
            .child(page_title("Appearance"))
            .child(choices("Theme", themes))
            .child(choices("Text size", sizes))
    }

    fn render_writing(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let now = crate::spelling::is_on(cx);
        let spelling = [(true, "On"), (false, "Off")].into_iter().map(|(on, label)| {
            choice(label, "Spell check", now == on).on_click(cx.listener(move |_, _, window, cx| {
                crate::spelling::set(on, window, cx);
                cx.notify();
            }))
        });
        let spelling: Vec<_> = spelling.collect();
        div().flex().flex_col().gap(px(22.))
            .child(page_title("Writing"))
            .child(self.essay_look.clone())
            .child(choices("Spell check", spelling))
            .child(self.citations.clone())
            .child(self.essays_folder.clone())
            .child(self.shortcut.clone())
            .child(self.earlier.clone())
    }

    fn render_local_ai(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let missing = self.status.as_ref().and_then(|s| s.missing_model.clone());
        let (line, detail) = match self.status.as_ref().map(|s| &s.host) {
            _ if missing.is_some() => {
                ("No model yet", Some("The AI needs a model, a download of about 3 GB.".to_string()))
            }
            Some(HostState::External { .. } | HostState::Owned { .. }) => ("Ready", None),
            Some(HostState::Starting { .. }) => ("Starting…", None),
            Some(HostState::Probing) | None => ("Checking…", None),
            Some(HostState::NotInstalled) => {
                ("Not installed", Some("Install Ollama from ollama.com, then choose Check again.".to_string()))
            }
            Some(HostState::Unreachable { .. }) => {
                ("Not running", Some("Start Ollama, then choose Check again.".to_string()))
            }
            Some(HostState::Stopping) => ("Stopping…", None),
        };
        let download = missing.map(|model| {
            let label = self.downloading.map_or("Download".into(), |percent| format!("Downloading… {percent}%"));
            Button::new("download-model")
                .label(label)
                .small()
                .primary()
                .disabled(self.downloading.is_some())
                .on_click(cx.listener(move |s, _, _, cx| s.download(model.clone(), cx)))
        });
        let detail = self.download_failed.clone().or(detail);
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(page_title("Local AI"))
            .child(shell::muted(
                "Rephrasing, suggested reading and dialogues use an AI that runs on this PC. Writing works without it.",
            ))
            .child(
                shell::card()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .justify_between()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            // With less the buttons go under it.
                            .min_w(px(160.))
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(div().font_weight(FontWeight::MEDIUM).child(line))
                            .children(detail.map(shell::muted)),
                    )
                    .children(download)
                    .child(
                        Button::new("retry-ollama").label("Check again").small().outline().on_click(cx.listener(
                            |s, _, _, cx| {
                                let p = cb_ui_kit::core(cx).retry_ollama();
                                cx.spawn(async move |_, _| {
                                    let _ = p.await;
                                })
                                .detach();
                                s.reload(cx);
                            },
                        )),
                    ),
            )
            .child(self.pause.clone())
            .child(self.meaning.clone())
            .child(self.online.clone())
            .child(
                div().flex().child(
                    Button::new("ai-details")
                        .icon(if self.details { IconName::ChevronDown } else { IconName::ChevronRight })
                        .label("Details")
                        .small()
                        .ghost()
                        .aria_expanded(self.details)
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.details = !s.details;
                            cx.notify();
                        })),
                ),
            )
            .children(self.details.then(|| self.render_details(cx)))
    }

    /// Which models there are and how fast the main one is. Shown only when asked for.
    fn render_details(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let host = match self.status.as_ref().map(|s| &s.host) {
            Some(HostState::External { version }) => Some(format!("Ollama {version}")),
            Some(HostState::Owned { version, .. }) => Some(format!("Ollama {version}, started by {}", cb_types::APP_NAME)),
            Some(HostState::Unreachable { error }) => Some(error.clone()),
            _ => None,
        };
        let speed = shell::muted(match &self.calibration {
            Some(c) => format!(
                "About {:.0} tokens per second · {:.0}% on the GPU · context {}",
                c.tokens_per_s,
                c.vram_ratio * 100.0,
                c.chosen_num_ctx
            ),
            None => "Speed not measured yet".into(),
        });
        let rows = self.models.iter().map(|m| {
            let mut facts = vec![if m.installed { "Installed".to_string() } else { "Not installed".to_string() }];
            facts.extend(m.size.map(|b| format!("{:.1} GB", b as f64 / 1e9)));
            facts.extend(m.loaded.is_some().then(|| "in use".to_string()));
            div()
                .py(px(8.))
                .border_b_1()
                .border_color(c(colors::BORDER))
                .flex()
                .flex_row()
                .flex_wrap()
                .justify_between()
                .gap_x(px(12.))
                .child(m.name.clone())
                .child(shell::muted(facts.join(" · ")))
        });
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .children(host.map(shell::muted))
            .child(
                div().flex().flex_row().items_center().justify_between().gap(px(12.)).child(speed.min_w_0()).child(
                    Button::new("recalibrate")
                        .label(if self.calibrating { "Measuring…" } else { "Measure speed" })
                        .small()
                        .outline()
                        .loading(self.calibrating)
                        .on_click(cx.listener(|s, _, window, cx| s.recalibrate(window, cx))),
                ),
            )
            .child(div().flex().flex_col().children(rows))
    }

    fn render_about(&self) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(page_title(concat!("About ", cb_types::app_name!())))
            .child(shell::muted("Fonts: Inter and Source Serif 4, SIL Open Font License 1.1."))
            .children(cb_ui_kit::fonts::LICENSES.iter().map(|(name, text)| {
                shell::card()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(div().font_weight(FontWeight::MEDIUM).child(*name))
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(c(colors::TEXT_MUTED))
                            .child(text.lines().take(6).collect::<Vec<_>>().join(" ")),
                    )
            }))
    }
}

pub(crate) fn page_title(text: &'static str) -> gpui_kit::Stateful<gpui_kit::Div> {
    div()
        .id("settings-title")
        .role(Role::Heading)
        .aria_label(text)
        .text_size(px(20.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(c(colors::TEXT_STRONG))
        .child(text)
}

/// A named row of choices, one of them on.
pub(crate) fn choices(title: &'static str, options: Vec<gpui_kit::Stateful<gpui_kit::Div>>) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(div().font_weight(FontWeight::MEDIUM).text_color(c(colors::TEXT)).child(title))
        .child(
            div()
                .id(title)
                .role(Role::RadioGroup)
                .aria_label(title)
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(px(6.))
                .children(options),
        )
}

pub(crate) fn choice(label: &'static str, of: &'static str, on: bool) -> gpui_kit::Stateful<gpui_kit::Div> {
    let el = shell::pressable(div().id(label), Role::RadioButton, format!("{of}: {label}"))
        .aria_toggled(if on { gpui_kit::Toggled::True } else { gpui_kit::Toggled::False })
        .h(px(32.))
        .px(px(14.))
        .flex()
        .items_center()
        .rounded(px(7.))
        .border_1()
        .text_color(c(if on { colors::TEXT_STRONG } else { colors::TEXT_NAV }))
        .border_color(c(if on { colors::SELECTED_BAR } else { colors::BORDER_STRONG }))
        .child(label);
    if on { el.bg(c(colors::SELECTED)) } else { el.hover(|s| s.bg(c(colors::HOVER))) }
}

/// How much room the names of the pages take beside the page.
const NAMES: f32 = 216.;
/// The page narrower than this has them over it.
const WITH_NAMES: f32 = 640.;

impl Render for SettingsScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let wide = crate::page_width(cx.entity_id(), window, cx);
        let over = wide < WITH_NAMES;
        let margin = crate::margin(if over { wide } else { wide - NAMES });
        let inset = if over { 6. } else { 10. };
        self.online.update(cx, |online, _| online.narrow = wide - NAMES < WITH_NAMES);
        let pages = [
            (Page::Appearance, "Appearance"),
            (Page::Writing, "Writing"),
            (Page::Video, "Video"),
            (Page::LocalAi, "Local AI"),
            (Page::Backups, "Backups"),
            (Page::About, "About"),
        ];
        let nav = pages.into_iter().map(|(p, label)| {
            let on = p == self.page;
            let el = shell::pressable(div().id(label), Role::Tab, label)
                .aria_selected(on)
                .h(px(30.))
                .px(px(inset))
                .flex()
                .items_center()
                .rounded(px(6.))
                .text_color(c(if on { colors::TEXT_STRONG } else { colors::TEXT_NAV }))
                .hover(|s| s.bg(c(colors::HOVER)))
                .child(label)
                .on_click(cx.listener(move |s, _, _, cx| {
                    s.page = p;
                    cx.notify();
                }));
            if on { el.bg(c(colors::HOVER)).font_weight(FontWeight::MEDIUM) } else { el }
        });
        let nav: Vec<_> = nav.collect();
        let content = match self.page {
            Page::Appearance => self.render_appearance(cx).into_any_element(),
            Page::Writing => self.render_writing(cx).into_any_element(),
            Page::Video => self.video.clone().into_any_element(),
            Page::LocalAi => self.render_local_ai(cx).into_any_element(),
            Page::Backups => self.backups.clone().into_any_element(),
            Page::About => self.render_about().into_any_element(),
        };
        let names = div().id("settings-pages").role(Role::TabList).aria_label("Settings pages").pt(px(12.)).flex();
        let names = if over {
            names.px(px(margin - inset)).flex_row().flex_wrap()
        } else {
            names.px(px(12.)).w(px(NAMES)).flex_none().flex_col()
        };
        let body = div().flex_1().min_h_0().flex();
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(shell::page_header("Settings", div()))
            .child(
                if over { body.flex_col() } else { body.flex_row() }
                    .child(names.gap(px(2.)).children(nav))
                    .child(
                        cb_ui_kit::scrolls(
                            div()
                                .id("settings-content")
                                .flex_1()
                                .min_w_0()
                                .min_h_0()
                                .child(
                                    div().py(px(if over { 20. } else { 28. })).px(px(margin)).max_w(px(780.)).child(content),
                                ),
                        ),
                    ),
            )
    }
}
