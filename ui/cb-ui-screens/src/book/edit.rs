//! A note being changed, in the side panel of the Common Book: its text, title, kind and tags, and where a quotation
//! is from. What is typed stays when another note is looked at, and is written when the page or the window closes.

use std::cell::RefCell;

use cb_text::quotation;
use cb_types::{EntryDetail, EntryId, EntryKind, EntryPatch, EntryQuery, StatedSource};
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors, px};
use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, Context, Entity, EventEmitter, Focusable as _, InteractiveElement as _,
    IntoElement, KeyDownEvent, ParentElement as _, Render, Role, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div,
};

use super::BookScreen;
use crate::{Submit, cut, kind_name, set_status};

pub(crate) const CONTEXT: &str = "NoteForm";

const KINDS: [EntryKind; 7] = [
    EntryKind::Thought,
    EntryKind::Quote,
    EntryKind::Excerpt,
    EntryKind::Question,
    EntryKind::Observation,
    EntryKind::Insight,
    EntryKind::Reference,
];

/// Known tags offered for what is typed.
const OFFERED: usize = 4;

/// What a form was closed with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormDone {
    Saved,
    Cancelled,
}

/// What the person changed; nothing else is written.
#[derive(Clone, Debug, Default, PartialEq)]
struct Change {
    patch: Option<EntryPatch>,
    text: Option<String>,
}

