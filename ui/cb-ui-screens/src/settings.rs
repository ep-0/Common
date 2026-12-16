//! Settings (studio-ui.md §4.8): General, Models (inventory + local AI status), About (licenses).
//!
//! Models: local-AI status card, model rows, Recalibrate (`calibrate`).
//!
//! TODO(prototype): editable settings (update_settings), pull/benchmark, change model, optional
//! models switches, Advanced, sources and secrets, privacy, editor preferences, interface size.

use cb_types::{CalibrationResult, HostState, ModelStatus, SystemStatus};
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors};
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{
    Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Render, StatefulInteractiveElement as _,
    Styled as _, Window, div, px,
};

use crate::set_status;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    General,
    Models,
    About,
}

pub struct SettingsScreen {
    page: Page,
    pub models: Vec<ModelStatus>,
    pub status: Option<SystemStatus>,
    pub calibration: Option<CalibrationResult>,
    calibrating: bool,
}

impl SettingsScreen {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let _ = window;
        let mut s = SettingsScreen { page: Page::Models, models: Vec::new(), status: None, calibration: None, calibrating: false };
        s.reload(cx);
        s
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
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

    pub fn recalibrate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.calibrating {
            return;
        }
        self.calibrating = true;
        set_status(window, cx, "Measuring the primary model…");
        let p = cb_ui_kit::core(cx).calibrate();
        cx.spawn_in(window, async move |this, cx| {
            let r = p.await;
            this.update_in(cx, |s, window, cx| {
                s.calibrating = false;
                match r {
                    Ok(c) => {
                        set_status(window, cx, format!("Measured {} · {:.0} tokens per second", c.model, c.tokens_per_s));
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

    fn render_calibration(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (speed, detail) = match &self.calibration {
            Some(c) if c.tokens_per_s >= 15.0 => ("Fast enough for conversation".to_string(), format!(
                "About {:.0} tokens per second · {:.0}% on the GPU · context {}",
                c.tokens_per_s,
                c.vram_ratio * 100.0,
                c.chosen_num_ctx
            )),
            Some(c) => ("Slow for conversation".to_string(), format!("About {:.0} tokens per second", c.tokens_per_s)),
            None => ("Not measured yet".to_string(), "Recalibrate measures speed and memory use on this PC.".to_string()),
        };
        let primary = self
            .models
            .iter()
            .find(|m| m.role == Some(cb_types::ModelRole::Primary))
            .map(|m| m.name.clone())
            .unwrap_or_else(|| "Primary model".into());
        shell::card()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(div().font_weight(FontWeight::MEDIUM).child(format!("Primary model — {primary}")))
            .child(shell::muted("Dialogues, refining your notes and finding sources"))
            .child(div().text_size(px(13.)).child(format!("Speed: {speed}")))
            .child(shell::muted(detail))
            .child(
                div().flex().flex_row().gap(px(6.)).child(
                    Button::new("recalibrate")
                        .label(if self.calibrating { "Measuring…" } else { "Recalibrate" })
                        .small()
                        .outline()
                        .loading(self.calibrating)
                        .on_click(cx.listener(|s, _, window, cx| s.recalibrate(window, cx))),
                ),
            )
    }

    fn render_models(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let host = match self.status.as_ref().map(|s| &s.host) {
            Some(HostState::External { version }) => format!("Local AI is running (Ollama {version})"),
            Some(HostState::Owned { version, .. }) => format!("Local AI is running (Ollama {version}, started by Common Book)"),
            Some(HostState::Probing) => "Checking local AI…".into(),
            Some(HostState::Starting { message }) => format!("Starting local AI: {message}"),
            Some(HostState::NotInstalled) => "Ollama isn't installed".into(),
            Some(HostState::Unreachable { error }) => format!("Local AI isn't running: {error}"),
            Some(other) => format!("{other:?}"),
            None => "Checking local AI…".into(),
        };
        let rows = self.models.iter().map(|m| {
            let size = m.size.map(|b| format!("{:.1} GB", b as f64 / 1e9)).unwrap_or_default();
            div()
                .py(px(10.))
                .border_b_1()
                .border_color(c(colors::BORDER))
                .flex()
                .flex_row()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(div().font_weight(FontWeight::MEDIUM).child(m.name.clone()))
                        .child(shell::muted(match m.role {
                            Some(r) => format!("{r:?}"),
                            None => "No role".into(),
                        })),
                )
                .child(shell::muted(format!(
                    "{}{}{}",
                    if m.installed { "Installed" } else { "Not installed" },
                    if size.is_empty() { String::new() } else { format!(" · {size}") },
                    if m.loaded.is_some() { " · loaded" } else { "" }
                )))
        });
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(div().text_size(px(22.)).font_weight(FontWeight::SEMIBOLD).child("Models"))
            .child(shell::muted("Common Book runs its language models on this PC with Ollama."))
            .child(shell::card().flex().flex_row().justify_between().items_center().child(host).child(
                Button::new("retry-ollama").label("Check again").small().ghost().on_click(cx.listener(|s, _, window, cx| {
                    let p = cb_ui_kit::core(cx).retry_ollama();
                    cx.spawn(async move |_, _| {
                        let _ = p.await;
                    })
                    .detach();
                    set_status(window, cx, "Checking local AI…");
                    s.reload(cx);
                })),
            ))
            .child(self.render_calibration(cx))
            .child(shell::section_title("INSTALLED AND KNOWN MODELS"))
            .child(div().flex().flex_col().children(rows))
    }
}

impl Render for SettingsScreen {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let nav = [(Page::General, "General"), (Page::Models, "Models"), (Page::About, "About")].into_iter().map(|(p, label)| {
            let on = p == self.page;
            div()
                .id(label)
                .h(px(30.))
                .px(px(10.))
                .flex()
                .items_center()
                .rounded(px(6.))
                .cursor_pointer()
                .text_color(c(if on { colors::TEXT_STRONG } else { colors::TEXT_NAV }))
                .hover(|s| s.bg(c(colors::HOVER)))
                .when_on(on)
                .child(label)
                .on_click(cx.listener(move |s, _, _, cx| {
                    s.page = p;
                    cx.notify();
                }))
        });
        let nav: Vec<_> = nav.collect();
        let content = match self.page {
            Page::Models => self.render_models(cx).into_any_element(),
            Page::General => div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(div().text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).child("General"))
                .child(shell::muted("Editing settings is not part of the prototype yet."))
                .into_any_element(),
            Page::About => div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(div().text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).child("About Common Book"))
                .child(shell::muted("Fonts: Inter and Source Serif 4, SIL Open Font License 1.1."))
                .children(cb_ui_kit::fonts::LICENSES.iter().map(|(name, text)| {
                    shell::card()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(div().font_weight(FontWeight::MEDIUM).child(*name))
                        .child(div().text_size(px(11.)).text_color(c(colors::TEXT_MUTED)).child(text.lines().take(6).collect::<Vec<_>>().join(" ")))
                }))
                .into_any_element(),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(shell::page_header("Settings", shell::muted("Changes are saved as you make them")))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_row()
                    .child(div().w(px(216.)).p(px(12.)).flex().flex_col().gap(px(2.)).children(nav))
                    .child(div().id("settings-content").flex_1().overflow_y_scroll().py(px(28.)).px(px(48.)).max_w(px(780.)).child(content)),
            )
    }
}

trait OnExt: Sized {
    fn when_on(self, on: bool) -> Self;
}
impl OnExt for gpui_kit::Stateful<gpui_kit::Div> {
    fn when_on(self, on: bool) -> Self {
        if on { self.bg(c(colors::HOVER)).font_weight(FontWeight::MEDIUM) } else { self }
    }
}
