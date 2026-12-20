//! The page that says how a lesson file is written, to be given to an AI or followed by a person.

use cb_text::lessons::HOW_TO;
use cb_ui_kit::theme::{c, colors, px};
use cb_ui_kit::{ScreenView, shell};
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::{
    App, AppContext as _, ClipboardItem, Context, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, Styled as _, Window, div, rems,
};

use super::{buttons, close_dialog, dialog, room};
use crate::with_workspace;

/// Shows it over the page.
pub fn how_to_write(window: &mut Window, cx: &mut App) {
    let page = cx.new(|cx| HowTo { copied: false, focus: cx.focus_handle() });
    let focus = page.read(cx).focus.clone();
    with_workspace(window, cx, move |ws, window, cx| {
        ws.show_overlay(ScreenView { view: page.into(), focus: Some(focus) }, window, cx)
    });
}

pub struct HowTo {
    pub copied: bool,
    focus: FocusHandle,
}

impl HowTo {
    /// All of it, as it stands in its file.
    pub fn copy(&mut self, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(HOW_TO.to_owned()));
        self.copied = true;
        cx.notify();
    }
}

impl Render for HowTo {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Its heading is the one of the dialog.
        let text = HOW_TO.split_once('\n').map_or(HOW_TO, |(_, rest)| rest.trim_start());
        let style = TextViewStyle::default().paragraph_gap(rems(0.75)).heading_font_size(|_, _| px(14.));
        // In parts: a long text would have no height when it is first drawn.
        let parts = text.split("\n## ").enumerate().map(|(ix, part)| {
            let part = if ix == 0 { part.to_owned() } else { format!("## {part}") };
            TextView::markdown(("how-to", ix), part).style(style.clone()).selectable(true)
        });
        let close = Button::new("how-to-close").label("Close").small().ghost();
        let copy = Button::new("how-to-copy").label(if self.copied { "Copied" } else { "Copy" }).small().primary();
        dialog("How to write lessons", 660., &self.focus)
            .child(shell::muted("Give this page to an AI together with the name of your book, or follow it yourself."))
            .child(
                cb_ui_kit::scrolls(
                    div()
                        .id("how-to-text")
                        .max_h(px(room(window)))
                        .px(px(16.))
                        .py(px(12.))
                        .rounded(px(8.))
                        .bg(c(colors::WELL))
                        .text_color(c(colors::TEXT_BODY))
                        .children(parts.map(|part| div().pb(px(14.)).child(part))),
                ),
            )
            .child(
                buttons()
                    .child(close.on_click(|_, window, cx| close_dialog(window, cx)))
                    .child(copy.on_click(cx.listener(|this, _, _, cx| this.copy(cx)))),
            )
    }
}
