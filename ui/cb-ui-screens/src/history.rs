//! Essay version history (studio-ui.md §4.3, §6): snapshot list, read-only preview, restore.
//!
//! Also the note Version history dialog (§6): originals and rewrites, Copy text, Restore.
//!
//! TODO(prototype): diff against the current text, restore as a copy;
//! `restore_version` (G1) — restore uses `set_headline` / `edit_original` until the core has it.

use cb_types::{
    CoreEvent, DocId, EntryDetail, EntryKind, HeadlinePref, OriginalText, Refinement, RefinementStatus, SnapshotMeta, TextAuthor,
    Timestamp, kept, versions,
};
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors, px};
use cb_ui_kit::{Screen, Workspace};
use cb_ui_richtext::RichTextView;
use gpui_kit::assets::IconName;
use gpui_kit::component::{Disableable as _, Sizable as _};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::{
    AppContext as _, ClipboardItem, Context, Entity, EntityId, FocusHandle, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, Role, StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, div,
};

use crate::book::BookScreen;
use crate::essay::EssayScreen;

use crate::{set_status, with_workspace};

pub struct HistoryScreen {
    doc: DocId,
    title: String,
    pub snapshots: Vec<SnapshotMeta>,
    loaded: bool,
    pub selected: Option<i64>,
    /// The version in the preview, and its text as it was kept.
    pub shown: Option<(i64, String)>,
    preview: Entity<RichTextView>,
    in_sight: bool,
    /// The essay, while it is open: it may be beside this page, and changed.
    essay: Option<(EntityId, gpui_kit::Subscription)>,
    /// How much of it was saved when the versions were read.
    saved: u64,
    _subs: Vec<gpui_kit::Subscription>,
}

/// How wide the list of versions is.
const LIST: f32 = 260.;
/// The page narrower than this has them in a menu.
const WITH_LIST: f32 = 640.;

impl HistoryScreen {
    pub fn new(doc: DocId, title: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let prose = cb_ui_kit::families(cx).prose;
        let preview = cx.new(|cx| {
            let mut v = RichTextView::new("", window, cx);
            v.use_studio_style(prose);
            v.read_only = true;
            v
        });
        let look = crate::essay_look::follow(&preview, cx);
        let renamed = cb_ui_kit::events::subscribe(cx, |s: &mut Self, ev, cx| {
            if let CoreEvent::DocMoved { doc, title, .. } = ev
                && *doc == s.doc
            {
                s.title.clone_from(title);
                cx.notify();
            }
        });
        let mut subs = vec![renamed, look];
        // There may be newer versions each time the page is opened.
        subs.extend(Workspace::global(cx).map(|ws| {
            cx.observe_in(&ws, window, |s, ws, window, cx| {
                let now = ws.read(cx).in_sight(cx.entity_id());
                s.follow_essay(&ws, window, cx);
                if now && !std::mem::replace(&mut s.in_sight, now) {
                    s.load(window, cx);
                }
                s.in_sight = now;
            })
        }));
        let mut me = HistoryScreen {
            doc,
            title,
            snapshots: Vec::new(),
            loaded: false,
            selected: None,
            shown: None,
            preview,
            in_sight: true,
            essay: None,
            saved: 0,
            _subs: subs,
        };
        me.load(window, cx);
        me
    }

