//! The new notes one at a time: keep it, change it, use it in an essay or archive it, and then the next one. Part of the
//! Common Book page, which passes the keys on.

use std::rc::Rc;

use cb_types::{EntryDetail, EntryId, EntryKind, EntryPatch, EntryQuery, SortDir};
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors, px};
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, EntityId, FocusHandle, Focusable as _, Global, InteractiveElement as _,
    IntoElement, KeyDownEvent, ParentElement as _, Render, Role, StatefulInteractiveElement as _, Styled as _,
    Subscription, Task, WeakEntity, Window, div,
};

use crate::essay::{last_essay, readings};
use crate::{kind_icon, kind_name, set_status};

type Close = Rc<dyn Fn(&mut Window, &mut App)>;

/// What was done with a note, as Undo takes it back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Did {
    Kept,
    Archived,
}

/// A note being changed.
struct Edit {
    id: EntryId,
    before: String,
    input: Entity<TextareaState>,
    _sub: Subscription,
}

pub struct Review {
    /// The page it is on.
    page: EntityId,
    /// The page's own, so that the keys work when nothing in here has the keyboard.
    focus: FocusHandle,
    close: Close,
    /// The notes of this sitting, oldest first; `None` until they are read.
    pub notes: Option<Vec<EntryId>>,
    pub at: usize,
    pub detail: Option<EntryDetail>,
    edit: Option<Edit>,
    /// The last one, which Undo takes back.
    did: Option<(EntryId, Did)>,
    hint: Option<&'static str>,
    all_readings: bool,
    busy: bool,
    _load: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

/// The open one, for when the window closes.
#[derive(Default)]
struct Open(Option<WeakEntity<Review>>);

impl Global for Open {}

/// Writes a change of a note that was not saved yet: the window is closing.
pub(crate) fn save_open(cx: &App) -> Option<cb_api::Pending<u32>> {
    cx.try_global::<Open>()?.0.as_ref()?.upgrade()?.read(cx).keep_edit(cx)
}

impl Review {
    pub fn new(page: EntityId, focus: FocusHandle, close: Close, cx: &mut Context<Self>) -> Self {
        let events = cb_ui_kit::events::subscribe(cx, |this: &mut Review, ev, cx| {
            use cb_types::CoreEvent as E;
            let changed = match ev {
                E::EntryUpdated(s) => s.id,
                E::RefinementReady { entry, .. } | E::Resources { entry, .. } => *entry,
                _ => return,
            };
            if this.current() == Some(changed) {
                this.load(cx);
            }
        });
        // The core writes it whether or not anyone waits for the answer.
        let closed = cx.on_release(|this, cx| drop(this.keep_edit(cx)));
        cx.default_global::<Open>().0 = Some(cx.weak_entity());
        let mut r = Review {
            page,
            focus,
            close,
            notes: None,
            at: 0,
            detail: None,
            edit: None,
            did: None,
            hint: None,
            all_readings: false,
            busy: false,
            _load: None,
            _subs: vec![events, closed],
        };
        r.look_for_more(cx);
        r
    }

    fn current(&self) -> Option<EntryId> {
        self.notes.as_ref()?.get(self.at).copied()
    }

    /// The notes nobody has looked at, after the ones of this sitting.
    fn look_for_more(&mut self, cx: &mut Context<Self>) {
        let q = EntryQuery { inbox: true, dir: SortDir::Asc, limit: 500, ..EntryQuery::default() };
        let new = cb_ui_kit::core(cx).query_entries(q);
        self._load = Some(cx.spawn(async move |this, cx| {
            let new = new.await.map(|page| page.items).unwrap_or_default();
            this.update(cx, |this, cx| {
                let notes = this.notes.get_or_insert_default();
                let more: Vec<EntryId> = new.iter().map(|e| e.id).filter(|id| !notes.contains(id)).collect();
                notes.extend(more);
                if this.current().is_some() {
                    this.load(cx);
                }
                cx.notify();
            })
            .ok();
        }));
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.current() else { return };
        let detail = cb_ui_kit::core(cx).entry_detail(id);
        self._load = Some(cx.spawn(async move |this, cx| {
            let Ok(detail) = detail.await else { return };
            this.update(cx, |this, cx| {
                if this.current() != Some(id) {
                    return;
                }
                if detail.is_none() {
                    // Deleted meanwhile.
                    this.notes.get_or_insert_default().remove(this.at);
                    this.show(this.at, cx);
                    return;
                }
                this.detail = detail;
                cx.notify();
            })
            .ok();
        }));
    }

