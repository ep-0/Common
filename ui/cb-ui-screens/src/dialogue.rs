//! Dialogue screen (studio-ui.md §4.7): mode picker for a new dialogue, transcript, composer.
//! Streaming replies are shown by polling `dialogue(id)` while a turn streams.
//!
//! Header mode menu (switch mode), move chips inside the composer, Stop while a reply streams.
//!
//! TODO(prototype): subscribe to CoreEvent deltas instead of polling, Alt+1..4 for moves, phase
//! strip, challenge/use-book controls, regenerate/edit/continue, harvest + keep insights, context
//! panel and meter, seed card, thinking rows.

use std::time::Duration;

use cb_types::{
    Challenge, DialogueControl, DialogueId, DialogueMode, DialogueView, Seed, StartDialogue, TurnOptions, TurnRole,
    TurnStatus,
};
use cb_ui_kit::Screen;
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors};
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::{
    AnyView, App, AppContext as _, Context, Entity, FocusHandle, Focusable as _, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, Task, Window, div, px,
};

use crate::{Submit, set_status, with_workspace};

pub const CONTEXT: &str = "Dialogue";

const PICKER_MODES: [(DialogueMode, &str, &str); 6] = [
    (DialogueMode::Open, "Open conversation", "Think out loud with a patient partner."),
    (DialogueMode::Socratic, "Socratic", "Questions that test what you believe and why."),
    (DialogueMode::DevilsAdvocate, "Devil's advocate", "The strongest case against your view."),
    (DialogueMode::Steelman, "Steelman", "Build the best version of an opposing view."),
    (DialogueMode::Clarify, "Clarify", "Pin down what you actually mean."),
    (DialogueMode::EssayCritic, "Essay critic", "A careful reader's response to a draft."),
];

fn mode_label(m: DialogueMode) -> String {
    PICKER_MODES.iter().find(|(pm, ..)| *pm == m).map(|(_, n, _)| n.to_string()).unwrap_or_else(|| format!("{m:?}"))
}

pub struct DialogueScreen {
    pub view: Option<DialogueView>,
    pub mode: DialogueMode,
    mode_menu: bool,
    composer: Entity<TextareaState>,
    _subs: Vec<gpui_kit::Subscription>,
    busy: bool,
    error: Option<String>,
    _poll: Option<Task<()>>,
}

