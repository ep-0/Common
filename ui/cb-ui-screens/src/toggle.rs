//! A checkbox for one yes-or-no setting. It is saved as it is clicked, and follows a change made elsewhere.

use cb_types::CoreEvent;
use cb_types::settings::{Settings, SettingsEdit};
use cb_ui_kit::shell;
use cb_ui_kit::theme::px;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::{Context, IntoElement, ParentElement as _, Render, Styled as _, Subscription, Window, div};

use crate::set_status;

pub struct Toggle {
    label: &'static str,
    /// What it means, below it.
    about: &'static str,
    /// Where it is in the settings.
    field: &'static str,
    read: fn(&Settings) -> bool,
    /// `None` until it is loaded.
    pub on: Option<bool>,
    _sub: Subscription,
}

impl Toggle {
    pub fn new(
        label: &'static str,
        about: &'static str,
        field: &'static str,
        read: fn(&Settings) -> bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let sub = cb_ui_kit::events::subscribe(cx, |this: &mut Self, ev, cx| {
            if let CoreEvent::SettingsChanged(s) = ev {
                this.on = Some((this.read)(s));
                cx.notify();
            }
        });
        let settings = cb_ui_kit::core(cx).settings();
        cx.spawn(async move |this, cx| {
            let Ok(s) = settings.await else { return };
            this.update(cx, |this, cx| {
                this.on.get_or_insert((this.read)(&s));
                cx.notify();
            })
            .ok();
        })
        .detach();
        Toggle { label, about, field, read, on: None, _sub: sub }
    }

    pub fn set(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.on.replace(on);
        let saved = cb_ui_kit::core(cx).update_settings(SettingsEdit::set(self.field, on.into()));
        cx.spawn_in(window, async move |this, cx| {
            let Err(e) = saved.await else { return };
            this.update_in(cx, |this, window, cx| {
                this.on = before;
                set_status(window, cx, format!("Couldn't save the setting: {}", e.title));
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }
}

impl Render for Toggle {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                Checkbox::new(self.field)
                    .label(self.label)
                    .checked(self.on.unwrap_or(false))
                    .on_change(cx.listener(|this, on: &bool, window, cx| this.set(*on, window, cx))),
            )
            .child(div().pl(px(24.)).child(shell::muted(self.about)))
    }
}
