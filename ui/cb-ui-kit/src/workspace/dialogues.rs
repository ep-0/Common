//! Dialogues in the sidebar, with the same menu, keys, name box and way back as the essays have, and what the two share.

use cb_types::DialogueControl;

use super::*;

/// Dialogues listed in the sidebar before "Show all".
const FIRST_DIALOGUES: usize = 4;
/// Dialogues the sidebar knows of.
pub(super) const MOST_DIALOGUES: u32 = 500;

/// What the name that is being changed in the sidebar belongs to.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Named {
    Essay(DocId),
    Dialogue(DialogueId),
    Folder(PathBuf),
    /// A folder that is not made yet, and the one it is going to be in.
    NewFolder(Option<PathBuf>),
}

/// Something moved to the trash in this session.
pub(super) enum Trashed {
    Essay(Deleted),
    Dialogue(DeletedDialogue),
    Folder(trash::DeletedFolder),
}

impl Trashed {
    pub(super) fn title(&self) -> SharedString {
        match self {
            Trashed::Essay(d) => d.title.clone(),
            Trashed::Dialogue(d) => d.title.clone(),
            Trashed::Folder(d) => d.name.clone(),
        }
    }

    /// The page of a dialogue that was open when it was deleted. What was typed in it is still there.
    pub(super) fn page(&self) -> Option<&AnyView> {
        match self {
            Trashed::Essay(_) | Trashed::Folder(_) => None,
            Trashed::Dialogue(d) => d.tab.as_ref().map(|t| &t.view.view),
        }
    }
}

/// A dialogue moved to the trash in this session.
pub(super) struct DeletedDialogue {
    pub(super) id: DialogueId,
    title: SharedString,
    /// The tab it was open in. It comes back as it was, with what was typed in the box and not sent yet.
    tab: Option<Tab>,
}

impl Workspace {
    /// Offers to bring `what` back: in the status bar for a while, and in the command palette after that.
    pub(super) fn offer_undo(&mut self, what: Trashed, cx: &mut Context<Self>) {
        self.deleted.push(what);
        self.moved = None;
        self.show_undo(cx);
    }