impl DialogueScreen {
    pub fn new(id: Option<DialogueId>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let composer = cx.new(|cx| {
            TextareaState::new(window, cx).rows(3).placeholder("Write your answer… Ctrl+Enter to send")
        });
        let sub = cx.subscribe_in(&composer, window, |this, _, ev: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { secondary: true, .. } = ev {
                this.submit(window, cx);
            }
        });
        let mut s = DialogueScreen {
            view: None,
            mode: DialogueMode::Open,
            mode_menu: false,
            composer,
            _subs: vec![sub],
            busy: false,
            error: None,
            _poll: None,
        };
        if let Some(id) = id {
            s.refresh(id, window, cx);
        }
        s
    }

    pub fn set_draft(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.composer.update(cx, |c, cx| c.set_value(text.to_string(), window, cx));
    }

    pub fn is_busy(&self) -> bool {
        self.busy
    }

    pub fn composer_focus(&self, cx: &App) -> FocusHandle {
        self.composer.focus_handle(cx)
    }

    /// Fetches the dialogue; keeps polling while the last turn streams.
    fn refresh(&mut self, id: DialogueId, window: &mut Window, cx: &mut Context<Self>) {
        let core = cb_ui_kit::core(cx);
        self._poll = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                let Ok(v) = core.dialogue(id).await else { return };
                let streaming = v.turns.last().is_some_and(|t| t.status == TurnStatus::Streaming);
                let first = this
                    .update_in(cx, |s, window, cx| {
                        let first = s.view.is_none();
                        s.busy = streaming;
                        s.view = Some(v.clone());
                        if first {
                            let view: AnyView = cx.entity().into();
                            let title = v.title.clone();
                            with_workspace(window, cx, move |ws, _, cx| ws.set_title_for(&view, title, cx));
                        }
                        cx.notify();
                        first
                    })
                    .is_err();
                if first || !streaming {
                    return;
                }
                cx.background_executor().timer(Duration::from_millis(250)).await;
            }
        }));
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.send(None, window, cx);
    }

    fn switch_mode(&mut self, mode: DialogueMode, window: &mut Window, cx: &mut Context<Self>) {
        self.mode_menu = false;
        self.mode = mode;
        if let Some(id) = self.view.as_ref().map(|v| v.id) {
            let p = cb_ui_kit::core(cx).dialogue_control(id, DialogueControl::SwitchMode(mode));
            cx.spawn_in(window, async move |this, cx| {
                let r = p.await;
                this.update_in(cx, |s, window, cx| match r {
                    Ok(()) => s.refresh(id, window, cx),
                    Err(e) => set_status(window, cx, format!("Couldn't switch mode: {}", e.title)),
                })
                .ok();
            })
            .detach();
        }
        cx.notify();
    }

    /// Sends the composer text (a move chip may send with empty text).
    pub fn send(&mut self, move_id: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.composer.read(cx).value().trim().to_string();
        if (text.is_empty() && move_id.is_none()) || self.busy {
            return;
        }
        self.composer.update(cx, |c, cx| c.set_value("", window, cx));
        self.busy = true;
        self.error = None;
        let core = cb_ui_kit::core(cx);
        match self.view.as_ref().map(|v| v.id) {
            Some(id) => {
                let pending = core.send_turn(id, text, TurnOptions { move_id, ..TurnOptions::default() });
                cx.spawn_in(window, async move |this, cx| {
                    let r = pending.await;
                    this.update_in(cx, |s, window, cx| match r {
                        Ok(_) => s.refresh(id, window, cx),
                        Err(e) => {
                            s.busy = false;
                            s.error = Some(e.to_string());
                            cx.notify();
                        }
                    })
                    .ok();
                })
                .detach();
            }
            None if text.is_empty() => {
                self.busy = false;
            }
            None => {
                let pending = core.start_dialogue(StartDialogue {
                    mode: self.mode,
                    seed: Seed::None,
                    title: None,
                    first_message: Some(text),
                    challenge: Challenge::Gentle,
                    use_book: true,
                    think_deeper: false,
                });
                cx.spawn_in(window, async move |this, cx| {
                    let r = pending.await;
                    this.update_in(cx, |s, window, cx| match r {
                        Ok(v) => {
                            let id = v.id;
                            let view: AnyView = cx.entity().into();
                            with_workspace(window, cx, move |ws, _, cx| {
                                ws.set_screen_for(&view, Screen::Dialogue { id: Some(id) }, cx)
                            });
                            s.view = Some(v);
                            s.refresh(id, window, cx);
                        }
                        Err(e) => {
                            s.busy = false;
                            s.error = Some(e.to_string());
                            set_status(window, cx, "Couldn't start the dialogue");
                            cx.notify();
                        }
                    })
                    .ok();
                })
                .detach();
            }
        }
        cx.notify();
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.view.as_ref().map(|v| v.id) {
            let p = cb_ui_kit::core(cx).stop_turn(id);
            cx.spawn(async move |_, _| {
                let _ = p.await;
            })
            .detach();
        }
    }

    fn render_picker(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .p(px(32.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(div().text_size(px(20.)).font_weight(FontWeight::SEMIBOLD).child("Start a dialogue"))
            .child(shell::muted("Pick how your partner should engage, then write your first message below."))
            .child(div().flex().flex_row().flex_wrap().gap(px(8.)).children(PICKER_MODES.iter().enumerate().map(
                |(ix, (mode, name, blurb))| {
                    let mode = *mode;
                    let on = mode == self.mode;
                    div()
                        .id(("mode", ix))
                        .w(px(250.))
                        .p(px(12.))
                        .rounded(px(10.))
                        .border_1()
                        .border_color(c(if on { colors::PRIMARY } else { colors::BORDER }))
                        .bg(c(if on { 0x1F1F35 } else { colors::POPOVER }))
                        .cursor_pointer()
                        .child(div().font_weight(FontWeight::MEDIUM).child(*name))
                        .child(shell::muted(*blurb))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.mode = mode;
                            cx.notify();
                        }))
                },
            )))
    }
}

