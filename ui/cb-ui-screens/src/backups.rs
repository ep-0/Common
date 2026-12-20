//! Settings, Backups: when the last one was made, going back to one, and adding the notes of an older copy.
//!
//! The app makes a backup a day by itself. Going back to one needs the notes closed, so it happens at the next start;
//! "Restart now" is there when the program around the screens offers it ([`set_restart`]).

use std::path::PathBuf;
use std::rc::Rc;

use cb_types::{BackupKind, BackupView, Backups, BroughtIn, CoreEvent, Restored, Timestamp, moment};
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors, px};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, Sizable as _};
use gpui_kit::{
    App, Context, FontWeight, Global, InteractiveElement as _, IntoElement, ParentElement as _, PathPromptOptions,
    Render, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div,
};

use crate::settings::page_title;

/// A restore done this long ago is no news any more.
const NEWS_FOR: i64 = 24;
/// Notes written since a backup are added to it when it is restored, as far back as the app remembers them.
const ADDED_AGAIN_FOR: i64 = 24 * 30;

/// Ends the program and starts it again.
struct Restart(Rc<dyn Fn(&mut Window, &mut App)>);

impl Global for Restart {}

/// Lets the Backups page offer "Restart now".
pub fn set_restart(cx: &mut App, restart: impl Fn(&mut Window, &mut App) + 'static) {
    cx.set_global(Restart(Rc::new(restart)));
}

/// "Restart now", where the program around the screens can do that.
pub(crate) fn restart_button(id: &'static str, cx: &App) -> Option<Button> {
    let restart = Rc::clone(&cx.try_global::<Restart>()?.0);
    let button = Button::new(id).label("Restart now").small().primary();
    Some(button.on_click(move |_, window, cx| restart(window, cx)))
}

pub struct BackupsPage {
    /// `None` until it is read.
    pub shown: Option<Backups>,
    /// The backup the person is asked about.
    pub asking: Option<String>,
    making: bool,
    bringing_in: bool,
    /// What came of "Back up now" and of bringing in notes, next to each.
    backup_says: Option<SharedString>,
    pub bring_in_says: Option<SharedString>,
    _sub: Subscription,
}

