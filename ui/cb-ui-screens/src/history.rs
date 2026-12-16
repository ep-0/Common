//! Essay version history (studio-ui.md §4.3, §6): snapshot list, read-only preview, restore.
//!
//! Also the note Version history dialog (§6): originals and rewrites, Copy text, Restore.
//!
//! TODO(prototype): diff against the current text, "Snapshot now", restore as a copy;
//! `restore_version` (G1) — restore uses `set_headline` / `edit_original` until the core has it.

use cb_types::{
    DocId, EntryDetail, EntryKind, HeadlinePref, OriginalText, Refinement, RefinementStatus, SaveReason, SnapshotMeta,
    TextAuthor,
};
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors};
use cb_ui_kit::Screen;
use cb_ui_richtext::RichTextView;
use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{
    AppContext as _, ClipboardItem, Context, Entity, FocusHandle, FontWeight,  InteractiveElement as _,
    IntoElement, ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, div, px,
};

use crate::book::BookScreen;

use crate::{set_status, with_workspace};

pub struct HistoryScreen {
    doc: DocId,
    title: String,
    snapshots: Vec<SnapshotMeta>,
    selected: Option<i64>,
    preview: Entity<RichTextView>,
}

impl HistoryScreen {
    pub fn new(doc: DocId, title: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let prose = cb_ui_kit::families(cx).prose;
        let preview = cx.new(|cx| {
            let mut v = RichTextView::new("", window, cx);
            v.use_studio_style(prose);
            v.read_only = true;
            v
        });
        let pending = cb_ui_kit::core(cx).snapshots(doc);
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(list) = pending.await {
                this.update_in(cx, |s, window, cx| {
                    s.snapshots = list;
                    if let Some(first) = s.snapshots.first().map(|m| m.id) {
                        s.select(first, window, cx);
                    }
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
        HistoryScreen { doc, title, snapshots: Vec::new(), selected: None, preview }
    }

    fn select(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = Some(id);
        let pending = cb_ui_kit::core(cx).snapshot_text(self.doc, id);
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(text) = pending.await {
                this.update_in(cx, |s, window, cx| s.preview.update(cx, |v, cx| v.load_markdown(&text, window, cx))).ok();
            }
        })
        .detach();
        cx.notify();
    }

    fn restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.preview.read(cx).save_markdown();
        let doc = self.doc;
        let pending = cb_ui_kit::core(cx).save_doc(doc, text, SaveReason::Explicit);
        cx.spawn_in(window, async move |_, cx| {
            let r = pending.await;
            cx.update(|window, cx| match r {
                Ok(_) => {
                    set_status(window, cx, "Restored this version");
                    // TODO(prototype): reload an essay tab that is already open on this document.
                    with_workspace(window, cx, move |ws, window, cx| ws.open(Screen::Essay { doc: Some(doc) }, window, cx));
                }
                Err(e) => set_status(window, cx, format!("Couldn't restore: {}", e.title)),
            })
            .ok();
        })
        .detach();
    }
}

impl Render for HistoryScreen {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.snapshots.iter().enumerate().map(|(ix, m)| {
            let id = m.id;
            let on = Some(id) == self.selected;
            let row = div()
                .id(("snap", ix))
                .px(px(14.))
                .py(px(10.))
                .rounded(px(6.))
                .cursor_pointer()
                .hover(|s| s.bg(c(colors::HOVER)))
                .child(div().child(m.created_at.strftime("%Y-%m-%d %H:%M").to_string()))
                .child(shell::muted(format!("{} · {} words", m.reason, m.words)))
                .on_click(cx.listener(move |s, _, window, cx| s.select(id, window, cx)));
            if on { row.bg(c(colors::HOVER)) } else { row }
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(shell::page_header(
                format!("Essays  /  {}  /  Version history", self.title),
                Button::new("restore")
                    .label("Restore this version")
                    .small()
                    .primary()
                    .on_click(cx.listener(|s, _, window, cx| s.restore(window, cx))),
            ))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_row()
                    .child(
                        div()
                            .id("snapshots")
                            .w(px(260.))
                            .h_full()
                            .overflow_y_scroll()
                            .p(px(8.))
                            .border_r_1()
                            .border_color(c(colors::BORDER))
                            .children(rows)
                            .when_none(self.snapshots.is_empty()),
                    )
                    .child(div().flex_1().min_w_0().h_full().pt(px(40.)).px(px(48.)).child(self.preview.clone())),
            )
    }
}

trait NoneExt: Sized {
    fn when_none(self, empty: bool) -> Self;
}
impl NoneExt for gpui_kit::Stateful<gpui_kit::Div> {
    fn when_none(self, empty: bool) -> Self {
        if empty { self.child(shell::muted("No versions saved yet.")) } else { self }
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
            NoteVersion::Rewrite(r) if r.status != RefinementStatus::Ok => ("AI rewrite (not used)".to_string(), IconName::Sparkles),
            NoteVersion::Rewrite(_) => ("AI rewrite".to_string(), IconName::Sparkles),
            NoteVersion::Original(o) => match &o.author {
                TextAuthor::Model { model } => (format!("Summary by {model}"), IconName::Sparkles),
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
            div()
                .id(("note-version", ix))
                .px(px(10.))
                .py(px(9.))
                .rounded(px(7.))
                .flex()
                .flex_row()
                .gap(px(8.))
                .cursor_pointer()
                .hover(|s| s.bg(c(colors::HOVER)))
                .when_on(on)
                .child(shell::icon(icon, 15., if on { 0xB9B8FF } else { colors::TEXT_MUTED }))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(div().text_size(px(13.)).text_color(c(if on { colors::TEXT_STRONG } else { 0xD4D4DA })).child(title))
                        .child(div().text_size(px(12.)).text_color(c(if on { 0xA6A6B0 } else { colors::TEXT_MUTED })).child(meta)),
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
                    .border_color(c(0x222329))
                    .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child("Version history"))
                    .child(Button::new("vh-close").icon(IconName::X).xsmall().ghost().on_click(cx.listener(|h, _, window, cx| h.close(window, cx)))),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_row()
                    .child(
                        div()
                            .id("vh-list")
                            .w(px(232.))
                            .h_full()
                            .overflow_y_scroll()
                            .p(px(10.))
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .bg(c(0x141519))
                            .border_r_1()
                            .border_color(c(0x222329))
                            .children(rows),
                    )
                    .child(
                        div()
                            .id("vh-text")
                            .flex_1()
                            .min_w_0()
                            .overflow_y_scroll()
                            .px(px(32.))
                            .py(px(28.))
                            .flex()
                            .flex_col()
                            .gap(px(12.))
                            .child(body)
                            .children(context.map(shell::muted)),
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
                    .border_color(c(0x222329))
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
        if on { self.bg(c(0x1F1F35)) } else { self }
    }
}
