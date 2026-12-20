//! Notes set aside for the essay, above the notes related to the passage.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use cb_types::{AsideNote, CollectionId, CollectionKind, CoreEvent, EntryId, EntryKind, EntrySummary};
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors, px};
use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    AppContext as _, Context, ElementId, EntityId, FocusHandle, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, Render, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Task,
    WeakEntity, Window, div,
};

use super::{EssayScreen, Pane};
use crate::book::{offer_line, open_note};
use crate::insert::used_mark;
use crate::{cut, kind_icon, set_status};

/// Waited before the notes are read again: changes come in a row.
const PAUSE: Duration = Duration::from_millis(200);

pub struct Aside {
    essay: WeakEntity<EssayScreen>,
    folio: Option<CollectionId>,
    pub notes: Vec<AsideNote>,
    /// They were read at least once.
    known: bool,
    /// The buttons of each note, which show when pointed at or when the keyboard is on them.
    focus: HashMap<EntryId, FocusHandle>,
    /// The note that was taken out last, and the one it stood after.
    taken_out: Option<(EntryId, Option<EntryId>)>,
    _load: Option<Task<()>>,
    _events: Subscription,
}

/// A note on its way to another place.
struct Dragged {
    /// The list it is in. Another essay may have the same note.
    of: EntityId,
    id: EntryId,
    text: SharedString,
}

impl Render for Dragged {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(px(260.))
            .px(px(10.))
            .py(px(6.))
            .rounded(px(7.))
            .border_1()
            .border_color(c(colors::BORDER))
            .bg(c(colors::POPOVER))
            .text_size(px(12.5))
            .text_color(c(colors::TEXT_BODY))
            .truncate()
            .child(self.text.clone())
    }
}

impl Aside {
    pub(super) fn new(essay: WeakEntity<EssayScreen>, cx: &mut Context<Self>) -> Self {
        let events = cb_ui_kit::events::subscribe(cx, |this: &mut Aside, ev, cx| match ev {
            // Changed, used in the text, deleted or brought back.
            CoreEvent::EntryUpdated(_) | CoreEvent::EntryRemoved(_) | CoreEvent::ListsChanged => this.refresh(cx),
            _ => {}
        });
        Aside {
            essay,
            folio: None,
            notes: Vec::new(),
            known: false,
            focus: HashMap::new(),
            taken_out: None,
            _load: None,
            _events: events,
        }
    }

    /// Its part of the side panel was opened, or the text changed while it is open.
    pub(super) fn refresh(&mut self, cx: &mut Context<Self>) {
        let wait = self.known;
        self._load = Some(cx.spawn(async move |this, cx| {
            if wait {
                cx.background_executor().timer(PAUSE).await;
            }
            // Read only now: the essay may have been in the middle of telling this.
            let asked = this.update(cx, |this, cx| {
                let essay = this.essay.upgrade()?;
                let essay = essay.read(cx);
                let open = essay.side_open && essay.pane == Pane::Related;
                let doc = essay.doc.as_ref().filter(|_| open)?.id;
                Some(cb_ui_kit::core(cx).folio(doc))
            });
            let Ok(Some(asked)) = asked else {
                // A new essay has no file and no notes yet.
                this.update(cx, |this, cx| {
                    this.known = true;
                    cx.notify();
                })
                .ok();
                return;
            };
            let Ok(folio) = asked.await else { return };
            this.update(cx, |this, cx| {
                this.known = true;
                this.folio = folio.id;
                let there: HashSet<EntryId> = folio.notes.iter().map(|n| n.entry.id).collect();
                this.focus.retain(|id, _| there.contains(id));
                for id in there {
                    this.focus.entry(id).or_insert_with(|| cx.focus_handle());
                }
                this.taken_out = this.taken_out.filter(|(id, _)| !folio.notes.iter().any(|n| n.entry.id == *id));
                this.notes = folio.notes;
                this.tell(cx);
            })
            .ok();
        }));
    }

    /// The essay shows the related notes without the ones that stand here.
    fn tell(&self, cx: &mut Context<Self>) {
        cx.notify();
        self.essay.update(cx, |_, cx| cx.notify()).ok();
    }

    pub(super) fn has(&self, id: EntryId) -> bool {
        self.notes.iter().any(|n| n.entry.id == id)
    }