    /// Reads the versions again whenever the essay beside this page is saved, or an older version came back there.
    fn follow_essay(&mut self, ws: &Entity<Workspace>, window: &mut Window, cx: &mut Context<Self>) {
        let screen = Screen::Essay { doc: Some(self.doc) };
        let open = ws.read(cx).tabs.iter().find(|t| t.screen == screen).map(|t| t.view.view.clone());
        let essay = open.and_then(|v| v.downcast::<EssayScreen>().ok());
        if essay.as_ref().map(Entity::entity_id) == self.essay.as_ref().map(|(id, _)| *id) {
            return;
        }
        self.saved = essay.as_ref().map_or(0, |e| e.read(cx).saved_so_far());
        self.essay = essay.map(|essay| {
            let told = cx.observe_in(&essay, window, |s, essay, window, cx| {
                let saved = essay.read(cx).saved_so_far();
                if s.in_sight && std::mem::replace(&mut s.saved, saved) != saved {
                    s.load(window, cx);
                }
            });
            (essay.entity_id(), told)
        });
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pending = cb_ui_kit::core(cx).snapshots(self.doc);
        cx.spawn_in(window, async move |this, cx| {
            let list = pending.await;
            this.update_in(cx, |s, window, cx| {
                match list {
                    Ok(list) => s.snapshots = list,
                    Err(e) => set_status(window, cx, format!("{}: {}", e.title, e.detail)),
                }
                s.loaded = true;
                let there = s.selected.filter(|id| s.snapshots.iter().any(|m| m.id == *id));
                // The one that is shown stays where it is scrolled to: a version does not change.
                let shown = there.is_some() && s.chosen().is_some();
                if let Some(id) = there.or(s.snapshots.first().map(|m| m.id)).filter(|_| !shown) {
                    s.select(id, window, cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn select(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = Some(id);
        let pending = cb_ui_kit::core(cx).snapshot_text(self.doc, id);
        cx.spawn_in(window, async move |this, cx| {
            let text = pending.await;
            this.update_in(cx, |s, window, cx| match text {
                Ok(text) if s.selected == Some(id) => {
                    s.preview.update(cx, |v, cx| v.load_markdown(&text, window, cx));
                    s.shown = Some((id, text));
                    cx.notify();
                }
                Ok(_) => {}
                Err(e) => set_status(window, cx, format!("{}: {}", e.title, e.detail)),
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// The text to restore: that of the chosen version, once it is in the preview.
    fn chosen(&self) -> Option<&String> {
        self.shown.as_ref().filter(|(id, _)| Some(*id) == self.selected).map(|(_, text)| text)
    }

    /// The essay itself puts the version in its text, in its tab, so nothing there can undo it later.
    pub fn restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = self.chosen().cloned() else { return };
        let essay = Screen::Essay { doc: Some(self.doc) };
        with_workspace(window, cx, move |ws, window, cx| {
            ws.open(essay.clone(), window, cx);
            let tab = ws.tabs.iter().find(|t| t.screen == essay);
            if let Some(essay) = tab.and_then(|t| t.view.view.clone().downcast::<EssayScreen>().ok()) {
                essay.update(cx, |e, cx| e.restore_version(text, window, cx));
            }
        });
    }
}

impl HistoryScreen {
    fn render_list(&self, now: Timestamp, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let rows = self.snapshots.iter().enumerate().map(|(ix, m)| {
            let id = m.id;
            let on = Some(id) == self.selected;
            let when = versions::version_time(m.created_at, now);
            let note = kept::note(&m.reason);
            let name = note.map_or_else(|| when.clone(), |note| format!("{when}. {note}"));
            let row = shell::pressable(div().id(("snap", ix)), Role::Button, name)
                .aria_selected(on)
                .px(px(14.))
                .py(px(10.))
                .rounded(px(6.))
                .hover(|s| s.bg(c(colors::HOVER)))
                .child(div().child(when))
                .children(note.map(shell::muted))
                .on_click(cx.listener(move |s, _, window, cx| s.select(id, window, cx)));
            if on { row.bg(c(colors::SELECTED)) } else { row }
        });
        let rows: Vec<_> = rows.collect();
        cb_ui_kit::scrolls(
            div()
                .id("snapshots")
                .w(px(LIST))
                .flex_none()
                .h_full()
                .p(px(8.))
                .border_r_1()
                .border_color(c(colors::BORDER))
                .children(rows)
                .children(self.none_yet().map(|none| none.p(px(8.)))),
        )
    }

    /// The versions in a menu, which is called after the one that is shown.
    fn render_menu(&self, now: Timestamp, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let chosen = self.snapshots.iter().find(|m| Some(m.id) == self.selected)?;
        let when = versions::version_time(chosen.created_at, now);
        let one = |m: &SnapshotMeta| (m.id, versions::version_time(m.created_at, now), kept::note(&m.reason));
        let all: Vec<_> = self.snapshots.iter().map(one).collect();
        let (me, here) = (cx.weak_entity(), chosen.id);
        let menu = Button::new("versions")
            .label(when.clone())
            .accessibility_label(format!("Version: {when}"))
            .small()
            .ghost()
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                all.iter().fold(menu.max_h(px(420.)).scrollable(true), |menu, (id, when, note)| {
                    let (me, id, when, note) = (me.clone(), *id, when.clone(), *note);
                    let name = note.map_or_else(|| when.clone(), |note| format!("{when}. {note}"));
                    let item = PopupMenuItem::element(move |_, _| {
                        div().py(px(2.)).flex().flex_col().child(when.clone()).children(note.map(shell::muted))
                    });
                    menu.item(item.accessibility_label(name).checked(id == here).on_click(move |_, window, cx| {
                        me.update(cx, |s, cx| s.select(id, window, cx)).ok();
                    }))
                })
            });
        Some(menu)
    }

    fn none_yet(&self) -> Option<gpui_kit::Div> {
        let none = self.loaded && self.snapshots.is_empty();
        none.then(|| shell::muted("Earlier versions appear here as you write."))
    }
}

impl Render for HistoryScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let wide = crate::page_width(cx.entity_id(), window, cx);
        let now = Timestamp::now();
        let in_menu = wide < WITH_LIST;
        let name = if in_menu {
            "Version history".to_owned()
        } else {
            format!("Essays  ›  {}  ›  Version history", self.title)
        };
        let menu = if in_menu { self.render_menu(now, cx) } else { None };
        let actions = div().flex_none().flex().flex_row().items_center().gap(px(6.)).children(menu).child(
            Button::new("restore")
                .label(if in_menu { "Restore" } else { "Restore this version" })
                .accessibility_label("Restore this version")
                .small()
                .primary()
                .disabled(self.chosen().is_none())
                .on_click(cx.listener(|s, _, window, cx| s.restore(window, cx))),
        );
        let around = crate::around_text(if in_menu { wide } else { wide - LIST });
        let top = px(if in_menu { 16. } else { 40. });
        let preview = div().flex_1().min_w_0().h_full().pt(top).px(px(around));
        // Beside the text too, where there is nothing but the page.
        let preview = preview.on_scroll(cx.listener(|s, e, window, cx| s.preview.update(cx, |v, cx| v.wheel(e, window, cx))));
        let preview = preview.child(match self.none_yet().filter(|_| in_menu) {
            Some(none) => none.px(px(20.)).into_any_element(),
            None => self.preview.clone().into_any_element(),
        });
        let preview = cb_ui_kit::around("version-text", &self.preview.read(cx).scroll_handle(), preview).free(top);
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(shell::page_header(div().flex_1().min_w_0().mr(px(8.)).truncate().child(name), actions))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_row()
                    .children((!in_menu).then(|| self.render_list(now, cx)))
                    .child(preview),
            )
    }
}

/// One version of a note as the dialog lists it.
#[derive(Clone, Debug)]
pub enum NoteVersion {
    Original(OriginalText),
    Rewrite(Refinement),
}

impl NoteVersion {
    fn text(&self) -> &str {
        match self {
            NoteVersion::Original(o) => &o.text,
            NoteVersion::Rewrite(r) => &r.text,
        }
    }
}

/// Version history of a note (overlay dialog).
pub struct NoteHistory {
    detail: EntryDetail,
    book: WeakEntity<BookScreen>,
    pub versions: Vec<NoteVersion>,
    /// Index into `versions` of the current text.
    pub current: usize,
    pub selected: usize,
    pub focus: FocusHandle,
    busy: bool,
}

impl NoteHistory {
    pub fn new(detail: EntryDetail, book: WeakEntity<BookScreen>, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        let quote = matches!(detail.summary.kind, EntryKind::Quote | EntryKind::Excerpt);
        let mut versions: Vec<NoteVersion> = Vec::new();
        if !quote {
            let mut rw: Vec<_> = detail.refinements.clone();
            rw.sort_by_key(|r| std::cmp::Reverse(r.created_at));
            versions.extend(rw.into_iter().map(NoteVersion::Rewrite));
        }
        let mut origs = detail.originals.clone();
        origs.sort_by_key(|o| std::cmp::Reverse(o.version));
        versions.extend(origs.into_iter().map(NoteVersion::Original));
        let latest_original = versions.iter().position(|v| matches!(v, NoteVersion::Original(_)));
        let current = match detail.headline {
            HeadlinePref::Original => latest_original,
            HeadlinePref::Refinement(rid) => {
                versions.iter().position(|v| matches!(v, NoteVersion::Rewrite(r) if r.id == rid))
            }
            HeadlinePref::Auto if detail.summary.showing_refinement => versions
                .iter()
                .position(|v| matches!(v, NoteVersion::Rewrite(r) if r.status == RefinementStatus::Ok)),
            HeadlinePref::Auto => latest_original,
        }
        .or(latest_original)
        .unwrap_or(0);
        // Open on the first original when the current text is a rewrite, else the newest other version.
        let first_original = versions.iter().rposition(|v| matches!(v, NoteVersion::Original(_)));
        let selected = if matches!(versions.get(current), Some(NoteVersion::Rewrite(_))) {
            first_original.unwrap_or(current)
        } else {
            (0..versions.len()).find(|&i| i != current).unwrap_or(current)
        };
        NoteHistory { detail, book, versions, current, selected, focus: cx.focus_handle(), busy: false }
    }

    fn title_meta(&self, ix: usize) -> (String, String, IconName) {
        let v = &self.versions[ix];
        let date = v_date(v);
        let first_original = self.versions.iter().rposition(|v| matches!(v, NoteVersion::Original(_)));
        let (kind, icon) = match v {
            NoteVersion::Rewrite(r) if r.status != RefinementStatus::Ok => ("AI rewrite (not used)".to_string(), IconName::Feather),
            NoteVersion::Rewrite(_) => ("AI rewrite".to_string(), IconName::Feather),
            NoteVersion::Original(o) => match &o.author {
                TextAuthor::Model { .. } => ("AI summary".to_string(), IconName::Feather),
                TextAuthor::User if Some(ix) == first_original => ("Original".to_string(), IconName::PenLine),
                TextAuthor::User => ("Your edit".to_string(), IconName::PenLine),
            },
        };
        if ix == self.current {
            ("Current version".into(), format!("{kind} · {date}"), icon)
        } else if kind == "Original" {
            (kind, format!("As captured · {date}"), icon)
        } else {
            (kind, date, icon)
        }
    }

    fn close(&self, window: &mut Window, cx: &mut Context<Self>) {
        with_workspace(window, cx, |ws, window, cx| ws.close_overlay(window, cx));
    }

    fn copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(v) = self.versions.get(self.selected) {
            cx.write_to_clipboard(ClipboardItem::new_string(v.text().to_string()));
            set_status(window, cx, "Copied");
        }
    }

    fn restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(v) = self.versions.get(self.selected).cloned() else { return };
        if self.busy || self.selected == self.current {
            return;
        }
        self.busy = true;
        let id = self.detail.summary.id;
        let core = cb_ui_kit::core(cx);
        let latest_original = self.versions.iter().position(|v| matches!(v, NoteVersion::Original(_)));
        let is_latest_original = Some(self.selected) == latest_original;
        let book = self.book.clone();
        let what = if matches!(&v, NoteVersion::Original(_)) { "Restored the original" } else { "Restored this version" };
        cx.spawn_in(window, async move |this, cx| {
            let r = match v {
                NoteVersion::Rewrite(rw) => core.set_headline(id, HeadlinePref::Refinement(rw.id)).await,
                NoteVersion::Original(_) if is_latest_original => core.set_headline(id, HeadlinePref::Original).await,
                NoteVersion::Original(o) => match core.edit_original(id, o.text).await {
                    Ok(_) => core.set_headline(id, HeadlinePref::Original).await,
                    Err(e) => Err(e),
                },
            };
            this.update_in(cx, |h, window, cx| {
                h.busy = false;
                match r {
                    Ok(()) => {
                        set_status(window, cx, what);
                        book.update(cx, |b, cx| b.refresh_selected(cx)).ok();
                        h.close(window, cx);
                    }
                    Err(e) => set_status(window, cx, format!("Couldn't restore: {}", e.title)),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }
}

fn v_date(v: &NoteVersion) -> String {
    let ts = match v {
        NoteVersion::Original(o) => o.created_at,
        NoteVersion::Rewrite(r) => r.created_at,
    };
    crate::relative_date(ts, cb_types::Timestamp::now())
}

impl Render for NoteHistory {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let prose = cb_ui_kit::families(cx).prose;
        let quote = matches!(self.detail.summary.kind, EntryKind::Quote | EntryKind::Excerpt);
        let rows = (0..self.versions.len()).map(|ix| {
            let (title, meta, icon) = self.title_meta(ix);
            let on = ix == self.selected;
            shell::pressable(div().id(("note-version", ix)), Role::Button, format!("{title}, {meta}"))
                .aria_selected(on)
                .px(px(10.))
                .py(px(9.))
                .rounded(px(7.))
                .flex()
                .flex_row()
                .gap(px(8.))
                .hover(|s| s.bg(c(colors::HOVER)))
                .when_on(on)
                .child(shell::icon(icon, 15., if on { colors::ACCENT } else { colors::TEXT_MUTED }))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(div().text_size(px(13.)).text_color(c(if on { colors::TEXT_STRONG } else { colors::TEXT_BODY })).child(title))
                        .child(div().text_size(px(12.)).text_color(c(if on { colors::TEXT_STATUS } else { colors::TEXT_MUTED })).child(meta)),
                )
                .on_click(cx.listener(move |h, _, _, cx| {
                    h.selected = ix;
                    cx.notify();
                }))
        });
        let text = self.versions.get(self.selected).map(|v| v.text().to_string()).unwrap_or_default();
        let body = div()
            .font_family(prose)
            .text_size(px(20.))
            .line_height(px(31.))
            .text_color(c(colors::TEXT))
            .child(text);
        let body = if quote { body.italic() } else { body };
        let context = self.versions.get(self.selected).map(|v| match v {
            NoteVersion::Original(o) if matches!(o.author, TextAuthor::User) => format!("Captured {}", v_date(v)).replace("Captured Just now", "Captured just now"),
            NoteVersion::Original(_) => format!("Summarised · {}", v_date(v)),
            NoteVersion::Rewrite(_) => format!("Rewritten · {}", v_date(v)),
        });
        let is_current = self.selected == self.current;
        div()
            .id("note-history")
            .track_focus(&self.focus)
            .w(px(720.))
            .h(px(460.))
            .flex()
            .flex_col()
            .rounded(px(12.))
            .border_1()
            .border_color(c(colors::BORDER))
            .bg(c(colors::POPOVER))
            .overflow_hidden()
            .child(
                div()
                    .h(px(52.))
                    .px(px(20.))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(c(colors::BORDER))
                    .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child("Version history"))
                    .child(Button::new("vh-close").icon(IconName::X).tooltip("Close (Esc)").xsmall().ghost().on_click(cx.listener(|h, _, window, cx| h.close(window, cx)))),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_row()
                    .child(
                        cb_ui_kit::scrolls(
                            div()
                                .id("vh-list")
                                .w(px(232.))
                                .h_full()
                                .p(px(10.))
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .bg(c(colors::WELL))
                                .border_r_1()
                                .border_color(c(colors::BORDER))
                                .children(rows),
                        ),
                    )
                    .child(
                        cb_ui_kit::scrolls(
                            div()
                                .id("vh-text")
                                .flex_1()
                                .min_w_0()
                                .px(px(32.))
                                .py(px(28.))
                                .flex()
                                .flex_col()
                                .gap(px(12.))
                                .child(body)
                                .children(context.map(shell::muted)),
                        ),
                    ),
            )
            .child(
                div()
                    .h(px(60.))
                    .px(px(20.))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .border_t_1()
                    .border_color(c(colors::BORDER))
                    .child(shell::muted("Restoring never deletes a version."))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.))
                            .child(Button::new("vh-copy").icon(IconName::Copy).label("Copy text").small().outline().on_click(
                                cx.listener(|h, _, window, cx| h.copy(window, cx)),
                            ))
                            .child(if is_current {
                                shell::muted("This is the current version").into_any_element()
                            } else {
                                Button::new("vh-restore")
                                    .icon(IconName::RotateCcw)
                                    .label("Restore this version")
                                    .small()
                                    .primary()
                                    .loading(self.busy)
                                    .on_click(cx.listener(|h, _, window, cx| h.restore(window, cx)))
                                    .into_any_element()
                            }),
                    ),
            )
    }
}

trait SelOn: Sized {
    fn when_on(self, on: bool) -> Self;
}
impl SelOn for gpui_kit::Stateful<gpui_kit::Div> {
    fn when_on(self, on: bool) -> Self {
        if on { self.bg(c(colors::SELECTED)) } else { self }
    }
}