impl Render for DialogueScreen {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let prose = cb_ui_kit::families(cx).prose;
        let title = self.view.as_ref().map(|v| v.title.clone()).unwrap_or_else(|| "New dialogue".into());
        let mode = self.view.as_ref().map(|v| v.mode).unwrap_or(self.mode);
        let body = match &self.view {
            None => self.render_picker(cx).into_any_element(),
            Some(v) => div()
                .w_full()
                .flex()
                .justify_center()
                .child(
                    div()
                        .w_full()
                        .max_w(px(680.))
                        .py(px(24.))
                        .flex()
                        .flex_col()
                        .gap(px(20.))
                        .children((!v.seed_preview.is_empty()).then(|| {
                            shell::card().text_size(px(13.)).text_color(c(colors::TEXT_NAV)).child(v.seed_preview.clone())
                        }))
                        .children(v.turns.iter().filter(|t| t.status != TurnStatus::Superseded).map(|t| {
                            let suffix = match t.status {
                                TurnStatus::Streaming if t.content.is_empty() => Some("Thinking…"),
                                TurnStatus::Failed => Some("This reply failed."),
                                TurnStatus::Cancelled => Some("Stopped."),
                                _ => None,
                            };
                            let el = match t.role {
                                TurnRole::User => div().flex().justify_end().child(
                                    div()
                                        .max_w(px(540.))
                                        .px(px(14.))
                                        .py(px(10.))
                                        .rounded(px(12.))
                                        .bg(c(colors::HOVER))
                                        .text_size(px(14.))
                                        .line_height(px(22.))
                                        .text_color(c(colors::TEXT))
                                        .child(t.content.clone()),
                                ),
                                TurnRole::Assistant => div()
                                    .font_family(prose.clone())
                                    .text_size(px(17.))
                                    .line_height(px(29.))
                                    .text_color(c(0xC4C4CC))
                                    .child(t.content.clone()),
                                TurnRole::Note => shell::muted(t.content.clone()),
                            };
                            div().flex().flex_col().gap(px(4.)).child(el).children(suffix.map(shell::muted))
                        })),
                )
                .into_any_element(),
        };
        let moves: Vec<(String, String)> = self.view.as_ref().map(|v| v.state.moves.clone()).unwrap_or_default();
        let chips = moves.into_iter().take(4).enumerate().map(|(ix, (id, label))| {
            Button::new(("move", ix)).label(label).xsmall().ghost().on_click(cx.listener(move |s, _, window, cx| {
                s.send(Some(id.clone()), window, cx)
            }))
        });
        let menu = self.mode_menu.then(|| {
            div()
                .absolute()
                .top(px(40.))
                .right(px(16.))
                .w(px(300.))
                .p(px(4.))
                .rounded(px(8.))
                .border_1()
                .border_color(c(colors::BORDER))
                .bg(c(colors::POPOVER))
                .flex()
                .flex_col()
                .children(PICKER_MODES.iter().enumerate().map(|(ix, (m, name, blurb))| {
                    let m = *m;
                    div()
                        .id(("mode-item", ix))
                        .px(px(10.))
                        .py(px(6.))
                        .rounded(px(5.))
                        .cursor_pointer()
                        .hover(|s| s.bg(c(colors::HOVER)))
                        .child(div().text_size(px(13.)).font_weight(FontWeight::MEDIUM).child(*name))
                        .child(shell::muted(*blurb))
                        .on_click(cx.listener(move |s, _, window, cx| s.switch_mode(m, window, cx)))
                }))
        });
        div()
            .id("dialogue")
            .key_context(CONTEXT)
            .on_action(cx.listener(|s, _: &Submit, window, cx| s.submit(window, cx)))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .child(shell::page_header(
                format!("Dialogues  ›  {title}"),
                Button::new("mode-button")
                    .label(format!("{} ▾", mode_label(mode)))
                    .small()
                    .outline()
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.mode_menu = !s.mode_menu;
                        let p = cb_ui_kit::core(cx);
                        p.prewarm(cb_types::ModelRole::Primary);
                        cx.notify();
                    })),
            ))
            .child(div().id("transcript").flex_1().min_h_0().overflow_y_scroll().px(px(48.)).child(body))
            .children(self.error.clone().map(|e| div().px(px(48.)).text_size(px(12.)).text_color(c(colors::ERROR)).child(e)))
            .child(
                div().px(px(48.)).pb(px(16.)).pt(px(8.)).flex().justify_center().child(
                    div()
                        .w_full()
                        .max_w(px(680.))
                        .p(px(8.))
                        .rounded(px(10.))
                        .bg(c(colors::POPOVER))
                        .border_1()
                        .border_color(c(0x26272D))
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(Textarea::new(&self.composer))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(4.))
                                .children(chips)
                                .child(div().flex_1())
                                .child(if self.busy {
                                    Button::new("stop")
                                        .icon(gpui_kit::assets::IconName::Square)
                                        .label("Stop")
                                        .small()
                                        .ghost()
                                        .on_click(cx.listener(|s, _, _, cx| s.stop(cx)))
                                } else {
                                    Button::new("send")
                                        .label("Send")
                                        .small()
                                        .primary()
                                        .on_click(cx.listener(|s, _, window, cx| s.submit(window, cx)))
                                }),
                        ),
                ),
            )
            .children(menu)
    }
}