pub struct NoteForm {
    id: EntryId,
    /// The note as it was when the form was opened.
    title_was: String,
    kind_was: EntryKind,
    tags_was: Vec<String>,
    source_was: StatedSource,
    /// The text the box began with.
    text_was: String,
    /// What the note shows, and the person's own words: a quotation is never a rewording.
    shown: String,
    original: String,
    pub text: Entity<TextareaState>,
    pub title: Entity<InputState>,
    pub kind: EntryKind,
    pub tags: Vec<String>,
    pub tag: Entity<InputState>,
    pub author: Entity<InputState>,
    pub work: Entity<InputState>,
    pub place: Entity<InputState>,
    /// The tags there are, the most used first.
    known: Vec<String>,
    busy: bool,
    error: Option<SharedString>,
    /// Cancelled: kept only so that it can be brought back.
    dropped: bool,
    /// Already written because something was closing.
    kept: RefCell<Option<Change>>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<FormDone> for NoteForm {}

impl NoteForm {
    pub fn new(d: &EntryDetail, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let s = &d.summary;
        let original = d.originals.iter().max_by_key(|o| o.version).map_or(&s.display_text, |o| &o.text).clone();
        let source = source_to_show(d);
        let shown = s.display_text.clone();
        let text = cx.new(|cx| TextareaState::new(window, cx).auto_grow(4, 400).default_value(shown.clone()));
        let field = |value: &str, hint: &'static str, window: &mut Window, cx: &mut Context<Self>| {
            let value = value.to_owned();
            cx.new(|cx| InputState::new(window, cx).placeholder(hint).default_value(value))
        };
        let title = field(&s.title, "", window, cx);
        let tag = field("", "Add a tag", window, cx);
        let author = field(source.author.as_deref().unwrap_or_default(), "", window, cx);
        let work = field(source.work.as_deref().unwrap_or_default(), "", window, cx);
        let place = field(source.place.as_deref().unwrap_or_default(), "Page, chapter or letter", window, cx);
        let mut subs = vec![cx.subscribe_in(&text, window, |this, _, ev: &InputEvent, window, cx| {
            this.on_input(ev, window, cx);
        })];
        for box_ in [&title, &author, &work, &place] {
            subs.push(cx.subscribe_in(box_, window, |this, _, ev: &InputEvent, window, cx| this.on_input(ev, window, cx)));
        }
        subs.push(cx.subscribe_in(&tag, window, |this, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::PressEnter { secondary: false, .. } => {
                let typed = this.tag.read(cx).value().to_string();
                this.add_tag(&typed, window, cx);
            }
            ev => this.on_input(ev, window, cx),
        }));
        // The core writes it whether or not anyone waits for the answer.
        subs.push(cx.on_release(|this, cx| drop(this.keep(cx))));
        let facets = cb_ui_kit::core(cx).facets(EntryQuery::default());
        cx.spawn(async move |this, cx| {
            let Ok(facets) = facets.await else { return };
            this.update(cx, |this, cx| {
                this.known = facets.tags.into_iter().map(|(tag, _)| tag).collect();
                cx.notify();
            })
            .ok();
        })
        .detach();
        let tags: Vec<String> = s.tags.iter().map(|t| t.name.clone()).collect();
        NoteForm {
            id: s.id,
            title_was: s.title.clone(),
            kind_was: s.kind,
            tags_was: tags.clone(),
            source_was: source,
            text_was: shown.clone(),
            shown,
            original,
            text,
            title,
            kind: s.kind,
            tags,
            tag,
            author,
            work,
            place,
            known: Vec::new(),
            busy: false,
            error: None,
            dropped: false,
            kept: RefCell::default(),
            _subs: subs,
        }
    }

    fn on_input(&mut self, ev: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            InputEvent::PressEnter { secondary: true, .. } => self.save(window, cx),
            InputEvent::Change => {
                self.error = None;
                cx.notify();
            }
            _ => {}
        }
    }

    fn source(&self, cx: &App) -> StatedSource {
        let typed = |field: &Entity<InputState>| Some(field.read(cx).value().to_string());
        StatedSource { author: typed(&self.author), work: typed(&self.work), place: typed(&self.place) }.tidy()
    }

    /// The tags with the one that is typed and not entered yet.
    fn all_tags(&self, cx: &App) -> Vec<String> {
        let mut tags = self.tags.clone();
        let typed = clean_tag(&self.tag.read(cx).value());
        if !typed.is_empty() && !has(&tags, &typed) {
            tags.push(typed);
        }
        tags
    }

    fn change(&self, cx: &App) -> Option<Change> {
        let title = self.title.read(cx).value().trim().to_string();
        let (tags, source) = (self.all_tags(cx), self.source(cx));
        let mut patch = EntryPatch {
            title: (!title.is_empty() && title != self.title_was).then_some(title),
            kind: (self.kind != self.kind_was).then_some(self.kind),
            source: (source != self.source_was).then_some(source),
            ..EntryPatch::default()
        };
        patch.tags_remove = self.tags_was.iter().filter(|t| !has(&tags, t)).cloned().collect();
        if !patch.tags_remove.is_empty() || tags.len() != self.tags_was.len() || tags.iter().any(|t| !has(&self.tags_was, t)) {
            // Whoever sorts out the tags means the ones they leave: the AI does not change them any more.
            patch.tags_add = tags;
        }
        let text = self.text.read(cx).value().trim_end().to_string();
        let text = (!text.trim().is_empty() && text != self.text_was.trim_end()).then_some(text);
        let patch = (patch != EntryPatch::default()).then_some(patch);
        (patch.is_some() || text.is_some()).then_some(Change { patch, text })
    }

    pub fn is_changed(&self, cx: &App) -> bool {
        self.change(cx).is_some()
    }

    /// Both at once, so that nothing is lost when the window closes in between.
    fn write(&self, change: Change, cx: &App) -> impl Future<Output = Result<(), cb_api::CoreError>> + Send + use<> {
        let core = cb_ui_kit::core(cx);
        let patch = change.patch.map(|p| core.patch_entry(self.id, p));
        let text = change.text.map(|t| core.edit_original(self.id, t));
        async move {
            if let Some(patch) = patch {
                patch.await?;
            }
            if let Some(text) = text {
                text.await?;
            }
            Ok(())
        }
    }

    /// Writes what was changed and not saved: the page or the window is closing. Earlier texts stay in the history.
    pub(crate) fn keep(&self, cx: &App) -> Option<cb_api::Pending<()>> {
        if self.dropped || self.busy {
            return None;
        }
        let change = self.change(cx)?;
        if self.kept.replace(Some(change.clone())).as_ref() == Some(&change) {
            return None;
        }
        let written = self.write(change, cx);
        let (done, waits) = cb_api::Pending::channel();
        cx.background_executor().spawn(async move { done.resolve(written.await) }).detach();
        Some(waits)
    }

    pub fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if self.text.read(cx).value().trim().is_empty() {
            self.error = Some("A note needs some text. Use Delete in its menu to remove it.".into());
            return cx.notify();
        }
        let Some(change) = self.change(cx) else {
            return cx.emit(FormDone::Saved);
        };
        self.busy = true;
        let written = self.write(change.clone(), cx);
        cx.spawn_in(window, async move |this, cx| {
            let written = written.await;
            this.update(cx, |this, cx| {
                this.busy = false;
                match written {
                    Ok(()) => {
                        this.kept.replace(this.change(cx).filter(|now| *now == change));
                        cx.emit(FormDone::Saved);
                    }
                    Err(e) => this.error = Some(format!("Not saved yet: {}. Try again.", e.title).into()),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        if !self.busy {
            self.dropped = true;
            cx.emit(FormDone::Cancelled);
        }
    }

    /// Of another kind. A quotation stays as it was written, so the box shows that if nobody has typed in it yet.
    pub fn set_kind(&mut self, kind: EntryKind, window: &mut Window, cx: &mut Context<Self>) {
        self.kind = kind;
        let now = self.text.read(cx).value().to_string();
        if now == self.text_was {
            self.text_was = if kind.is_verbatim() { self.original.clone() } else { self.shown.clone() };
            if now != self.text_was {
                let text = self.text_was.clone();
                self.text.update(cx, |t, cx| t.set_value(text, window, cx));
            }
        }
        cx.notify();
    }

    pub fn add_tag(&mut self, typed: &str, window: &mut Window, cx: &mut Context<Self>) {
        let name = clean_tag(typed);
        if !name.is_empty() && !has(&self.tags, &name) {
            // In the spelling it has elsewhere.
            let known = self.known.iter().find(|k| same(k, &name)).cloned();
            self.tags.push(known.unwrap_or(name));
        }
        self.tag.update(cx, |t, cx| t.set_value("", window, cx));
        cx.notify();
    }

    pub fn remove_tag(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if ix < self.tags.len() {
            self.tags.remove(ix);
            // Its button is gone, and the keyboard with it.
            self.tag.focus_handle(cx).focus(window, cx);
            cx.notify();
        }
    }

    /// Known tags that go on from what is typed.
    fn offered(&self, cx: &App) -> Vec<String> {
        let typed = clean_tag(&self.tag.read(cx).value()).to_lowercase();
        if typed.is_empty() {
            return Vec::new();
        }
        let open = |t: &&String| !has(&self.tags, t) && !same(t, &typed);
        let (begins, inside): (Vec<_>, Vec<_>) = self
            .known
            .iter()
            .filter(open)
            .filter(|t| t.to_lowercase().contains(&typed))
            .partition(|t| t.to_lowercase().starts_with(&typed));
        begins.into_iter().chain(inside).take(OFFERED).cloned().collect()
    }

    fn render_tags(&self, cx: &mut Context<Self>) -> AnyElement {
        let chips = self.tags.iter().enumerate().map(|(ix, name)| {
            div()
                .id(("form-tag", ix))
                .pl(px(8.))
                .pr(px(2.))
                .h(px(24.))
                .flex()
                .items_center()
                .gap(px(2.))
                .rounded(px(6.))
                .bg(c(colors::TAG))
                .text_size(px(12.))
                .text_color(c(colors::TEXT_NAV))
                .child(format!("#{name}"))
                .child(
                    shell::icon_button("remove", IconName::X, 20., colors::TEXT_MUTED, format!("Remove the tag {name}"))
                        .on_click(cx.listener(move |f, _, window, cx| f.remove_tag(ix, window, cx))),
                )
        });
        let chips: Vec<_> = chips.collect();
        let offered = self.offered(cx).into_iter().enumerate().map(|(ix, name)| {
            let add = name.clone();
            shell::pressable(div().id(("offered-tag", ix)), Role::Button, format!("Add the tag {name}"))
                .px(px(8.))
                .h(px(22.))
                .flex()
                .items_center()
                .rounded(px(6.))
                .text_size(px(12.))
                .text_color(c(colors::TEXT_NAV))
                .hover(|s| s.bg(c(colors::HOVER)))
                .child(format!("#{name}"))
                .on_click(cx.listener(move |f, _, window, cx| {
                    f.add_tag(&add, window, cx);
                    f.tag.focus_handle(cx).focus(window, cx);
                }))
        });
        let offered: Vec<_> = offered.collect();
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .children((!chips.is_empty()).then(|| div().flex().flex_row().flex_wrap().gap(px(6.)).children(chips)))
            .child(Input::new(&self.tag).small().aria_label("Add a tag"))
            .children((!offered.is_empty()).then(|| div().flex().flex_row().flex_wrap().gap(px(4.)).children(offered)))
            .into_any_element()
    }
}

/// The source as the person gave it, or as it was read off the text.
fn source_to_show(d: &EntryDetail) -> StatedSource {
    let known = d.source.clone().tidy();
    if known != StatedSource::default() {
        return known;
    }
    if let Some(said) = d.user_source.as_deref() {
        let (author, work, place) = if let Some((title, address)) = quotation::split_address(said) {
            match title {
                "" => (None, Some(address.to_owned()), None),
                title => (None, Some(title.to_owned()), Some(address.to_owned())),
            }
        } else {
            match quotation::split_source(said).as_slice() {
                [who, work, rest @ ..] => {
                    // The year of the work stays with it, and is no place in it.
                    let rest = rest.split_last().filter(|(y, _)| quotation::is_year(y)).map_or(rest, |(_, r)| r);
                    (Some(who.clone()), Some(work.clone()), Some(rest.join(", ")))
                }
                _ => (None, Some(said.to_owned()), None),
            }
        };
        return StatedSource { author, work, place }.tidy();
    }
    let read = d.analysis.as_ref().and_then(|a| a.quote.as_ref());
    read.map(|q| StatedSource { author: q.author.clone(), work: q.work.clone(), place: q.locator.clone() }.tidy())
        .unwrap_or_default()
}

fn clean_tag(typed: &str) -> String {
    typed.trim().trim_start_matches('#').trim().to_string()
}

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

fn has(tags: &[String], name: &str) -> bool {
    tags.iter().any(|t| same(t, name))
}

fn field(label: &'static str, control: impl IntoElement) -> gpui_kit::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(div().text_size(px(12.)).text_color(c(colors::TEXT_STATUS)).child(label))
        .child(control)
}

impl Render for NoteForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let kind = self.kind;
        let me = cx.entity().downgrade();
        let kind_menu = Button::new("form-kind")
            .label(kind_name(kind))
            .accessibility_label(format!("Kind of note: {}", kind_name(kind)))
            .small()
            .outline()
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                KINDS.into_iter().fold(menu, |menu, k| {
                    let me = me.clone();
                    menu.item(PopupMenuItem::new(kind_name(k)).checked(k == kind).on_click(move |_, window, cx| {
                        me.update(cx, |f, cx| f.set_kind(k, window, cx)).ok();
                    }))
                })
            });
        let from = kind.is_verbatim() || self.source_was != StatedSource::default();
        let text_label = if kind.is_verbatim() { "Text, as it was written" } else { "Text" };
        div()
            .id("note-form")
            .role(Role::Form)
            .aria_label("Edit note")
            .key_context(CONTEXT)
            .on_action(cx.listener(|f, _: &Submit, window, cx| f.save(window, cx)))
            .on_key_down(cx.listener(|f, ev: &KeyDownEvent, _, cx| {
                if ev.keystroke.key == "escape" {
                    cx.stop_propagation();
                    f.cancel(cx);
                }
            }))
            .size_full()
            .flex()
            .flex_col()
            .child(
                cb_ui_kit::scrolls(
                    div()
                        .id("form-fields")
                        .flex_1()
                        .min_h_0()
                        .px(px(16.))
                        .py(px(14.))
                        .flex()
                        .flex_col()
                        .gap(px(14.))
                        .child(field(text_label, Textarea::new(&self.text).aria_label("Text")))
                        .child(field("Title", Input::new(&self.title).small().aria_label("Title")))
                        .child(field("Kind", div().flex().child(kind_menu)))
                        .child(field("Tags", self.render_tags(cx)))
                        .children(from.then(|| {
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(14.))
                                .child(field("Author", Input::new(&self.author).small().aria_label("Author")))
                                .child(field("Work", Input::new(&self.work).small().aria_label("Work")))
                                .child(field("Place", Input::new(&self.place).small().aria_label("Place in the work")))
                        })),
                ),
            )
            .child(
                div()
                    .flex_none()
                    .px(px(16.))
                    .py(px(10.))
                    .border_t_1()
                    .border_color(c(colors::BORDER))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .children(self.error.clone().map(|e| {
                        div()
                            .id("form-error")
                            .role(Role::Alert)
                            .aria_label(e.clone())
                            .text_size(px(12.))
                            .text_color(c(colors::ERROR))
                            .child(e)
                    }))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(6.))
                            .child(
                                Button::new("form-save")
                                    .label(if self.busy { "Saving…" } else { "Save" })
                                    .tooltip("Save (Ctrl+Enter)")
                                    .small()
                                    .primary()
                                    .on_click(cx.listener(|f, _, window, cx| f.save(window, cx))),
                            )
                            .child(
                                Button::new("form-cancel")
                                    .label("Cancel")
                                    .tooltip("Cancel (Esc)")
                                    .small()
                                    .ghost()
                                    .on_click(cx.listener(|f, _, _, cx| f.cancel(cx))),
                            ),
                    ),
            )
    }
}