impl BackupsPage {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let sub = cb_ui_kit::events::subscribe(cx, |this: &mut Self, ev, cx| {
            if matches!(ev, CoreEvent::BackupsChanged) {
                this.reload(cx);
            }
        });
        let page = BackupsPage {
            shown: None,
            asking: None,
            making: false,
            bringing_in: false,
            backup_says: None,
            bring_in_says: None,
            _sub: sub,
        };
        page.reload(cx);
        page
    }

    fn reload(&self, cx: &mut Context<Self>) {
        let backups = cb_ui_kit::core(cx).backups();
        cx.spawn(async move |this, cx| {
            let Ok(new) = backups.await else { return };
            this.update(cx, |this, cx| {
                this.shown = Some(new);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn back_up_now(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.making, true) {
            return;
        }
        self.backup_says = None;
        let made = cb_ui_kit::core(cx).back_up_now();
        cx.spawn(async move |this, cx| {
            let made = made.await;
            this.update(cx, |this, cx| {
                this.making = false;
                this.backup_says = made.err().map(|e| e.to_string().into());
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Restores `backup` at the next start, or not after all; `then` follows when that is written down.
    fn restore(
        &mut self,
        backup: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Window, &mut App) + 'static,
    ) {
        let asked = cb_ui_kit::core(cx).restore_at_next_start(backup);
        self.asking = None;
        cx.spawn_in(window, async move |this, cx| {
            let asked = asked.await;
            this.update_in(cx, |this, window, cx| match asked {
                Ok(()) => then(window, cx),
                Err(e) => {
                    this.backup_says = Some(e.to_string().into());
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn choose_folder(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Bring in notes".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(folders))) = chosen.await else { return };
            let Some(folder) = folders.into_iter().next() else { return };
            this.update(cx, |this, cx| this.bring_in(folder, cx)).ok();
        })
        .detach();
    }

    pub fn bring_in(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.bringing_in, true) {
            return;
        }
        self.bring_in_says = None;
        let added = cb_ui_kit::core(cx).bring_in_notes(folder);
        cx.spawn(async move |this, cx| {
            let added = added.await;
            this.update(cx, |this, cx| {
                this.bringing_in = false;
                this.bring_in_says = Some(match added {
                    Ok(added) => say_added(added).into(),
                    Err(e) => e.to_string().into(),
                });
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn render_row(&self, b: &BackupView, now: Timestamp, cx: &mut Context<Self>) -> impl IntoElement {
        let when = moment(b.taken_at, now);
        let about = match (b.kind, b.essays) {
            (BackupKind::BeforeRestore, _) => Some("Before going back to an earlier one"),
            (BackupKind::BeforeUpdate, _) => Some("Before an update; notes only"),
            (_, false) => Some("Without essays"),
            _ => None,
        };
        let id = b.id.clone();
        let asking = self.asking.as_ref() == Some(&b.id);
        div()
            .id(SharedString::from(format!("backup {}", b.id)))
            .role(Role::Group)
            .aria_label(format!("Backup from {when}"))
            .border_b_1()
            .border_color(c(colors::BORDER))
            .py(px(6.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_x(px(10.))
                            .child(capital(&when))
                            .children(about.map(shell::muted)),
                    )
                    .child(
                        Button::new(SharedString::from(format!("restore {id}")))
                            .label("Restore")
                            .small()
                            .ghost()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.asking = if asking { None } else { Some(id.clone()) };
                                cx.notify();
                            })),
                    ),
            )
            .children(asking.then(|| self.render_question(b, &when, now, cx)))
    }

    fn render_question(&self, b: &BackupView, when: &str, now: Timestamp, cx: &mut Context<Self>) -> impl IntoElement {
        let mut text = format!("Your notes and dialogues go back to how they were {when}.");
        if now.duration_since(b.taken_at).as_hours() < ADDED_AGAIN_FOR {
            text.push_str(" Notes written since then are added to them.");
        }
        if b.essays {
            text.push_str(" Essays that are gone come back, and none is overwritten.");
        }
        text.push_str(" What you have now is backed up first, so you can return to it.");
        let restart = cx.try_global::<Restart>().map(|r| Rc::clone(&r.0));
        let button = |id: &'static str, label: &'static str| Button::new(id).label(label).small();
        let (now_id, later_id) = (b.id.clone(), b.id.clone());
        let offer_restart = restart.is_some();
        let later = button("restore-later", if offer_restart { "At the next start" } else { "Restore at the next start" });
        shell::card()
            .id("restore-question")
            .role(Role::Group)
            .aria_label("Restore this backup?")
            .mb(px(6.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(text)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .children(restart.map(|restart| {
                        button("restore-now", "Restart and restore").primary().on_click(cx.listener(
                            move |this, _, window, cx| {
                                let restart = Rc::clone(&restart);
                                this.restore(Some(now_id.clone()), window, cx, move |window, cx| restart(window, cx));
                            },
                        ))
                    }))
                    .child(if offer_restart { later.outline() } else { later.primary() }.on_click(cx.listener(
                        move |this, _, window, cx| this.restore(Some(later_id.clone()), window, cx, |_, _| {}),
                    )))
                    .child(button("restore-cancel", "Cancel").ghost().on_click(cx.listener(|this, _, _, cx| {
                        this.asking = None;
                        cx.notify();
                    }))),
            )
    }

    /// A restore that waits for the next start.
    fn render_pending(&self, when: &str, cx: &mut Context<Self>) -> impl IntoElement {
        shell::card()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(format!(
                "When {} starts next, your notes go back to how they were {when}.",
                cb_types::APP_NAME
            ))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .children(restart_button("restart-now", cx))
                    .child(Button::new("restore-not").label("Don't restore").small().outline().on_click(cx.listener(
                        |this, _, window, cx| this.restore(None, window, cx, |_, _| {}),
                    ))),
            )
    }
}

/// What was added, in a sentence.
fn say_added(b: BroughtIn) -> String {
    let some = |n: u64, one: &str, many: &str| match n {
        0 => None,
        1 => Some(format!("1 {one}")),
        n => Some(format!("{n} {many}")),
    };
    let parts: Vec<String> =
        [some(b.notes, "note", "notes"), some(b.dialogues, "dialogue", "dialogues")].into_iter().flatten().collect();
    if parts.is_empty() { "You already have everything in that copy.".into() } else { format!("Added {}.", parts.join(" and ")) }
}

/// What the last restore did, in a few sentences.
fn say_restored(r: &Restored, now: Timestamp) -> String {
    let mut text = format!("Your notes are back as they were {}.", moment(r.from, now));
    match r.essays_back {
        0 => {}
        1 => text.push_str(" One essay that was gone is back."),
        n => text.push_str(&format!(" {n} essays that were gone are back.")),
    }
    match r.essays_beside {
        0 => {}
        1 => text.push_str(" One essay has changed since, so its older version is beside it in your essays folder."),
        n => text.push_str(&format!(
            " {n} essays have changed since, so their older versions are beside them in your essays folder."
        )),
    }
    if r.essays_failed > 0 {
        text.push_str(" Some essays could not be put back; they are in the essays folder of the backup.");
    }
    text
}

fn capital(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

impl Render for BackupsPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Timestamp::now();
        let shown = self.shown.clone().unwrap_or_default();
        let last = match (&self.shown, shown.list.iter().find(|b| b.kind != BackupKind::BeforeUpdate)) {
            (None, _) => "Looking…".into(),
            (_, Some(b)) => format!("Last backup {}", moment(b.taken_at, now)),
            (_, None) => "No backup yet".to_string(),
        };
        let pending = shown.pending.as_ref().map(|id| {
            let when = shown.list.iter().find(|b| &b.id == id).map(|b| moment(b.taken_at, now));
            self.render_pending(when.as_deref().unwrap_or("in the backup you chose"), cx).into_any_element()
        });
        let restored = shown
            .restored
            .as_ref()
            .filter(|r| now.duration_since(r.at).as_hours() < NEWS_FOR)
            .map(|r| shell::card().child(say_restored(r, now)));
        let rows: Vec<_> = shown.list.iter().map(|b| self.render_row(b, now, cx).into_any_element()).collect();
        let heading = |text: &'static str| div().font_weight(FontWeight::MEDIUM).text_color(c(colors::TEXT)).child(text);
        let problem = self.backup_says.clone().or_else(|| shown.problem.clone().map(SharedString::from));
        let folder = shown.folder.clone();
        div()
            .flex()
            .flex_col()
            .gap(px(22.))
            .child(
                div().flex().flex_col().gap(px(8.)).child(page_title("Backups")).child(shell::muted(format!(
                    "{} keeps a copy of your notes, dialogues, essays and settings every day.",
                    cb_types::APP_NAME
                ))),
            )
            .children(restored)
            .children(pending)
            .child(
                shell::card()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(div().font_weight(FontWeight::MEDIUM).child(last))
                            .children(problem.map(shell::muted)),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(
                                Button::new("open-backups")
                                    .label("Open folder")
                                    .small()
                                    .ghost()
                                    .disabled(shown.list.is_empty())
                                    .on_click(move |_, _, cx| cx.open_with_system(&folder)),
                            )
                            .child(
                                Button::new("back-up-now")
                                    .label(if self.making { "Backing up…" } else { "Back up now" })
                                    .small()
                                    .outline()
                                    .loading(self.making)
                                    .on_click(cx.listener(|this, _, _, cx| this.back_up_now(cx))),
                            ),
                    ),
            )
            .children((!rows.is_empty()).then(|| {
                div().flex().flex_col().gap(px(4.)).child(heading("Go back to an earlier one")).children(rows)
            }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(heading("Notes from another copy"))
                    .child(shell::muted(
                        "Adds the notes and dialogues of an older folder, or of another PC, to the ones here.",
                    ))
                    .child(
                        div().flex().child(
                            Button::new("bring-in")
                                .label(if self.bringing_in { "Adding…" } else { "Bring in notes from an older copy…" })
                                .small()
                                .outline()
                                .loading(self.bringing_in)
                                .on_click(cx.listener(|this, _, _, cx| this.choose_folder(cx))),
                        ),
                    )
                    .children(self.bring_in_says.clone().map(|text| {
                        div().id("brought-in").role(Role::Status).aria_label(text.clone()).child(shell::muted(text))
                    })),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_what_was_added() {
        let say = |notes, dialogues| say_added(BroughtIn { notes, dialogues });
        assert_eq!(say(0, 0), "You already have everything in that copy.");
        assert_eq!(say(1, 0), "Added 1 note.");
        assert_eq!(say(12, 2), "Added 12 notes and 2 dialogues.");
        assert_eq!(say(0, 1), "Added 1 dialogue.");
    }
}
