//! How long the AI may take for an answer: the menu beside the way of talking, for every dialogue from now on, and
//! "Answer again" with the same four steps for the last reply.

use cb_api::CoreApi;
use cb_types::settings::SettingsEdit;
use cb_types::{Depth, Turn, TurnOptions, TurnRole, TurnStatus, roughly};
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors, px};
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::{Anchor, Context, IntoElement, ParentElement as _, Styled as _, WeakEntity, Window, div};

use super::DialogueScreen;
use crate::set_status;

/// The words in the menu are this wide, with room around them for the tick and the edges.
const WORDS: f32 = 290.;
const AROUND: f32 = 42.;

/// What was chosen in the menu.
#[derive(Default)]
pub(super) struct Choice {
    pub now: Depth,
    /// What the settings say, which counts again when the choice could not be saved.
    saved: Depth,
    /// How long an answer takes here at each step, once that is known.
    times: Vec<(Depth, u32)>,
}

impl Choice {
    /// The settings were read or have changed.
    pub fn is_saved(&mut self, depth: Depth) {
        (self.now, self.saved) = (depth, depth);
    }

    fn time(&self, depth: Depth) -> Option<String> {
        self.times.iter().find(|(d, _)| *d == depth).map(|(_, ms)| roughly(*ms))
    }

    /// "Think first, about 30 seconds".
    fn in_words(&self, depth: Depth) -> String {
        match self.time(depth) {
            Some(time) => format!("{}, {time}", depth.label()),
            None => depth.label().into(),
        }
    }
}

/// One of the steps in a menu: its name, the time it takes and, if there is room for it, what is done with the time.
fn step(depth: Depth, choice: &Choice, explained: bool) -> PopupMenuItem {
    let (time, says) = (choice.time(depth), choice.in_words(depth));
    let item = PopupMenuItem::element(move |_, _| {
        // Text in a menu wraps only where it is told how wide it may be.
        let item = if explained { div().w(px(WORDS)).py(px(3.)) } else { div().flex_1() };
        item
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_baseline()
                    .justify_between()
                    .gap(px(24.))
                    .child(div().text_size(px(13.)).child(depth.label()))
                    .children(time.clone().map(|t| div().text_size(px(12.5)).text_color(c(colors::TEXT_MUTED)).child(t))),
            )
            .children(explained.then(|| shell::muted(depth.blurb()).whitespace_normal()))
    });
    item.accessibility_label(if explained { format!("{says}. {}", depth.blurb()) } else { says })
}

impl DialogueScreen {
    /// How long the AI may take for the next answer.
    pub fn depth(&self) -> Depth {
        self.choice.now
    }

    /// Chooses that for every dialogue from now on.
    pub fn choose_depth(&mut self, depth: Depth, window: &mut Window, cx: &mut Context<Self>) {
        self.choice.now = depth;
        let pending = cb_ui_kit::core(cx).update_settings(SettingsEdit::set("/dialogue/depth", depth.key().into()));
        cx.spawn_in(window, async move |this, cx| {
            let saved = pending.await;
            this.update_in(cx, |s, window, cx| {
                match saved {
                    Ok(_) => s.choice.saved = depth,
                    Err(e) => {
                        // Unless another one was chosen since.
                        if s.choice.now == depth {
                            s.choice.now = s.choice.saved;
                        }
                        set_status(window, cx, format!("Couldn't save the setting: {}", e.title));
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Reads how long answers take here. They are learned, so this is done again after a reply.
    pub(super) fn read_times(&self, cx: &mut Context<Self>) {
        let times = cb_ui_kit::core(cx).expected_times();
        cx.spawn(async move |this, cx| {
            // Without them the menu has only the names.
            let Ok(times) = times.await else { return };
            this.update(cx, |s, cx| {
                s.choice.times = times;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn render_depth_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let now = self.choice.now;
        let choice = Choice { times: self.choice.times.clone(), ..Choice::default() };
        let me = cx.entity().downgrade();
        Button::new("depth-button")
            .label(now.label())
            .accessibility_label(format!("Time for the answer: {}", choice.in_words(now)))
            .tooltip("How long the AI takes to answer")
            .small()
            .ghost()
            .dropdown_caret(true)
            .dropdown_menu_with_anchor(Anchor::BottomLeft, move |menu, _, _| {
                Depth::ALL.into_iter().fold(menu.min_w(px(WORDS + AROUND)), |menu, depth| {
                    let me = me.clone();
                    menu.item(step(depth, &choice, true).checked(depth == now).on_click(move |_, window, cx| {
                        me.update(cx, |s, cx| s.choose_depth(depth, window, cx)).ok();
                    }))
                })
            })
    }

    /// Whether the AI can be asked for this reply again: it is the last one, and it was an answer. What stands there
    /// ready-made when a dialogue begins was written by no model.
    pub(super) fn can_answer_again(&self, t: &Turn) -> bool {
        let last = self.view.as_ref().and_then(|v| super::shown(v).last().map(|t| t.id));
        !self.is_busy()
            && last == Some(t.id)
            && t.role == TurnRole::Assistant
            && t.status != TurnStatus::Streaming
            && t.model.is_some()
    }

    /// "Answer again", for the menu of the last reply.
    pub(super) fn answer_again_menu(
        &self,
        cx: &Context<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + use<> {
        let me: WeakEntity<Self> = cx.weak_entity();
        let choice = std::rc::Rc::new(Choice { times: self.choice.times.clone(), ..Choice::default() });
        move |menu, window, cx| {
            let (me, choice) = (me.clone(), choice.clone());
            menu.submenu("Answer again", window, cx, move |menu, _, _| {
                Depth::ALL.into_iter().fold(menu.min_w(px(250.)), |menu, depth| {
                    let me = me.clone();
                    menu.item(step(depth, &choice, false).on_click(move |_, window, cx| {
                        me.update(cx, |s, cx| s.answer_again(depth, window, cx)).ok();
                    }))
                })
            })
        }
    }

    /// Asks for another answer in place of the last one, which stays until the new one is whole.
    pub fn answer_again(&mut self, depth: Depth, window: &mut Window, cx: &mut Context<Self>) {
        let how = move |core: &dyn CoreApi, id, o| core.regenerate(id, TurnOptions { depth: Some(depth), ..o });
        self.ask_again(how, window, cx);
    }
}