impl BookScreen {
    /// The form of the open note, if it is being changed.
    pub fn editing(&self) -> Option<&Entity<NoteForm>> {
        Some(&self.forms.get(&self.selected?)?.0)
    }

    /// Turns the panel of the open note into a form.
    pub fn edit_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu_open = false;
        let Some(d) = self.detail.as_ref().filter(|d| Some(d.summary.id) == self.selected) else { return };
        if self.editing().is_none() {
            let form = cx.new(|cx| NoteForm::new(d, window, cx));
            self.show_form(form, window, cx);
        }
    }

    fn show_form(&mut self, form: Entity<NoteForm>, window: &mut Window, cx: &mut Context<Self>) {
        let id = form.read(cx).id;
        let done = cx.subscribe_in(&form, window, move |this, _, done: &FormDone, window, cx| {
            this.form_done(id, *done, window, cx);
        });
        form.read(cx).text.focus_handle(cx).focus(window, cx);
        self.forms.insert(id, (form, done));
        cx.notify();
    }

    fn form_done(&mut self, id: EntryId, done: FormDone, window: &mut Window, cx: &mut Context<Self>) {
        let Some((form, _)) = self.forms.remove(&id) else { return };
        self.dropped = None;
        match done {
            FormDone::Cancelled if form.read(cx).is_changed(cx) => self.dropped = Some(form),
            FormDone::Cancelled => {}
            FormDone::Saved => {
                let in_trash = self.trashed.contains(&id);
                set_status(window, cx, if in_trash { "Saved. The note is still in the trash" } else { "Saved" });
                if self.selected == Some(id) {
                    // It stays open, even if it no longer belongs in this list.
                    self.unlisted = true;
                    self.load_detail(id, cx);
                }
                self.reload(cx);
            }
        }
        if self.selected == Some(id) && crate::in_use(cx.entity_id(), cx) {
            self.panel.focus(window, cx);
        }
        cx.notify();
    }

    /// Opens the form again as it was when it was cancelled.
    pub fn bring_back_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.dropped.take() else { return };
        form.update(cx, |f, _| f.dropped = false);
        self.show_form(form, window, cx);
    }

    /// Forms nobody typed in go when another note is opened; the others wait.
    pub(super) fn tidy_forms(&mut self, cx: &App) {
        let open = self.selected;
        self.forms.retain(|id, (form, _)| Some(*id) == open || form.read(cx).is_changed(cx));
    }

    /// After Cancel: what was typed is not gone.
    pub(super) fn render_dropped(&self, id: EntryId, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.dropped.as_ref().filter(|f| f.read(cx).id == id)?;
        let back = cx.listener(|b, _, window, cx| b.bring_back_changes(window, cx));
        Some(offer_line("Changes dropped", "bring-back", "Undo", "Undo: bring the changes back", back))
    }

    /// A note with changes that are not saved, while another is looked at.
    pub(super) fn render_waiting_form(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (id, form) = self.forms.iter().find(|(id, (f, _))| Some(**id) != self.selected && f.read(cx).is_changed(cx))?;
        let (id, title) = (*id, cut(&form.0.read(cx).title_was, 40));
        let show = cx.listener(move |b, _, _, cx| b.select(id, cx));
        Some(offer_line(format!("“{title}” is not saved yet"), "show-form", "Show", "Show the note that is not saved", show))
    }
}

/// Writes the notes that are being changed: the window is closing.
pub(crate) fn save_open_forms(cx: &App) -> Vec<cb_api::Pending<()>> {
    let Some(ws) = cb_ui_kit::Workspace::global(cx) else { return Vec::new() };
    let books = ws.read(cx).tabs.iter().filter_map(|t| t.view.view.clone().downcast::<BookScreen>().ok());
    books.flat_map(|b| b.read(cx).forms.values().filter_map(|(f, _)| f.read(cx).keep(cx)).collect::<Vec<_>>()).collect()
}

/// "Moved to trash · Undo": a quiet line on what happened, with the one thing to do about it.
pub(crate) fn offer_line(
    what: impl Into<SharedString>,
    id: &'static str,
    act: &'static str,
    name: &'static str,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .flex()
        .flex_row()
        .gap(px(6.))
        .text_size(px(12.5))
        .text_color(c(colors::TEXT_MUTED))
        .child(div().min_w_0().truncate().child(what.into()))
        .child("·")
        .child(
            shell::pressable(div().id(id), Role::Button, name)
                .flex_none()
                .text_color(c(colors::TEXT_NAV))
                .hover(|s| s.underline())
                .child(act)
                .on_click(on_click),
        )
        .into_any_element()
}
