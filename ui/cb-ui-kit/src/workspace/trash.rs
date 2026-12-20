//! Deleting a folder, with the question before it, and bringing it back with the essays that were open. And what "Undo"
//! and "Bring back" still offer once something has left the trash another way: from the Trash page.

use cb_types::{FolderContents, TrashRef};
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};

use super::*;

/// A folder moved to the trash in this session, with what is in it.
pub(super) struct DeletedFolder {
    pub(super) name: SharedString,
    pub(super) was: PathBuf,
    now: PathBuf,
    /// Nothing was in it.
    pub(super) empty: bool,
    /// The essays in it that were open, from left to right, and the one in front.
    open: Vec<DocId>,
    front: Option<DocId>,
}

fn count(n: u32, one: &str, many: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {many}") }
}

/// The question before a folder is deleted that holds more than essays.
struct AskFirst {
    path: PathBuf,
    name: SharedString,
    holds: FolderContents,
    cancel: FocusHandle,
}

impl AskFirst {
    fn text(&self) -> String {
        let others = count(self.holds.others, "other file", "other files");
        let first = match self.holds.essays {
            0 => format!("It holds {others}."),
            n => format!("Besides {} it holds {others}.", count(n, "essay", "essays")),
        };
        format!("{first} All of it goes to the trash and can be brought back.")
    }

    fn answer(&self, yes: bool, window: &mut Window, cx: &mut App) {
        let (path, name) = (self.path.clone(), self.name.clone());
        window.defer(cx, move |window, cx| {
            let Some(ws) = Workspace::global(cx) else { return };
            ws.update(cx, |ws, cx| {
                ws.close_overlay(window, cx);
                if yes {
                    ws.put_folder_away(path, name, false, window, cx);
                }
            });
        });
    }
}

impl Render for AskFirst {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let question = format!("Delete “{}”?", self.name);
        div()
            .id("delete-folder")
            .role(Role::Group)
            .aria_label(format!("{question} {}", self.text()))
            .w(px(440.))
            .p(px(20.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .rounded(px(12.))
            .border_1()
            .border_color(c(colors::BORDER))
            .bg(c(colors::POPOVER))
            .child(div().text_size(px(14.)).text_color(c(colors::TEXT_STRONG)).child(question))
            .child(shell::muted(self.text()).line_height(px(19.)))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .justify_end()
                    .gap(px(6.))
                    .child(
                        Button::new("delete-folder-no")
                            .label("Cancel")
                            .small()
                            .ghost()
                            .track_focus(&self.cancel)
                            .on_click(cx.listener(|this, _, window, cx| this.answer(false, window, cx))),
                    )
                    .child(
                        Button::new("delete-folder-yes")
                            .label("Delete")
                            .small()
                            .danger()
                            .on_click(cx.listener(|this, _, window, cx| this.answer(true, window, cx))),
                    ),
            )
    }
}

impl Workspace {
    /// Moves a folder to the trash with all that is in it, after a question if that is more than essays. The tabs of its
    /// essays close, and `undo_delete` brings everything back.
    pub fn delete_folder(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.tree.folders.iter().find(|f| f.path == path).map(|f| f.name.clone()) else { return };
        let name = SharedString::from(name);
        // As it is now, not as the sidebar saw it last.
        let holds = crate::core(cx).folder_contents(path.clone());
        cx.spawn_in(window, async move |this, cx| {
            let holds = holds.await;
            this.update_in(cx, |ws, window, cx| match holds {
                Ok(holds) if holds.others > 0 => {
                    let asking = cx.new(|cx| AskFirst {
                        path,
                        name,
                        holds,
                        cancel: cx.focus_handle().tab_index(0).tab_stop(true),
                    });
                    let focus = asking.read(cx).cancel.clone();
                    ws.show_overlay(ScreenView { view: asking.into(), focus: Some(focus) }, window, cx);
                }
                Ok(holds) => ws.put_folder_away(path, name, holds == FolderContents::default(), window, cx),
                Err(e) => ws.refused(&e, cx),
            })
            .ok();
        })
        .detach();
    }