    fn show(&mut self, at: usize, cx: &mut Context<Self>) {
        self.at = at;
        self.detail = None;
        self.hint = None;
        self.all_readings = false;
        if self.current().is_some() {
            self.load(cx);
        } else {
            self.look_for_more(cx);
        }
        cx.notify();
    }

    pub fn back(&mut self, cx: &mut Context<Self>) {
        if self.at > 0 && !self.busy {
            self.show(self.at - 1, cx);
        }
    }

    pub fn keep(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.act(Did::Kept, window, cx);
    }

    pub fn archive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.act(Did::Archived, window, cx);
    }

    fn act(&mut self, did: Did, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.current() else { return };
        let patch = EntryPatch {
            reviewed: Some(true),
            archived: (did == Did::Archived).then_some(true),
            ..EntryPatch::default()
        };
        self.patch(id, patch, window, cx, move |this, cx| {
            this.did = Some((id, did));
            this.show(this.at + 1, cx);
        });
    }

    /// Takes the last one back: the note is new again, and here.
    pub fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, did)) = self.did else { return };
        let patch = EntryPatch {
            reviewed: Some(false),
            archived: (did == Did::Archived).then_some(false),
            ..EntryPatch::default()
        };
        self.patch(id, patch, window, cx, move |this, cx| {
            this.did = None;
            if let Some(at) = this.notes.as_ref().and_then(|n| n.iter().position(|n| *n == id)) {
                this.show(at, cx);
            }
        });
    }

    fn patch(
        &mut self,
        id: EntryId,
        patch: EntryPatch,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
    ) {
        if std::mem::replace(&mut self.busy, true) {
            return;
        }
        let done = cb_ui_kit::core(cx).patch_entry(id, patch);
        cx.spawn_in(window, async move |this, cx| {
            let done = done.await;
            this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match done {
                    Ok(_) => then(this, cx),
                    Err(e) => set_status(window, cx, format!("Couldn't change the note: {}", e.title)),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Puts the note into the essay that was open last.
    pub fn use_it(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.detail.as_ref().filter(|_| !self.busy) else { return };
        let (id, kind) = (d.summary.id, d.summary.kind);
        let Some(essay) = last_essay(cx) else {
            self.hint = Some("Open the essay it belongs in first, then come back here.");
            cx.notify();
            return;
        };
        let title = essay.read(cx).title();
        essay.update(cx, |e, cx| e.insert_note(id, kind, window, cx));
        set_status(window, cx, format!("Inserted in {title}"));
        // What it takes to undo this is in the essay.
        self.did = None;
        self.show(self.at + 1, cx);
    }

    pub fn start_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.detail.as_ref().filter(|_| !self.busy && self.edit.is_none()) else { return };
        // What is shown is what is changed, be it their words or a rewording.
        let (id, before) = (d.summary.id, d.summary.display_text.clone());
        let input = cx.new(|cx| TextareaState::new(window, cx).rows(6).default_value(before.clone()));
        let sub = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { secondary: true, .. } = ev {
                this.save_edit(window, cx);
            }
        });
        window.focus(&input.focus_handle(cx), cx);
        self.edit = Some(Edit { id, before, input, _sub: sub });
        self.hint = None;
        cx.notify();
    }

    /// The text box of the note being changed.
    pub fn editing(&self) -> Option<&Entity<TextareaState>> {
        self.edit.as_ref().map(|e| &e.input)
    }

    /// What was changed and not saved yet.
    fn changed(&self, cx: &App) -> Option<(EntryId, String)> {
        let e = self.edit.as_ref()?;
        let text = e.input.read(cx).value().trim().to_string();
        (!text.is_empty() && text != e.before.trim()).then_some((e.id, text))
    }

    /// Saves a change that is cut off: the page or the window closes. The note's earlier text stays in its history.
    fn keep_edit(&self, cx: &App) -> Option<cb_api::Pending<u32>> {
        let (id, text) = self.changed(cx).filter(|_| !self.busy)?;
        Some(cb_ui_kit::core(cx).edit_original(id, text))
    }

    pub fn save_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, text)) = self.changed(cx) else { return self.stop_edit(window, cx) };
        if std::mem::replace(&mut self.busy, true) {
            return;
        }
        let saved = cb_ui_kit::core(cx).edit_original(id, text);
        cx.spawn_in(window, async move |this, cx| {
            let saved = saved.await;
            this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match saved {
                    Ok(_) => {
                        this.stop_edit(window, cx);
                        this.load(cx);
                    }
                    Err(e) => set_status(window, cx, format!("Not saved yet: {}", e.title)),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn stop_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.edit = None;
        self.hint = None;
        if crate::in_use(self.page, cx) {
            self.focus.focus(window, cx);
        }
        cx.notify();
    }

    pub(crate) fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (key, held) = (ev.keystroke.key.as_str(), ev.keystroke.modifiers);
        if self.edit.is_some() {
            if key != "escape" {
                return;
            }
            if self.changed(cx).is_some() {
                self.hint = Some("Ctrl+Enter saves the change, Cancel drops it.");
                cx.notify();
            } else {
                self.stop_edit(window, cx);
            }
            return cx.stop_propagation();
        }
        // A held key repeats: one press, one note.
        if ev.is_held || held.alt || held.platform {
            return;
        }
        match key {
            "z" if held.control && !held.shift => self.undo(window, cx),
            _ if held.control => return,
            "k" => self.keep(window, cx),
            "e" => self.start_edit(window, cx),
            "u" => self.use_it(window, cx),
            "a" => self.archive(window, cx),
            "backspace" => self.back(cx),
            "escape" => Rc::clone(&self.close)(window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn render_note(&self, d: &EntryDetail, cx: &mut Context<Self>) -> impl IntoElement {
        let s = &d.summary;
        let quote = matches!(s.kind, EntryKind::Quote | EntryKind::Excerpt);
        let written = d.originals.iter().max_by_key(|o| o.version).map(|o| o.text.trim().to_owned()).unwrap_or_default();
        let text = div()
            .font_family(cb_ui_kit::families(cx).prose)
            .text_size(px(21.))
            .line_height(px(32.))
            .text_color(c(colors::TEXT_STRONG))
            .child(s.display_text.clone());
        let text = if quote { text.italic() } else { text };
        div()
            .id("new-note")
            .role(Role::Article)
            .aria_label(s.display_text.clone())
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .child(shell::icon(kind_icon(s.kind), 14., colors::TEXT_STATUS))
                    .child(shell::muted(kind_name(s.kind))),
            )
            .child(text)
            .children(s.author.clone().filter(|_| quote).map(|a| {
                div().text_size(px(14.5)).text_color(c(colors::TEXT_STATUS)).child(format!("— {a}"))
            }))
            .children((written != s.display_text.trim()).then(|| {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(shell::muted("As you wrote it"))
                    .child(div().text_size(px(14.)).line_height(px(22.)).text_color(c(colors::TEXT_BODY)).child(written))
            }))
            .children((!d.resources.is_empty()).then(|| {
                let more = cx.listener(|r: &mut Self, _: &gpui_kit::ClickEvent, _, cx| {
                    r.all_readings = !r.all_readings;
                    cx.notify();
                });
                div()
                    .pt(px(14.))
                    .border_t_1()
                    .border_color(c(colors::BORDER))
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(shell::muted("Further reading"))
                    .child(readings(&d.resources, crate::reading::from_note(d), self.all_readings, more))
            }))
    }

    fn render_edit(&self, input: &Entity<TextareaState>, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(Textarea::new(input).aria_label("The note"))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(8.))
                    .child(
                        Button::new("save-note")
                            .label(if self.busy { "Saving…" } else { "Save" })
                            .tooltip("Ctrl+Enter")
                            .small()
                            .primary()
                            .on_click(cx.listener(|r, _, window, cx| r.save_edit(window, cx))),
                    )
                    .child(
                        Button::new("cancel-note")
                            .label("Cancel")
                            .small()
                            .ghost()
                            .on_click(cx.listener(|r, _, window, cx| r.stop_edit(window, cx))),
                    ),
            )
    }

    fn render_actions(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let essay = last_essay(cx).map(|e| format!("Insert it in {} (U)", e.read(cx).title()));
        let button = |id: &'static str, label: &'static str, tip: String| {
            Button::new(id).label(label).tooltip(tip).small().ghost()
        };
        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(
                Button::new("keep-note")
                    .label("Keep")
                    .tooltip("Keep it as it is (K)")
                    .small()
                    .primary()
                    .on_click(cx.listener(|r, _, window, cx| r.keep(window, cx))),
            )
            .child(
                button("edit-note", "Edit", "Change the text (E)".into())
                    .on_click(cx.listener(|r, _, window, cx| r.start_edit(window, cx))),
            )
            .child(
                button("use-note", "Use in an essay", essay.unwrap_or_else(|| "Open an essay first (U)".into()))
                    .on_click(cx.listener(|r, _, window, cx| r.use_it(window, cx))),
            )
            .child(
                button("archive-note", "Archive", "Put it away (A)".into())
                    .on_click(cx.listener(|r, _, window, cx| r.archive(window, cx))),
            )
            .child(div().flex_1())
            .children((self.at > 0).then(|| {
                button("previous-note", "Back", "The note before this one (Backspace)".into())
                    .on_click(cx.listener(|r, _, _, cx| r.back(cx)))
            }))
    }
}

