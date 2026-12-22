//! One earlier note to come back to, shown quietly where nothing else is: on the welcome page, and when no tab is open.

use cb_types::{CoreEvent, EarlierNote, EntryId, Timestamp};
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors, px};
use cb_ui_kit::{Screen, Workspace};
use gpui_kit::assets::IconName;
use gpui_kit::{
    App, AppContext as _, Context, Entity, Global, InteractiveElement as _, IntoElement, ParentElement as _, Render, Role,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window, div,
};

use crate::{BookScreen, set_status, with_workspace};

/// So many lines of it are shown.
const LINES: usize = 4;

pub struct Earlier {
    pub note: Option<EarlierNote>,
    /// The setting; `None` until it is read.
    on: Option<bool>,
    /// The hour the note was asked for, counted from 1970: the page can stay open overnight.
    asked: Option<i64>,
    _load: Option<Task<()>>,
    _sub: Subscription,
}

struct Shared(Entity<Earlier>);

impl Global for Shared {}

impl Earlier {
    /// Both pages show the same note.
    pub fn shared(cx: &mut App) -> Entity<Self> {
        if let Some(s) = cx.try_global::<Shared>() {
            return s.0.clone();
        }
        let this = cx.new(|cx| {
            let sub = cb_ui_kit::events::subscribe(cx, |this: &mut Self, ev, cx| {
                let shown = this.note.as_ref().map(|n| n.id);
                match ev {
                    CoreEvent::SettingsChanged(s) => this.on = Some(s.ui.earlier_note),
                    // Edited, archived or deleted.
                    CoreEvent::EntryUpdated(s) if shown == Some(s.id) => this.asked = None,
                    CoreEvent::EntryRemoved(id) if shown == Some(*id) => this.asked = None,
                    CoreEvent::ListsChanged => this.asked = None,
                    _ => return,
                }
                cx.notify();
            });
            Earlier { note: None, on: None, asked: None, _load: None, _sub: sub }
        });
        cx.set_global(Shared(this.clone()));
        this
    }

    /// Asks for today's note, once an hour: after midnight it is another one.
    fn look(&mut self, cx: &mut Context<Self>) {
        let hour = Timestamp::now().as_second().div_euclid(3600);
        if self.on == Some(false) || self.asked == Some(hour) {
            return;
        }
        self.asked = Some(hour);
        let core = cb_ui_kit::core(cx);
        let settings = self.on.is_none().then(|| core.settings());
        self._load = Some(cx.spawn(async move |this, cx| {
            if let Some(settings) = settings {
                let on = settings.await.map_or(true, |s| s.ui.earlier_note);
                let on = this.update(cx, |this, _| *this.on.get_or_insert(on)).unwrap_or(false);
                if !on {
                    return;
                }
            }
            let note = core.earlier_note(false).await.unwrap_or_default();
            this.update(cx, |this, cx| {
                this.note = note;
                cx.notify();
            })
            .ok();
        }));
    }

    /// Not again today.
    pub fn hide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.note = None;
        let hidden = cb_ui_kit::core(cx).hide_earlier_note();
        cx.spawn_in(window, async move |this, cx| {
            let Err(e) = hidden.await else { return };
            this.update_in(cx, |_, window, cx| set_status(window, cx, e.title)).ok();
        })
        .detach();
        cx.notify();
    }
}

/// Shows a note on the notes page.
pub(crate) fn open_note(id: EntryId, window: &mut Window, cx: &mut App) {
    with_workspace(window, cx, move |ws, window, cx| {
        ws.open(Screen::Book, window, cx);
        let book = ws.tabs.iter().find_map(|t| t.view.view.clone().downcast::<BookScreen>().ok());
        if let Some(book) = book {
            book.update(cx, |b, cx| {
                // Going through the new notes would hide it. A change in one of them is saved as that closes.
                b.review = None;
                // So would two notes side by side.
                b.pairing = None;
                b.select(id, cx);
            });
        }
    });
}

/// "An earlier note" in the palette: another one each time.
pub(crate) fn open_another(window: &mut Window, cx: &mut App) {
    let Some(ws) = Workspace::global(cx) else { return };
    let note = cb_ui_kit::core(cx).earlier_note(true);
    ws.update(cx, |_, cx| {
        cx.spawn_in(window, async move |ws, cx| {
            let note = note.await;
            ws.update_in(cx, |_, window, cx| match note {
                Ok(Some(note)) => open_note(note.id, window, cx),
                Ok(None) => set_status(window, cx, "There are no notes from more than two weeks ago to show yet"),
                Err(e) => set_status(window, cx, e.title),
            })
            .ok();
        })
        .detach();
    });
}

impl Render for Earlier {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Here, because the page shown when nothing is open is never told that it is.
        self.look(cx);
        let Some(note) = self.note.as_ref().filter(|_| self.on != Some(false)) else { return div() };
        let id = note.id;
        let words = crate::source::words(&note.text);
        let words = words.lines().filter(|l| !l.trim().is_empty()).take(LINES).collect::<Vec<_>>().join("\n");
        let when = note.when(Timestamp::now());
        div()
            .w_full()
            .flex()
            .flex_row()
            .items_start()
            .gap(px(4.))
            .child(
                shell::pressable(div().id("earlier-note"), Role::Button, format!("{when}: {words}"))
                    .flex_1()
                    .min_w_0()
                    .px(px(10.))
                    .py(px(8.))
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .rounded(px(8.))
                    .hover(|s| s.bg(c(colors::HOVER)))
                    .child(shell::muted(when))
                    .child(
                        div()
                            .font_family(cb_ui_kit::families(cx).prose)
                            .text_size(px(15.))
                            .line_height(px(23.))
                            .text_color(c(colors::TEXT_BODY))
                            .line_clamp(LINES)
                            .child(words),
                    )
                    .on_click(move |_, window, cx| open_note(id, window, cx)),
            )
            .child(
                shell::icon_button("hide-earlier", IconName::X, 24., colors::TEXT_MUTED, "Hide for today")
                    .on_click(cx.listener(|this, _, window, cx| this.hide(window, cx))),
            )
    }
}
