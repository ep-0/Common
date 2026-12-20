//! Readings kept for later: "Read later" next to every reading that was found, and the "To read" part of the notes page
//! with everything that was kept. There is one list for the whole app.

use cb_api::Pending;
use cb_types::{CoreEvent, EntryDetail, EntryId, NoteSource, ReadingFrom, ReadingItem, Resource, Timestamp, same_reading};
use cb_ui_kit::shell;
use cb_ui_kit::theme::{Token, c, colors, px};
use gpui_kit::assets::IconName;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, FontWeight, Global, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, Role, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, Subscription,
    Task, Window, div,
};

use crate::essay::source_row;
use crate::{capture, set_status};

pub struct ReadingList {
    /// The last added first. `None` until it is read.
    pub items: Option<Vec<ReadingItem>>,
    /// The part with what was read is unfolded.
    pub read_open: bool,
    /// What was changed last, as it was before, and what was done to it.
    pub undo: Option<(ReadingItem, &'static str)>,
    _load: Option<Task<()>>,
    _sub: Subscription,
}

struct Shared(Entity<ReadingList>);

impl Global for Shared {}

impl ReadingList {
    pub fn shared(cx: &mut App) -> Entity<Self> {
        if let Some(s) = cx.try_global::<Shared>() {
            return s.0.clone();
        }
        let list = cx.new(|cx| {
            let sub = cb_ui_kit::events::subscribe(cx, |this: &mut Self, ev, cx| {
                let changed = match ev {
                    CoreEvent::ReadingListChanged | CoreEvent::ListsChanged => true,
                    // The note a reading came from went to the trash, or has another title.
                    CoreEvent::EntryRemoved(id) => this.came_from(*id),
                    CoreEvent::EntryUpdated(s) => this.came_from(s.id),
                    _ => false,
                };
                if changed {
                    this.reload(cx);
                }
            });
            let mut list = ReadingList { items: None, read_open: false, undo: None, _load: None, _sub: sub };
            list.reload(cx);
            list
        });
        cx.set_global(Shared(list.clone()));
        list
    }

    fn came_from(&self, note: EntryId) -> bool {
        self.items.iter().flatten().any(|i| i.from.as_ref().is_some_and(|f| f.note == note))
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let items = cb_ui_kit::core(cx).reading_list();
        self._load = Some(cx.spawn(async move |this, cx| {
            let Ok(items) = items.await else { return };
            this.update(cx, |this, cx| {
                this.items = Some(items);
                cx.notify();
                // Several pages show a part of it, and none of them is told.
                cx.refresh_windows();
            })
            .ok();
        }));
    }

    /// `reading` as it stands on the list, if it is still to be read.
    pub fn waiting(&self, reading: &Resource) -> Option<&ReadingItem> {
        self.items.iter().flatten().find(|i| i.read_at.is_none() && same_reading(&i.resource, reading))
    }

    /// Says it when a change did not work.
    fn told<T: 'static>(&self, change: Pending<T>, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let Err(e) = change.await else { return };
            this.update_in(cx, |_, window, cx| set_status(window, cx, e.title)).ok();
        })
        .detach();
        cx.notify();
    }

    fn put(&mut self, item: ReadingItem, window: &mut Window, cx: &mut Context<Self>) {
        let change = cb_ui_kit::core(cx).put_on_reading_list(item);
        self.told(change, window, cx);
    }

    /// "Read later", or off the list again.
    pub fn toggle(&mut self, reading: &Resource, from: Option<ReadingFrom>, window: &mut Window, cx: &mut Context<Self>) {
        match self.waiting(reading).map(|i| i.resource.id) {
            Some(id) => {
                let change = cb_ui_kit::core(cx).remove_from_reading_list(id);
                self.told(change, window, cx);
            }
            None => self.put(ReadingItem::to_read(reading.clone(), from), window, cx),
        }
    }

    pub fn mark_read(&mut self, item: &ReadingItem, window: &mut Window, cx: &mut Context<Self>) {
        self.undo = Some((item.clone(), "Marked as read"));
        self.put(ReadingItem { read_at: Some(Timestamp::now()), ..item.clone() }, window, cx);
    }

    /// To be read after all.
    pub fn put_back(&mut self, item: &ReadingItem, window: &mut Window, cx: &mut Context<Self>) {
        self.undo = None;
        self.put(ReadingItem { read_at: None, ..item.clone() }, window, cx);
    }

    pub fn remove(&mut self, item: &ReadingItem, window: &mut Window, cx: &mut Context<Self>) {
        self.undo = Some((item.clone(), "Taken off the list"));
        let change = cb_ui_kit::core(cx).remove_from_reading_list(item.resource.id);
        self.told(change, window, cx);
    }

    /// Puts the last one back as it was.
    pub fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((item, _)) = self.undo.take() {
            self.put(item, window, cx);
        }
    }
}

