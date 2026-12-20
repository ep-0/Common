//! Welcome (first run), studio-ui.md §4.9: what the app does and three ways to start.
//!
//! TODO(prototype): the model setup steps (detect Ollama, pull models with progress), library
//! folder choice, import.

use cb_ui_kit::Screen;
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors, px};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{
    AppContext as _, Context, Entity, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    Styled as _, Window, div,
};

use crate::earlier::Earlier;
use crate::online::Online;
use crate::with_workspace;

pub struct WelcomeScreen {
    online: Entity<Online>,
    earlier: Entity<Earlier>,
}

impl WelcomeScreen {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        WelcomeScreen { online: cx.new(|cx| Online::new(false, cx)), earlier: Earlier::shared(cx) }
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
        // In the middle of the page, and from its top if it is too high for that.
        let page = div().w_full().min_h_full().px(px(24.)).py(px(24.)).flex().items_center().justify_center();
        cb_ui_kit::scrolls(
            div().id("welcome").size_full().child(page.child(
                div()
                    .w_full()
                    .max_w(px(560.))
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(
                        div()
                            .size(px(44.))
                            .rounded(px(11.))
                            .bg(c(colors::BRAND))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(shell::icon(IconName::BookOpen, 24., colors::ON_BRAND)),
                    )
                    .child(div().font_family(prose.clone()).text_size(px(36.)).font_weight(FontWeight::SEMIBOLD).child(cb_types::APP_NAME))
                    .child(
                        div()
                            .font_family(prose)
                            .text_size(px(17.))
                            .line_height(px(28.))
                            .text_color(c(colors::TEXT_NAV))
                            .child("A quiet place to write essays, keep the thoughts and quotations they grow from, and think them through with an AI that runs on your own computer."),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap(px(8.))
                            .pt(px(8.))
                            .child(Button::new("w-write").label("Start writing").primary().on_click(go(Screen::Essay { doc: None })))
                            .child(Button::new("w-capture").label("Capture a thought").ghost().on_click(go(Screen::Capture)))
                            .child(Button::new("w-book").label("Open Common Book").ghost().on_click(go(Screen::Book))),
                    )
                    // So far to the left that its text stands under the other text.
                    .child(div().ml(px(-10.)).child(self.earlier.clone()))
                    .child(div().pt(px(16.)).border_t_1().border_color(c(colors::BORDER)).child(self.online.clone())),
            )),
        )
    }
}