    fn put_folder_away(
        &mut self,
        path: PathBuf,
        name: SharedString,
        empty: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pending = crate::core(cx).trash_path(path.clone());
        cx.spawn_in(window, async move |this, cx| {
            let moved = pending.await;
            this.update_in(cx, |ws, window, cx| match moved {
                Ok(now) => {
                    let gone = DeletedFolder { name, was: path, now, empty, open: Vec::new(), front: None };
                    ws.offer_undo(Trashed::Folder(gone), cx);
                    ws.close_what_went(window, cx);
                    ws.refresh_lists(cx);
                }
                Err(e) => ws.refused(&e, cx),
            })
            .ok();
        })
        .detach();
    }

    /// The core tells of the essays in a deleted folder one by one, before it answers or after. Only that says which they
    /// were: one may have got its file in there a moment ago.
    pub(super) fn close_what_went_later(&mut self, doc: DocId, to: &Path, cx: &mut Context<Self>) {
        let of_folder = self.deleted.iter().any(|d| matches!(d, Trashed::Folder(f) if to.starts_with(&f.now)));
        if !of_folder || !self.tabs.iter().any(|t| t.screen.shows_essay(doc)) {
            return;
        }
        let (window, me) = (self.window, cx.entity());
        cx.defer(move |cx| {
            window.update(cx, |_, window, cx| me.update(cx, |ws, cx| ws.close_what_went(window, cx))).ok();
        });
    }

    /// Closes the tabs of essays that went to the trash with their folder. Each writes its last words as it closes.
    fn close_what_went(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut went: Vec<DocId> = Vec::new();
        for d in &mut self.deleted {
            let Trashed::Folder(folder) = d else { continue };
            for (ix, tab) in self.tabs.iter().enumerate() {
                let doc = match &tab.screen {
                    Screen::Essay { doc: Some(doc) } | Screen::History { doc, .. } => *doc,
                    _ => continue,
                };
                if !self.in_trash.get(&doc).is_some_and(|at| at.starts_with(&folder.now)) {
                    continue;
                }
                went.push(doc);
                if matches!(tab.screen, Screen::Essay { .. }) && !folder.open.contains(&doc) {
                    folder.open.push(doc);
                    if self.active == Some(ix) {
                        folder.front = Some(doc);
                    }
                }
            }
        }
        while let Some(ix) = self.tabs.iter().position(|t| went.iter().any(|doc| t.screen.shows_essay(*doc))) {
            self.close_tab(ix, window, cx);
        }
    }

    /// The second half of `undo_delete`.
    pub(super) fn bring_folder_back(&mut self, d: DeletedFolder, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let to = d.was.parent().map(Path::to_path_buf).unwrap_or_default();
        let pending = crate::core(cx).move_path(d.now.clone(), to);
        cx.spawn_in(window, async move |this, cx| {
            let back = pending.await;
            this.update_in(cx, |ws, window, cx| match back {
                Ok(_) => {
                    ws.refresh_lists(cx);
                    // The one that was in front a second time, which brings it there again.
                    for doc in d.open.iter().chain(&d.front) {
                        ws.open(Screen::Essay { doc: Some(*doc) }, window, cx);
                    }
                }
                Err(e) => {
                    ws.deleted.push(Trashed::Folder(d));
                    ws.refused(&e, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Something came back from the trash: it needs no bringing back any more.
    pub(super) fn forget_restored(&mut self, ev: &CoreEvent) {
        match ev {
            CoreEvent::DocMoved { doc, trashed: false, .. } => {
                self.deleted.retain(|d| !matches!(d, Trashed::Essay(e) if e.doc == *doc));
            }
            CoreEvent::FolderMoved { from, trashed: false, .. } => {
                self.deleted.retain(|d| !matches!(d, Trashed::Folder(f) if f.now == *from));
            }
            CoreEvent::Dialogue(DialogueEvent::Trashed { dialogue, deleted: false }) => {
                self.deleted.retain(|d| !matches!(d, Trashed::Dialogue(t) if t.id == *dialogue));
            }
            _ => {}
        }
    }

    /// These were deleted for good and cannot be brought back.
    pub fn forget_deleted(&mut self, gone: &[TrashRef], cx: &mut Context<Self>) {
        self.deleted.retain(|d| {
            !gone.iter().any(|g| match (d, g) {
                (Trashed::Essay(e), TrashRef::File(path)) => e.now == *path,
                (Trashed::Folder(f), TrashRef::File(path)) => f.now == *path,
                (Trashed::Dialogue(t), TrashRef::Dialogue(id)) => t.id == *id,
                _ => false,
            })
        });
        cx.notify();
    }
}