/// The note whose readings are shown.
pub(crate) fn from_note(d: &EntryDetail) -> Option<ReadingFrom> {
    Some(ReadingFrom { note: d.summary.id, title: d.summary.title.clone() })
}

/// "Read later" under a reading, or "On your list".
#[derive(gpui_kit::IntoElement)]
pub(crate) struct Later {
    pub ix: usize,
    pub reading: Resource,
    pub from: Option<ReadingFrom>,
}

impl RenderOnce for Later {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Later { ix, reading, from } = self;
        let list = ReadingList::shared(cx);
        let on = list.read(cx).waiting(&reading).is_some();
        let (label, tip) = match on {
            true => ("On your list", "Take it off the list"),
            false => ("Read later", "Keep it under To read, on the notes page"),
        };
        action(("read-later", ix), label, format!("{label}: {}", reading.title), colors::ACCENT)
            .tooltip(move |window, cx| Tooltip::new(tip).build(window, cx))
            .on_click(move |_, window, cx| list.update(cx, |l, cx| l.toggle(&reading, from.clone(), window, cx)))
    }
}

/// A quiet word that does something.
fn action(
    id: impl Into<ElementId>,
    label: &'static str,
    name: impl Into<SharedString>,
    color: Token,
) -> Stateful<gpui_kit::Div> {
    shell::pressable(div().id(id), Role::Button, name)
        .flex_none()
        .text_size(px(11.5))
        .text_color(c(color))
        .hover(|s| s.underline())
        .child(label)
}

/// What the notes page shows under "To read". `filter` is what is typed in its search box; `on_note` shows a note.
pub(crate) fn page(
    filter: &str,
    on_note: impl Fn(EntryId, &mut Window, &mut App) + Clone + 'static,
    cx: &mut App,
) -> AnyElement {
    let list = ReadingList::shared(cx);
    let state = list.read(cx);
    let Some(items) = &state.items else { return div().into_any_element() }; // For a moment.
    let wanted = filter.trim().to_lowercase();
    let matches = |i: &&ReadingItem| {
        let says = |s: &String| s.to_lowercase().contains(&wanted);
        wanted.is_empty() || says(&i.resource.title) || i.resource.authors.iter().any(says)
    };
    let (read, to_read): (Vec<_>, Vec<_>) = items.iter().filter(matches).partition(|i| i.read_at.is_some());
    let nothing = match (to_read.is_empty(), read.is_empty(), wanted.is_empty()) {
        (false, ..) => None,
        (true, true, true) => Some("Readings you keep for later appear here."),
        (true, false, true) => Some("Nothing left to read."),
        (true, _, false) => Some("Nothing to read matches this."),
    };
    let open = state.read_open;
    let undo = state.undo.as_ref().map(|(item, what)| undo_line(item, what, &list));
    let fold = (!read.is_empty()).then(|| fold_line(open, list.clone()));
    let row = |ix: usize, item: &ReadingItem| row(ix, item, &list, on_note.clone());
    div()
        .flex()
        .flex_col()
        .children(undo)
        .children(nothing.map(|text| div().px(px(20.)).pt(px(16.)).child(shell::muted(text))))
        .children(to_read.iter().enumerate().map(|(ix, i)| row(ix, i)))
        .children(fold)
        .children(read.iter().enumerate().filter(|_| open).map(|(ix, i)| row(to_read.len() + ix, i)))
        .into_any_element()
}

