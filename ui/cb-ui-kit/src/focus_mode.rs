//! Focus mode: the page alone, over the whole screen. F11 hides the sidebar, the tabs and everything around the text;
//! F11 or Escape brings it all back as it was.

use std::rc::Rc;
use std::time::Duration;

use gpui_kit::{
    App, Context, Global, InteractiveElement as _, IntoElement, KeyBinding, ParentElement as _, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Task, Window, actions, div,
};

use crate::palette::PageCommand;
use crate::theme::{c, colors, px};
use crate::workspace::{CONTEXT, Screen, Workspace};

actions!(studio, [ToggleFocusMode]);

/// How long the way out is shown. Nothing on the page tells it afterwards.
const HINT_SHOWN: Duration = Duration::from_secs(4);

/// Whether only the page is shown. Pages leave out what they put around it.
#[derive(Default)]
struct PageAlone {
    now: bool,
    /// The way out was shown once since the app started.
    hinted: bool,
}
impl Global for PageAlone {}

pub fn page_alone(cx: &App) -> bool {
    cx.try_global::<PageAlone>().is_some_and(|p| p.now)
}

/// What focus mode has to put back, and what it shows besides the page.
pub(crate) struct FocusMode {
    /// The window was not over the whole screen before.
    made_full_screen: bool,
    hint: Option<Task<()>>,
}

pub(crate) fn keymap() -> Vec<KeyBinding> {
    vec![KeyBinding::new("f11", ToggleFocusMode, Some(CONTEXT))]
}

pub(crate) fn commands() -> Vec<PageCommand> {
    let command = |label, about| PageCommand { label, about, action: Rc::new(ToggleFocusMode) };
    vec![
        command("Focus mode", |s, cx| is_for(s) && !page_alone(cx)),
        command("Leave focus mode", |_, cx| page_alone(cx)),
    ]
}

/// The pages one writes on. The others need what is around them.
fn is_for(screen: &Screen) -> bool {
    matches!(screen, Screen::Essay { .. } | Screen::Dialogue { .. })
}

impl Workspace {
    pub fn in_focus_mode(&self) -> bool {
        self.focus_mode.is_some()
    }

    pub fn toggle_focus_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.in_focus_mode() {
            self.leave_focus_mode(window, cx);
        } else if self.active_screen().is_some_and(is_for) {
            let made_full_screen = !window.is_fullscreen();
            if made_full_screen {
                window.toggle_fullscreen();
            }
            let alone = cx.default_global::<PageAlone>();
            alone.now = true;
            let hint = (!std::mem::replace(&mut alone.hinted, true)).then(|| {
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(HINT_SHOWN).await;
                    this.update(cx, |ws, cx| {
                        if let Some(mode) = &mut ws.focus_mode {
                            mode.hint = None;
                        }
                        cx.notify();
                    })
                    .ok();
                })
            });
            self.focus_mode = Some(FocusMode { made_full_screen, hint });
            // It may be on a button that is not shown now.
            self.focus_page(window, cx);
            cx.notify();
        }
    }

    pub fn leave_focus_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(before) = self.focus_mode.take() else { return };
        cx.default_global::<PageAlone>().now = false;
        // Windows does this a moment later, so asking whether the window is over the whole screen now would be wrong
        // after a quick F11 F11.
        if before.made_full_screen {
            window.toggle_fullscreen();
        }
        cx.notify();
    }

    /// Leaves focus mode when the page in front is not one for it.
    pub(crate) fn keep_focus_mode_for_writing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.active_screen().is_some_and(is_for) {
            self.leave_focus_mode(window, cx);
        }
    }

    /// The page alone. Only a warning or an error is worth showing over it, and at first the way back.
    pub(crate) fn render_page_alone(
        &self,
        page: impl IntoIterator<Item = gpui_kit::AnyElement>,
    ) -> gpui_kit::AnyElement {
        let hint = self.focus_mode.as_ref().is_some_and(|m| m.hint.is_some());
        let note: Option<(SharedString, _)> = match self.notice() {
            Some((text, color)) => Some((text, color)),
            None => hint.then(|| ("Press Esc to leave focus mode".into(), colors::TEXT_MUTED)),
        };
        div()
            .relative()
            .size_full()
            .bg(c(colors::PANEL))
            .children(page)
            .children(note.map(|(text, color)| {
                div().absolute().bottom(px(18.)).left_0().w_full().flex().justify_center().child(
                    div()
                        .id("focus-mode-note")
                        .role(Role::Status)
                        .aria_label(text.clone())
                        .px(px(12.))
                        .py(px(6.))
                        .rounded(px(7.))
                        .bg(c(colors::PANEL))
                        .text_size(px(12.5))
                        .text_color(c(color))
                        .child(text),
                )
            }))
            .into_any_element()
    }
}
