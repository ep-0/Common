//! Welcome (first run), studio-ui.md §4.9: what the app does and three ways to start.
//!
//! TODO(prototype): the model setup steps (detect Ollama, pull models with progress), library
//! folder choice, import.

use cb_ui_kit::Screen;
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{Context, FontWeight, IntoElement, ParentElement as _, Render, Styled as _, Window, div, px};

use crate::with_workspace;

pub struct WelcomeScreen;

impl WelcomeScreen {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        WelcomeScreen
    }
}

fn go(screen: Screen) -> impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static {
    move |_, window, cx| {
        let screen = screen.clone();
        with_workspace(window, cx, move |ws, window, cx| ws.open(screen, window, cx));
    }
}

impl Render for WelcomeScreen {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let prose = cb_ui_kit::families(cx).prose;
        div().size_full().flex().items_center().justify_center().child(
            div()
                .w(px(560.))
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(div().size(px(40.)).rounded(px(10.)).bg(c(colors::BRAND)))
                .child(div().font_family(prose.clone()).text_size(px(36.)).font_weight(FontWeight::SEMIBOLD).child("Common Book"))
                .child(
                    div()
                        .font_family(prose)
                        .text_size(px(17.))
                        .line_height(px(28.))
                        .text_color(c(colors::TEXT_NAV))
                        .child("A quiet place to write essays, keep the thoughts and quotations they grow from, and think them through with a local AI that never leaves your computer."),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(8.))
                        .pt(px(8.))
                        .child(Button::new("w-write").label("Start writing").primary().on_click(go(Screen::Essay { doc: None })))
                        .child(Button::new("w-capture").label("Capture a thought").ghost().on_click(go(Screen::Capture)))
                        .child(Button::new("w-book").label("Open Common Book").ghost().on_click(go(Screen::Book))),
                )
                .child(shell::muted("Ctrl+P searches everything · Ctrl+J captures a thought · Ctrl+N starts an essay")),
        )
    }
}