fn undo_line(item: &ReadingItem, what: &str, list: &Entity<ReadingList>) -> impl IntoElement + use<> {
    let list = list.clone();
    div()
        .px(px(20.))
        .pt(px(8.))
        .flex()
        .flex_row()
        .gap(px(6.))
        .text_size(px(12.5))
        .text_color(c(colors::TEXT_MUTED))
        .child(format!("{what} ·"))
        .child(
            shell::pressable(div().id("undo-reading"), Role::Button, format!("Undo: put {} back", item.resource.title))
                .text_color(c(colors::TEXT_NAV))
                .hover(|s| s.underline())
                .child("Undo")
                .on_click(move |_, window, cx| list.update(cx, |l, cx| l.undo(window, cx))),
        )
}

/// The line above what was read, which folds it.
fn fold_line(open: bool, list: Entity<ReadingList>) -> impl IntoElement {
    let (glyph, name) = match open {
        true => (IconName::ChevronDown, "Hide what you have read"),
        false => (IconName::ChevronRight, "Show what you have read"),
    };
    div().px(px(16.)).pt(px(18.)).flex().child(
        shell::pressable(div().id("already-read"), Role::Button, name)
            .aria_expanded(open)
            .h(px(22.))
            .pr(px(6.))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.))
            .rounded(px(5.))
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(c(colors::TEXT_MUTED))
            .hover(|s| s.bg(c(colors::HOVER)))
            .child(shell::icon(glyph, 14., colors::TEXT_MUTED))
            .child("Read")
            .on_click(move |_, _, cx| {
                list.update(cx, |l, cx| {
                    l.read_open = !l.read_open;
                    cx.notify();
                    cx.refresh_windows();
                })
            }),
    )
}

type Change = fn(&mut ReadingList, &ReadingItem, &mut Window, &mut Context<ReadingList>);

fn row(
    ix: usize,
    item: &ReadingItem,
    list: &Entity<ReadingList>,
    on_note: impl Fn(EntryId, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let title = item.resource.title.clone();
    let source = NoteSource::of(&item.resource);
    let change = |id: &'static str, label: &'static str, f: Change| {
        let (list, item) = (list.clone(), item.clone());
        action((id, ix), label, format!("{label}: {title}"), colors::TEXT_STATUS)
            .on_click(move |_, window, cx| list.update(cx, |l, cx| f(l, &item, window, cx)))
            .into_any_element()
    };
    let write = action(("write-about", ix), "Write a note about it", format!("Write a note about {title}"), colors::TEXT_STATUS)
        .on_click(move |_, window, cx| capture::open_about(source.clone(), window, cx))
        .into_any_element();
    let moved = if item.read_at.is_some() {
        change("put-back", "Put back", ReadingList::put_back)
    } else {
        change("mark-read", "Mark as read", ReadingList::mark_read)
    };
    let remove = change("remove-reading", "Remove", ReadingList::remove);
    let from = item.from.clone().map(|f| {
        shell::pressable(div().id(("reading-from", ix)), Role::Link, format!("Show the note it was found for: {}", f.title))
            .min_w_0()
            .truncate()
            .text_size(px(12.5))
            .text_color(c(colors::TEXT_MUTED))
            .hover(|s| s.underline())
            .child(format!("For “{}”", f.title))
            .on_click(move |_, window, cx| on_note(f.note, window, cx))
    });
    div()
        .id(("reading", ix))
        .role(Role::ListItem)
        .aria_label(title.clone())
        .px(px(20.))
        .pt(px(16.))
        .max_w(px(760.))
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(source_row(ix, &item.resource, &item.links, vec![write, moved, remove]))
        .children(from.map(|link| div().flex().child(link)))
        .into_any_element()
}
