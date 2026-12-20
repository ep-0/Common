//! Settings, Writing: where essays are kept. Another folder is used from the next start on, and the essays there are go
//! along only if the person says so.

use std::path::PathBuf;

use cb_types::EssaysFolder;
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors, px};
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{
    Context, FontWeight, IntoElement, ParentElement as _, PathPromptOptions, Render, Styled as _, Window, div,
};

use crate::backups::restart_button;

pub struct EssaysFolderPicker {
    /// `None` until it is read.
    pub shown: Option<EssaysFolder>,
    /// The folder the person chose, while they are asked about the essays there are.
    pub asking: Option<PathBuf>,
    error: Option<String>,
}

impl EssaysFolderPicker {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let folder = cb_ui_kit::core(cx).essays_folder();
        cx.spawn(async move |this, cx| {
            let Ok(folder) = folder.await else { return };
            this.update(cx, |this, cx| {
                this.shown.get_or_insert(folder);
                cx.notify();
            })
            .ok();
        })
        .detach();
        EssaysFolderPicker { shown: None, asking: None, error: None }
    }

    fn choose(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Keep essays here".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(folders))) = chosen.await else { return };
            let Some(folder) = folders.into_iter().next() else { return };
            this.update(cx, |this, cx| this.ask_about(folder, cx)).ok();
        })
        .detach();
    }

    pub fn ask_about(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        self.error = None;
        self.asking = self.shown.as_ref().is_some_and(|s| s.now != folder).then_some(folder);
        if self.asking.is_none() {
            // The folder in use: nothing is to change.
            self.keep_present(cx);
        }
        cx.notify();
    }

    fn keep_present(&mut self, cx: &mut Context<Self>) {
        if let Some(now) = self.shown.as_ref().filter(|s| s.next.is_some()).map(|s| s.now.clone()) {
            self.keep_in(now, false, cx);
        }
    }

    pub fn keep_in(&mut self, folder: PathBuf, move_them: bool, cx: &mut Context<Self>) {
        self.asking = None;
        let kept = cb_ui_kit::core(cx).keep_essays_in(folder, move_them);
        cx.spawn(async move |this, cx| {
            let kept = kept.await;
            this.update(cx, |this, cx| {
                match kept {
                    Ok(folder) => this.shown = Some(folder),
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }
}

impl Render for EssaysFolderPicker {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shown = self.shown.clone().unwrap_or_default();
        let buttons = || div().flex().flex_row().flex_wrap().gap(px(8.));
        let below = if let Some(folder) = self.asking.clone() {
            let there = folder.clone();
            Some(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(div().child(format!("Keep essays in {}?", folder.display())))
                    .child(shell::muted(
                        "Essays that stay in the old folder are still listed, but no longer backed up.",
                    ))
                    .child(
                        buttons()
                            .child(
                                Button::new("move-essays")
                                    .label("Move them too")
                                    .tooltip("Moves the essays there are. Nothing in the new folder is replaced.")
                                    .small()
                                    .primary()
                                    .on_click(cx.listener(move |s, _, _, cx| s.keep_in(folder.clone(), true, cx))),
                            )
                            .child(
                                Button::new("leave-essays").label("Only new essays").small().outline().on_click(
                                    cx.listener(move |s, _, _, cx| s.keep_in(there.clone(), false, cx)),
                                ),
                            )
                            .child(Button::new("same-folder").label("Cancel").small().ghost().on_click(cx.listener(
                                |s, _, _, cx| {
                                    s.asking = None;
                                    cx.notify();
                                },
                            ))),
                    ),
            )
        } else if let Some(next) = &shown.next {
            let what = if shown.moves { "Your essays move to" } else { "New essays go to" };
            Some(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(format!("{what} {} when {} starts again.", next.display(), cb_types::APP_NAME))
                    .child(
                        buttons()
                            .children(restart_button("restart-for-essays", cx))
                            .child(Button::new("keep-folder").label("Don't change").small().outline().on_click(
                                cx.listener(|s, _, _, cx| s.keep_present(cx)),
                            )),
                    ),
            )
        } else {
            shown.left.as_ref().map(|left| {
                let what = if left.essays == 1 { "1 essay" } else { &format!("{} essays", left.essays) };
                div().child(shell::muted(format!(
                    "{what} could not be moved and stayed in {}. You can go on using them there.",
                    left.folder.display()
                )))
            })
        };
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(div().font_weight(FontWeight::MEDIUM).text_color(c(colors::TEXT)).child("Where essays are kept"))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.))
                    .child(div().min_w_0().truncate().text_color(c(colors::TEXT_NAV)).child(shown.now.display().to_string()))
                    .child(
                        Button::new("essays-folder")
                            .label("Change")
                            .accessibility_label("Change where essays are kept")
                            .small()
                            .ghost()
                            .on_click(cx.listener(|s, _, _, cx| s.choose(cx))),
                    ),
            )
            .children(below)
            .children(self.error.clone().map(|e| div().text_size(px(12.5)).text_color(c(colors::ERROR)).child(e)))
    }
}
