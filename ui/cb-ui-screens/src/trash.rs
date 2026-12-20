//! The Trash page: deleted notes, essays and dialogues in one list, the last deleted first. Each can be brought back,
//! or deleted for good after one question.

use cb_types::{CoreEvent, DialogueEvent, FolderContents, Timestamp, TrashItem, TrashKind, TrashRef, moment};
use cb_ui_kit::theme::{c, colors, px};
use cb_ui_kit::{Workspace, shell};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{Disableable as _, Sizable as _};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Render, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window, div,
};

use crate::{BookScreen, NARROW, set_status, with_workspace};

/// What the person is asked about before it is deleted for good.
#[derive(Clone, Debug, PartialEq)]
pub enum Asking {
    One(TrashRef),
    All,
}

/// "4 essays, 2 other files", with `and` in place of the comma in a sentence. `None` if there is no file in it.
fn files_in(holds: FolderContents, and: &str) -> Option<String> {
    let count = |n: u32, one: &str, many: &str| (n > 0).then(|| format!("{n} {}", if n == 1 { one } else { many }));
    let others = if holds.essays > 0 {
        count(holds.others, "other file", "other files")
    } else {
        count(holds.others, "file", "files")
    };
    let parts: Vec<String> = count(holds.essays, "essay", "essays").into_iter().chain(others).collect();
    (!parts.is_empty()).then(|| parts.join(and))
}

/// What stands under the title of something deleted, before the time.
fn kind_of(item: &TrashItem, kind: &str) -> String {
    match (item.kind, item.holds) {
        (TrashKind::Folder, Some(holds)) => {
            files_in(holds, ", ").map_or_else(|| "Empty folder".into(), |files| format!("{kind} · {files}"))
        }
        _ => kind.into(),
    }
}

/// The question before one thing is deleted for good. It says what goes with a folder, and that nothing goes with lessons.
fn question_about(item: &TrashItem, title: &str) -> String {
    if item.kind == TrashKind::Lessons {
        return "Delete these lessons for good? Your notes, dialogues and essays stay.".into();
    }
    let with = match (item.kind, item.holds) {
        (TrashKind::Folder, Some(holds)) => files_in(holds, " and ").map(|files| format!(", with {files} in it")),
        (TrashKind::Folder, None) => Some(", with everything in it".into()),
        _ => None,
    };
    format!("Delete “{title}” for good{}?", with.unwrap_or_default())
}

/// The question before everything is.
fn question_about_all(items: &[TrashItem]) -> String {
    let folders: Vec<_> = items.iter().filter(|i| i.kind == TrashKind::Folder).collect();
    let in_them = folders.iter().filter_map(|i| i.holds).fold(FolderContents::default(), |all, f| FolderContents {
        folders: all.folders + f.folders,
        essays: all.essays + f.essays,
        others: all.others + f.others,
    });
    let the_folder = if folders.len() == 1 { "the folder" } else { "the folders" };
    let with = if folders.iter().any(|i| i.holds.is_none()) {
        format!(", with everything in {the_folder}")
    } else {
        files_in(in_them, " and ").map(|files| format!(", with {files} in {the_folder}")).unwrap_or_default()
    };
    match items.len() {
        1 => format!("Delete the one thing in the trash for good{with}?"),
        n => format!("Delete all {n} things in the trash for good{with}?"),
    }
}

pub struct TrashScreen {
    /// `None` until it is read.
    pub items: Option<Vec<TrashItem>>,
    pub asking: Option<Asking>,
    filter: Entity<InputState>,
    /// Something is being brought back or deleted.
    busy: bool,
    problem: Option<SharedString>,
    _load: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

impl TrashScreen {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Search the trash"));
        let typed = cx.subscribe(&filter, |this: &mut Self, _, ev: &InputEvent, cx| {
            if let InputEvent::Change = ev {
                this.asking = None;
                cx.notify();
            }
        });
        let events = cb_ui_kit::events::subscribe(cx, |this: &mut Self, ev, cx| {
            let changed = match ev {
                CoreEvent::EntryRemoved(_)
                | CoreEvent::DocMoved { .. }
                | CoreEvent::FolderMoved { .. }
                | CoreEvent::ListsChanged
                | CoreEvent::Dialogue(DialogueEvent::Trashed { .. }) => true,
                CoreEvent::EntryUpdated(s) => this.holds(&TrashRef::Note(s.id)),
                _ => false,
            };
            if changed {
                this.reload(cx);
            }
        });
        let mut page = TrashScreen {
            items: None,
            asking: None,
            filter,
            busy: false,
            problem: None,
            _load: None,
            _subs: vec![typed, events],
        };
        page.reload(cx);
        page
    }

    fn holds(&self, what: &TrashRef) -> bool {
        self.items.iter().flatten().any(|i| i.what == *what)
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let items = cb_ui_kit::core(cx).trash();
        self._load = Some(cx.spawn(async move |this, cx| {
            let items = items.await;
            this.update(cx, |this, cx| {
                match items {
                    Ok(items) => this.items = Some(items),
                    Err(e) => this.problem = Some(e.to_string().into()),
                }
                if matches!(&this.asking, Some(Asking::One(what)) if !this.holds(what)) {
                    this.asking = None;
                }
                cx.notify();
            })
            .ok();
        }));
    }