    /// Shows the way back of what was just deleted or moved.
    pub(super) fn show_undo(&mut self, cx: &mut Context<Self>) {
        self.undo_shown = true;
        self._undo_timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(UNDO_SHOWN).await;
            this.update(cx, |ws, cx| {
                ws.undo_shown = false;
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// Turns a row of the sidebar into a text box with its name in it. `keep` gets the new name, if there is one.
    pub(super) fn name_row(
        &mut self,
        row: Named,
        title: &str,
        label: &'static str,
        keep: impl Fn(&mut Self, String, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = cx.new(|cx| NameBox::new(title, label, window, cx));
        let sub = cx.subscribe_in(&name, window, move |ws, _, ev: &NameBoxDone, window, cx| {
            ws.renaming = None;
            if let Some(name) = ev.name.clone() {
                keep(ws, name, cx);
            }
            if ev.by_key {
                ws.focus_page(window, cx);
            }
            cx.notify();
        });
        self.renaming = Some((row, name, sub));
        cx.notify();
    }

    /// The text box in place of `row`, while its name is being changed.
    pub(super) fn render_name_row(&self, row: Named) -> Option<gpui_kit::AnyElement> {
        self.render_name_row_at(row, 0.)
    }

    /// The same for a row that stands further in.
    pub(super) fn render_name_row_at(&self, row: Named, indent: f32) -> Option<gpui_kit::AnyElement> {
        let (_, name, _) = self.renaming.as_ref().filter(|r| r.0 == row)?;
        let el = div().h(px(28.)).flex_none().pl(px(27. + indent)).pr(px(3.)).flex().flex_row().items_center().child(name.clone());
        Some(el.into_any_element())
    }

    /// The dialogue has a new name: its tab and the lists follow.
    pub(super) fn dialogue_renamed(&mut self, id: DialogueId, title: &str, cx: &mut Context<Self>) {
        for t in &mut self.tabs {
            if t.screen == (Screen::Dialogue { id: Some(id) }) {
                t.title = title_or_untitled(title);
            }
        }
        self.refresh_lists(cx);
        cx.notify();
    }

    /// Gives a dialogue a new name. Its tab, its page and the lists hear of it as `DialogueEvent::Renamed`.
    pub fn rename_dialogue(&mut self, id: DialogueId, name: String, cx: &mut Context<Self>) {
        let pending = crate::core(cx).dialogue_control(id, DialogueControl::Rename(name));
        cx.spawn(async move |this, cx| {
            if let Err(e) = pending.await {
                this.update(cx, |ws, cx| ws.tell(format!("{}: {}", e.title, e.detail), NoticeLevel::Error, cx)).ok();
            }
        })
        .detach();
    }

    /// Moves a dialogue to the trash and closes its tab. `undo_delete` brings it back.
    pub fn delete_dialogue(
        &mut self,
        id: DialogueId,
        title: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pending = crate::core(cx).delete_dialogue(id);
        cx.spawn_in(window, async move |this, cx| {
            let deleted = pending.await;
            this.update_in(cx, |ws, window, cx| match deleted {
                Ok(()) => {
                    let open = |t: &Tab| t.screen == Screen::Dialogue { id: Some(id) };
                    let tab = ws.tabs.iter().find(|t| open(t)).cloned();
                    while let Some(ix) = ws.tabs.iter().position(open) {
                        ws.close_tab(ix, window, cx);
                    }
                    ws.offer_undo(Trashed::Dialogue(DeletedDialogue { id, title, tab }), cx);
                    ws.refresh_lists(cx);
                }
                Err(e) => ws.tell(format!("{}: {}", e.title, e.detail), NoticeLevel::Error, cx),
            })
            .ok();
        })
        .detach();
    }

    /// The second half of `undo_delete`.
    pub(super) fn bring_dialogue_back(&mut self, d: DeletedDialogue, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let pending = crate::core(cx).restore_dialogue(d.id);
        cx.spawn_in(window, async move |this, cx| {
            let back = pending.await;
            this.update_in(cx, |ws, window, cx| match back {
                Ok(()) => {
                    ws.refresh_lists(cx);
                    if let Some(tab) = d.tab {
                        let ix = ws.add_tab(tab, window, cx);
                        ws.activate(ix, window, cx);
                    }
                }
                Err(e) => {
                    ws.deleted.push(Trashed::Dialogue(d));
                    ws.tell(format!("{}: {}", e.title, e.detail), NoticeLevel::Error, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Turns the dialogue's row in the sidebar into a text box.
    pub fn rename_dialogue_in_sidebar(&mut self, id: DialogueId, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, title)) = self.recent_dialogues.iter().find(|d| d.0 == id).cloned() else { return };
        let keep = move |ws: &mut Self, name: String, cx: &mut Context<Self>| ws.rename_dialogue(id, name, cx);
        self.name_row(Named::Dialogue(id), &title, "Name of the dialogue", keep, window, cx);
    }

    /// The dialogues under "Dialogues" in the sidebar, when they are unfolded.
    pub(super) fn render_dialogue_rows(
        &self,
        active: Option<&Screen>,
        cx: &mut Context<Self>,
    ) -> Vec<gpui_kit::AnyElement> {
        if !self.dialogues_open {
            return Vec::new();
        }
        let shown = if self.all_dialogues { self.recent_dialogues.len() } else { FIRST_DIALOGUES };
        let listed = self.recent_dialogues.iter().take(shown).enumerate();
        let mut rows: Vec<_> = listed
            .map(|(ix, (id, title))| {
                let on = active == Some(&Screen::Dialogue { id: Some(*id) });
                self.render_dialogue_row(ix, *id, title.clone(), on, cx)
            })
            .collect();
        if self.recent_dialogues.len() > FIRST_DIALOGUES {
            let label = if self.all_dialogues { "Show fewer" } else { "Show all" };
            let row = shell::nav_row("nav-all-dialogues", None, label, false, true, cx.listener(|ws, _, _, cx| {
                ws.all_dialogues = !ws.all_dialogues;
                cx.notify();
            }));
            rows.push(row.text_color(c(colors::TEXT_MUTED)).into_any_element());
        }
        rows
    }

    /// One dialogue in the sidebar, or the text box its name is changed in. Right-click (or Shift+F10), F2 and Delete
    /// act on it without opening it.
    fn render_dialogue_row(
        &self,
        ix: usize,
        id: DialogueId,
        title: SharedString,
        on: bool,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        if let Some(name) = self.render_name_row(Named::Dialogue(id)) {
            return name;
        }
        let me = cx.entity().downgrade();
        let opened = cx.listener(move |ws, _, window, cx| ws.open(Screen::Dialogue { id: Some(id) }, window, cx));
        shell::nav_row(("nav-dialogue", ix), None, title.clone(), on, true, opened)
            .key_context(ESSAY_ROW_CONTEXT)
            .on_action(cx.listener(move |ws, _: &RenameRow, window, cx| ws.rename_dialogue_in_sidebar(id, window, cx)))
            .on_action({
                let title = title.clone();
                cx.listener(move |ws, _: &DeleteRow, window, cx| ws.delete_dialogue(id, title.clone(), window, cx))
            })
            .context_menu(move |menu, _, _| {
                let (rename, delete, title) = (me.clone(), me.clone(), title.clone());
                menu.item(PopupMenuItem::new("Rename").on_click(move |_, window, cx| {
                    rename.update(cx, |ws, cx| ws.rename_dialogue_in_sidebar(id, window, cx)).ok();
                }))
                .item(PopupMenuItem::new("Delete").on_click(move |_, window, cx| {
                    delete.update(cx, |ws, cx| ws.delete_dialogue(id, title.clone(), window, cx)).ok();
                }))
            })
            .into_any_element()
    }
}