impl Render for Review {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let close = Rc::clone(&self.close);
        let over = self.notes.is_some() && self.current().is_none();
        let body = match (&self.edit, &self.detail) {
            (Some(e), _) => self.render_edit(&e.input.clone(), cx).into_any_element(),
            (None, Some(d)) => self.render_note(d, cx).into_any_element(),
            (None, None) if over => div()
                .text_size(px(17.))
                .text_color(c(colors::TEXT_NAV))
                .child(if self.at == 0 { "No new notes." } else { "That's all." })
                .into_any_element(),
            // Loading, for a moment.
            (None, None) => div().into_any_element(),
        };
        let undo = self.did.filter(|_| self.edit.is_none()).map(|(_, did)| {
            let what = if did == Did::Kept { "Kept ·" } else { "Archived ·" };
            div()
                .flex()
                .flex_row()
                .gap(px(6.))
                .text_size(px(12.5))
                .text_color(c(colors::TEXT_MUTED))
                .child(what)
                .child(
                    shell::pressable(div().id("undo-review"), Role::Button, "Undo: bring the last note back")
                        .text_color(c(colors::TEXT_NAV))
                        .hover(|s| s.underline())
                        .child("Undo")
                        .on_click(cx.listener(|r, _, window, cx| r.undo(window, cx))),
                )
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(shell::page_header(
                "New notes",
                Button::new("close-review")
                    .label("Done")
                    .tooltip("Back to the Common Book (Esc)")
                    .small()
                    .ghost()
                    .on_click(move |_, window, cx| close(window, cx)),
            ))
            .child(
                cb_ui_kit::scrolls(
                    div().id("review").flex_1().min_h_0().child(
                        div()
                            .w_full()
                            .max_w(px(680.))
                            .mx_auto()
                            .px(px(24.))
                            .pt(px(72.))
                            .pb(px(32.))
                            .flex()
                            .flex_col()
                            .gap(px(28.))
                            .child(body)
                            .children((self.edit.is_none() && self.detail.is_some()).then(|| self.render_actions(cx)))
                            .children(self.hint.map(shell::muted))
                            .children(undo),
                    ),
                ),
            )
    }
}