    /// Brings one thing back to where it was.
    pub fn restore(&mut self, item: &TrashItem, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.busy, true) {
            return;
        }
        (self.asking, self.problem) = (None, None);
        let title = item.title.clone();
        let back = cb_ui_kit::core(cx).restore_from_trash(item.what.clone());
        cx.spawn_in(window, async move |this, cx| {
            let back = back.await;
            this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match back {
                    Ok(()) => set_status(window, cx, format!("“{title}” is back")),
                    Err(e) => this.problem = Some(e.to_string().into()),
                }
                this.reload(cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// The answer to the question was yes.
    pub fn delete_for_good(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // What the list showed when the question was asked, and nothing that was deleted since.
        let gone: Vec<TrashRef> = match &self.asking {
            Some(Asking::One(what)) => vec![what.clone()],
            Some(Asking::All) => self.items.iter().flatten().map(|i| i.what.clone()).collect(),
            None => return,
        };
        if std::mem::replace(&mut self.busy, true) {
            return;
        }
        (self.asking, self.problem) = (None, None);
        let deleted = cb_ui_kit::core(cx).delete_for_good(gone.clone());
        cx.spawn_in(window, async move |this, cx| {
            let deleted = deleted.await;
            this.update_in(cx, |this, window, cx| {
                this.busy = false;
                // Fewer are gone when something went wrong, or was brought back in the meantime.
                let all_gone = matches!(deleted, Ok(n) if n as usize == gone.len());
                if let Err(e) = deleted {
                    this.problem = Some(e.to_string().into());
                }
                with_workspace(window, cx, move |ws, _, cx| {
                    forget(ws, &gone, cx);
                    if all_gone {
                        cb_ui_kit::unsent::forget(gone, cx);
                    }
                });
                this.reload(cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn ask(&mut self, what: Asking, cx: &mut Context<Self>) {
        self.asking = if self.asking.as_ref() == Some(&what) { None } else { Some(what) };
        cx.notify();
    }

    fn render_row(
        &self,
        ix: usize,
        item: &TrashItem,
        now: Timestamp,
        narrow: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (glyph, kind) = match item.kind {
            TrashKind::Note => (IconName::BookOpen, "Note"),
            TrashKind::Essay => (IconName::FileText, "Essay"),
            TrashKind::Folder => (IconName::FolderOpen, "Folder"),
            TrashKind::Lessons => (IconName::BookMarked, "Lessons"),
            TrashKind::Dialogue => (IconName::MessagesSquare, "Dialogue"),
        };
        let title = if item.title.trim().is_empty() { cb_types::UNTITLED.to_string() } else { item.title.clone() };
        let kind = kind_of(item, kind);
        let about = match item.deleted_at {
            Some(at) => format!("{kind} · deleted {}", moment(at, now)),
            None => kind,
        };
        let asking = self.asking == Some(Asking::One(item.what.clone()));
        let (back, gone) = (item.clone(), item.what.clone());
        let delete = if narrow {
            let me = cx.weak_entity();
            let more = Button::new(("trash-more", ix)).icon(IconName::Ellipsis).tooltip("More actions").small().ghost();
            more.disabled(self.busy)
                .dropdown_menu(move |menu, _, _| {
                    let (me, gone) = (me.clone(), gone.clone());
                    menu.item(PopupMenuItem::new("Delete for good").on_click(move |_, _, cx| {
                        me.update(cx, |this, cx| this.ask(Asking::One(gone.clone()), cx)).ok();
                    }))
                })
                .into_any_element()
        } else {
            Button::new(("delete-for-good", ix))
                .label("Delete for good")
                .small()
                .ghost()
                .disabled(self.busy)
                .on_click(cx.listener(move |this, _, _, cx| this.ask(Asking::One(gone.clone()), cx)))
                .into_any_element()
        };
        div()
            .id(("trash-row", ix))
            .role(Role::ListItem)
            .aria_label(format!("{title}, {about}"))
            .border_b_1()
            .border_color(c(colors::BORDER))
            .py(px(8.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(shell::icon(glyph, 15., colors::TEXT_MUTED))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(1.))
                            .child(div().truncate().text_size(px(13.5)).text_color(c(colors::TEXT_BODY)).child(title.clone()))
                            .child(shell::muted(about)),
                    )
                    .child(
                        Button::new(("restore", ix))
                            .label("Restore")
                            .small()
                            .ghost()
                            .disabled(self.busy)
                            .on_click(cx.listener(move |this, _, window, cx| this.restore(&back, window, cx))),
                    )
                    .child(delete),
            )
            .children(asking.then(|| self.render_question(question_about(item, &title), cx)))
            .into_any_element()
    }

    fn render_question(&self, question: String, cx: &mut Context<Self>) -> AnyElement {
        let text = format!("{question} This cannot be undone.");
        shell::card()
            .id("delete-question")
            .role(Role::Group)
            .aria_label(text.clone())
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(text)
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        Button::new("delete-yes")
                            .label("Delete for good")
                            .small()
                            .danger()
                            .on_click(cx.listener(|this, _, window, cx| this.delete_for_good(window, cx))),
                    )
                    .child(Button::new("delete-no").label("Cancel").small().ghost().on_click(cx.listener(|this, _, _, cx| {
                        this.asking = None;
                        cx.notify();
                    }))),
            )
            .into_any_element()
    }
}

/// What is gone for good is not offered by "Undo" any more, in the status bar or on the notes page.
fn forget(ws: &mut Workspace, gone: &[TrashRef], cx: &mut Context<Workspace>) {
    ws.forget_deleted(gone, cx);
    for book in ws.tabs.iter().filter_map(|t| t.view.view.clone().downcast::<BookScreen>().ok()) {
        book.update(cx, |book, cx| {
            book.trashed.retain(|id| !gone.contains(&TrashRef::Note(*id)));
            cx.notify();
        });
    }
}

impl Render for TrashScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let wide = crate::page_width(cx.entity_id(), window, cx);
        let now = Timestamp::now();
        let wanted = self.filter.read(cx).value().trim().to_lowercase();
        let items = self.items.clone().unwrap_or_default();
        let shown = items.iter().enumerate().filter(|(_, i)| i.title.to_lowercase().contains(&wanted));
        let rows: Vec<AnyElement> = shown.map(|(ix, item)| self.render_row(ix, item, now, wide < NARROW, cx)).collect();
        let says = match &self.items {
            None => Some("Looking…"),
            Some(all) if all.is_empty() => Some("The trash is empty."),
            _ if rows.is_empty() => Some("Nothing in the trash matches."),
            _ => None,
        };
        let empty_it = (self.asking == Some(Asking::All)).then(|| {
            self.render_question(question_about_all(&items), cx)
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(shell::page_header(
                "Trash",
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div().w(px((wide - 200.).clamp(120., 240.))).child(
                            Input::new(&self.filter)
                                .small()
                                .aria_label("Search the trash")
                                .prefix(shell::icon(IconName::Search, 14., colors::TEXT_MUTED)),
                        ),
                    )
                    .child(
                        Button::new("empty-trash")
                            .label("Empty trash")
                            .small()
                            .ghost()
                            .disabled(self.busy || items.is_empty())
                            .on_click(cx.listener(|this, _, _, cx| this.ask(Asking::All, cx))),
                    ),
            ))
            .child(
                cb_ui_kit::scrolls(
                    div().id("trash-page").flex_1().child(
                        div()
                            .max_w(px(760.))
                            .mx_auto()
                            .px(px(20.))
                            .py(px(16.))
                            .flex()
                            .flex_col()
                            .gap(px(12.))
                            .children(empty_it)
                            .children(self.problem.clone().map(|text| {
                                div()
                                    .id("trash-problem")
                                    .role(Role::Alert)
                                    .aria_label(text.clone())
                                    .text_size(px(12.5))
                                    .text_color(c(colors::ERROR))
                                    .child(text)
                            }))
                            .children(says.map(shell::muted))
                            .child(div().id("trash-list").role(Role::List).aria_label("Trash").flex().flex_col().children(rows)),
                    ),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(holds: Option<(u32, u32)>) -> TrashItem {
        TrashItem {
            what: TrashRef::File("Time".into()),
            kind: TrashKind::Folder,
            title: "Time".into(),
            deleted_at: None,
            holds: holds.map(|(essays, others)| FolderContents { folders: 1, essays, others }),
        }
    }

    #[test]
    fn a_folder_says_what_goes_with_it() {
        let said = |holds| (kind_of(&folder(holds), "Folder"), question_about(&folder(holds), "Time"));
        let both = said(Some((4, 1)));
        assert_eq!(both.0, "Folder · 4 essays, 1 other file");
        assert_eq!(both.1, "Delete “Time” for good, with 4 essays and 1 other file in it?");
        assert_eq!(said(Some((0, 2))).0, "Folder · 2 files");
        assert_eq!(said(Some((0, 0))), ("Empty folder".into(), "Delete “Time” for good?".into()));
        // What it holds could not be read, which is not the same as nothing.
        assert_eq!(said(None), ("Folder".into(), "Delete “Time” for good, with everything in it?".into()));
    }

    #[test]
    fn emptying_the_trash_says_what_goes_with_the_folders() {
        let all = [folder(Some((1, 0))), folder(Some((2, 1)))];
        assert_eq!(question_about_all(&all), "Delete all 2 things in the trash for good, with 3 essays and 1 other file in the folders?");
        assert_eq!(question_about_all(&all[..1]), "Delete the one thing in the trash for good, with 1 essay in the folder?");
        let essay = TrashItem { kind: TrashKind::Essay, holds: None, ..folder(None) };
        assert_eq!(question_about_all(&[essay]), "Delete the one thing in the trash for good?");
    }
}