    /// Takes a note out. It stays in the Common Book.
    pub fn take_out(&mut self, id: EntryId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folio) = self.folio else { return };
        let Some(ix) = self.notes.iter().position(|n| n.entry.id == id) else { return };
        let after = ix.checked_sub(1).map(|ix| self.notes[ix].entry.id);
        self.notes.remove(ix);
        self.taken_out = Some((id, after));
        // The keyboard goes on from the note that takes its place.
        let was_here = self.focus.get(&id).is_some_and(|f| f.contains_focused(window, cx));
        let next = self.notes.get(ix).or(self.notes.last()).and_then(|n| self.focus.get(&n.entry.id));
        if let Some(next) = next.filter(|_| was_here) {
            next.focus(window, cx);
        }
        self.tell(cx);
        let core = cb_ui_kit::core(cx);
        self.after(async move { core.remove_from_collection(folio, id).await }, "take the note out", window, cx);
    }

    /// Puts the note that was taken out last back in its place.
    pub fn put_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(folio), Some((id, after))) = (self.folio, self.taken_out.take()) else { return };
        // The one before it may have gone as well.
        let after = after.filter(|a| self.has(*a));
        let core = cb_ui_kit::core(cx);
        let back = async move {
            core.add_to_collection(folio, id).await?;
            core.reorder_collection(folio, id, after).await
        };
        self.after(back, "put the note back", window, cx);
        cx.notify();
    }

    /// Puts a note in the place of another one.
    pub fn move_to(&mut self, id: EntryId, to: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folio) = self.folio else { return };
        let Some(from) = self.notes.iter().position(|n| n.entry.id == id) else { return };
        if to >= self.notes.len() || to == from {
            return;
        }
        let note = self.notes.remove(from);
        self.notes.insert(to, note);
        let after = to.checked_sub(1).map(|ix| self.notes[ix].entry.id);
        let core = cb_ui_kit::core(cx);
        self.after(async move { core.reorder_collection(folio, id, after).await }, "move the note", window, cx);
        cx.notify();
    }

    /// Waits for a change and then shows what there is, whether or not it worked.
    fn after(
        &mut self,
        change: impl Future<Output = Result<(), cb_api::CoreError>> + 'static,
        what: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let changing = cx.spawn_in(window, async move |this, cx| {
            let changed = change.await;
            this.update_in(cx, |this, window, cx| {
                if let Err(e) = changed {
                    set_status(window, cx, format!("Couldn't {what}: {}", e.title));
                }
                this.refresh(cx);
            })
            .ok();
        });
        changing.detach();
    }

    fn on_key(&mut self, id: EntryId, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let alt = ev.keystroke.modifiers.alt && !ev.keystroke.modifiers.control && !ev.keystroke.modifiers.shift;
        let Some(ix) = self.notes.iter().position(|n| n.entry.id == id).filter(|_| alt) else { return };
        match ev.keystroke.key.as_str() {
            "up" => self.move_to(id, ix.saturating_sub(1), window, cx),
            "down" => self.move_to(id, ix + 1, window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn render_note(&self, ix: usize, note: &AsideNote, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let s: &EntrySummary = &note.entry;
        let (id, kind) = (s.id, s.kind);
        let quote = matches!(kind, EntryKind::Quote | EntryKind::Excerpt);
        // Named after the note and not after its place, so that the keyboard goes along when it is moved.
        let name = |what: &str| ElementId::from(SharedString::from(format!("{what}-{id}")));
        let group: SharedString = format!("aside-{id}").into();
        let short = cut(&s.display_text, 80);
        let has_focus = self.focus.get(&id).is_some_and(|f| f.contains_focused(window, cx));
        let text = div().flex_1().min_w_0().line_clamp(2).text_ellipsis().text_color(c(colors::TEXT_BODY)).child(s.display_text.clone());
        let text = if quote {
            text.font_family(cb_ui_kit::families(cx).prose).italic().text_size(px(15.)).line_height(px(22.))
        } else {
            text.text_size(px(13.)).line_height(px(19.))
        };
        let (of, dragged) = (cx.entity_id(), SharedString::from(short.clone()));
        div()
            .id(name("aside"))
            .role(Role::ListItem)
            .aria_label(short.clone())
            .relative()
            .group(group.clone())
            .p(px(7.))
            .rounded(px(7.))
            .border_1()
            .border_color(gpui_kit::transparent_black())
            .hover(|s| s.bg(c(colors::HOVER)))
            .on_drag(Dragged { of, id, text: dragged }, |d, _, _, cx| {
                let (of, id, text) = (d.of, d.id, d.text.clone());
                cx.new(|_| Dragged { of, id, text })
            })
            .drag_over::<Dragged>(move |s, d, _, _| {
                if d.of == of { s.border_color(c(colors::SELECTED_BAR)) } else { s }
            })
            .on_drop(cx.listener(move |a, d: &Dragged, window, cx| {
                if d.of == of {
                    a.move_to(d.id, ix, window, cx)
                }
            }))
            .on_key_down(cx.listener(move |a, ev: &KeyDownEvent, window, cx| a.on_key(id, ev, window, cx)))
            .flex()
            .flex_row()
            .gap(px(8.))
            .child(shell::icon(kind_icon(kind), 14., colors::TEXT_MUTED))
            .child(text)
            .children(note.in_text.then(|| used_mark(name("aside-used"), "In this essay already".into())))
            .child(
                div()
                    .absolute()
                    .right(px(4.))
                    .bottom(px(4.))
                    .flex()
                    .flex_row()
                    .rounded(px(6.))
                    .bg(c(colors::POPOVER))
                    .border_1()
                    .border_color(c(colors::BORDER))
                    .when_focus(self.focus.get(&id))
                    .opacity(if has_focus { 1. } else { 0. })
                    .group_hover(group, |s| s.opacity(1.))
                    .child(
                        Button::new(name("aside-insert"))
                            .icon(IconName::CornerDownLeft)
                            .label("Insert")
                            .accessibility_label(format!("Insert: {short}"))
                            .xsmall()
                            .ghost()
                            .on_click(cx.listener(move |a, _, window, cx| {
                                a.essay.update(cx, |e, cx| e.insert_note(id, kind, window, cx)).ok();
                            })),
                    )
                    .child(
                        Button::new(name("aside-open"))
                            .label("Open")
                            .accessibility_label(format!("Open: {short}"))
                            .xsmall()
                            .ghost()
                            .on_click(cx.listener(move |_, _, window, cx| open_note(id, window, cx))),
                    )
                    .child(
                        Button::new(name("aside-remove"))
                            .label("Remove")
                            .accessibility_label(format!("Remove: {short}"))
                            .tooltip("Take it out of this list. It stays in the Common Book.")
                            .xsmall()
                            .ghost()
                            .on_click(cx.listener(move |a, _, window, cx| a.take_out(id, window, cx))),
                    ),
            )
    }
}

trait FocusExt: Sized {
    fn when_focus(self, focus: Option<&FocusHandle>) -> Self;
}

impl FocusExt for gpui_kit::Div {
    fn when_focus(self, focus: Option<&FocusHandle>) -> Self {
        match focus {
            Some(focus) => self.track_focus(focus),
            None => self,
        }
    }
}

impl Render for Aside {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let notes = self.notes.clone();
        let rows: Vec<_> = notes.iter().enumerate().map(|(ix, n)| self.render_note(ix, n, window, cx)).collect();
        let heading = (!rows.is_empty()).then(|| {
            let heading = div().id("aside-heading").pb(px(6.)).text_size(px(12.)).text_color(c(colors::TEXT_MUTED));
            let heading = heading.child("For this essay");
            if rows.len() < 2 {
                return heading;
            }
            heading.tooltip(|window, cx| Tooltip::new("Drag a note to move it, or press Alt+Up or Alt+Down").build(window, cx))
        });
        let empty = (self.known && rows.is_empty() && self.taken_out.is_none())
            .then(|| shell::muted("To keep a note at hand for this essay, choose “Set aside” in the note's menu."));
        let undo = self.taken_out.is_some().then(|| {
            let back = cx.listener(|a, _, window, cx| a.put_back(window, cx));
            div().pt(px(4.)).child(offer_line("Taken out", "aside-undo", "Undo", "Undo: put the note back", back))
        });
        div()
            .id("aside")
            .role(Role::List)
            .aria_label("For this essay")
            .flex()
            .flex_col()
            .gap(px(2.))
            .children(heading)
            .children(rows)
            .children(undo)
            .children(empty)
    }
}

impl EssayScreen {
    /// The notes set aside for this essay, and a place to change them.
    pub fn aside(&self) -> &gpui_kit::Entity<Aside> {
        &self.aside
    }

    /// Sets notes aside for this essay, after those that are. One without a file gets it now.
    pub fn set_aside(&mut self, notes: Vec<EntryId>, window: &mut Window, cx: &mut Context<Self>) {
        self.with_file(window, cx, move |_, doc, window, cx| {
            let core = cb_ui_kit::core(cx);
            let setting = cx.spawn_in(window, async move |this, cx| {
                let set = async {
                    let folio = core.create_collection(doc.title.clone(), CollectionKind::Folio { doc: doc.id }).await?;
                    for id in notes {
                        core.add_to_collection(folio.id, id).await?;
                    }
                    Ok::<(), cb_api::CoreError>(())
                };
                let set = set.await;
                this.update_in(cx, |this, window, cx| {
                    match set {
                        Ok(()) => set_status(window, cx, format!("Set aside for “{}”", cut(&doc.title, 40))),
                        Err(e) => set_status(window, cx, format!("Couldn't set it aside: {}", e.title)),
                    }
                    this.aside.update(cx, |a, cx| a.refresh(cx));
                })
                .ok();
            });
            setting.detach();
        });
    }
}
