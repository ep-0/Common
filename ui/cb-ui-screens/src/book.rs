//! Common Book screen (studio-ui.md §4.2): views, search field, a calm note list grouped by date
//! (kind icon + one line + relative date) and the detail panel (headline, tags, Insert in essay,
//! Discuss, Sources, Related; ⋯ → Version history…).
//!
//! TODO(prototype): sort menu, Archived/Trash views, facets, folios, inbox review verbs, in-place
//! editing, Change kind / Rewrite menus, near-duplicates, attribution caution, paging past 100,
//! undo lines, keyboard navigation of the list.

use cb_types::{EntryDetail, EntryId, EntryKind, EntryPatch, EntryQuery, EntrySummary, Seed, Timestamp};
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors};
use cb_ui_kit::ScreenView;
use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    AppContext as _, ClipboardItem, Context, Entity, FontWeight,  InteractiveElement as _, IntoElement,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window, div, px,
};

use crate::essay::{last_essay, source_row, start_and_open};
use crate::history::NoteHistory;
use crate::{date_group, kind_icon, kind_name, relative_date, set_status, with_workspace};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BookView {
    All,
    Inbox,
    Quotes,
    Thoughts,
    Questions,
}

impl BookView {
    pub const ALL: [BookView; 5] = [BookView::All, BookView::Inbox, BookView::Quotes, BookView::Thoughts, BookView::Questions];
    fn label(self) -> &'static str {
        match self {
            BookView::All => "All notes",
            BookView::Inbox => "Inbox",
            BookView::Quotes => "Quotes",
            BookView::Thoughts => "Thoughts",
            BookView::Questions => "Questions",
        }
    }
    fn short(self) -> &'static str {
        match self {
            BookView::All => "All",
            other => other.label(),
        }
    }
    pub fn query(self, text: String) -> EntryQuery {
        let mut q = EntryQuery { text: (!text.trim().is_empty()).then_some(text), ..EntryQuery::default() };
        match self {
            BookView::All => {}
            BookView::Inbox => q.inbox = true,
            BookView::Quotes => q.kinds = vec![EntryKind::Quote, EntryKind::Excerpt],
            BookView::Thoughts => q.kinds = vec![EntryKind::Thought, EntryKind::Observation, EntryKind::Insight],
            BookView::Questions => q.kinds = vec![EntryKind::Question],
        }
        q
    }
}

pub struct BookScreen {
    pub view: BookView,
    filter: Entity<InputState>,
    pub entries: Vec<EntrySummary>,
    pub total: u64,
    pub selected: Option<EntryId>,
    pub detail: Option<EntryDetail>,
    menu_open: bool,
    _load: Option<Task<()>>,
    _detail: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

impl BookScreen {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Search or filter notes…"));
        let sub = cx.subscribe_in(&filter, window, |this, _, ev: &InputEvent, _, cx| {
            if let InputEvent::Change = ev {
                this.reload(cx);
            }
        });
        let events = cb_ui_kit::events::subscribe(cx, |this: &mut BookScreen, ev, cx| {
            use cb_types::CoreEvent as E;
            let touched = match ev {
                E::EntryCreated(_) | E::EntryRemoved(_) => {
                    this.reload(cx);
                    None
                }
                E::EntryUpdated(s) => Some(s.id),
                E::RefinementReady { entry, .. } | E::Resources { entry, .. } | E::Related { entry, .. } => Some(*entry),
                _ => None,
            };
            if let Some(id) = touched.filter(|id| this.selected == Some(*id)) {
                this.load_detail(id, cx);
            }
        });
        let mut s = BookScreen {
            view: BookView::All,
            filter,
            entries: Vec::new(),
            total: 0,
            selected: None,
            detail: None,
            menu_open: false,
            _load: None,
            _detail: None,
            _subs: vec![sub, events],
        };
        s.reload(cx);
        s
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let text = self.filter.read(cx).value().to_string();
        let pending = cb_ui_kit::core(cx).query_entries(self.view.query(text));
        self._load = Some(cx.spawn(async move |this, cx| {
            if let Ok(page) = pending.await {
                this.update(cx, |s, cx| {
                    s.total = page.total;
                    s.entries = page.items;
                    let still = s.selected.is_some_and(|id| s.entries.iter().any(|e| e.id == id));
                    if !still {
                        s.selected = None;
                        s.detail = None;
                        if let Some(first) = s.entries.first().map(|e| e.id) {
                            s.select(first, cx);
                        }
                    }
                    cx.notify();
                })
                .ok();
            }
        }));
    }

    pub fn select(&mut self, id: EntryId, cx: &mut Context<Self>) {
        self.selected = Some(id);
        self.menu_open = false;
        cb_ui_kit::core(cx).mark_seen(id);
        self.load_detail(id, cx);
        cx.notify();
    }

    fn load_detail(&mut self, id: EntryId, cx: &mut Context<Self>) {
        let pending = cb_ui_kit::core(cx).entry_detail(id);
        self._detail = Some(cx.spawn(async move |this, cx| {
            if let Ok(d) = pending.await {
                this.update(cx, |s, cx| {
                    if s.selected == Some(id) {
                        s.detail = d;
                        cx.notify();
                    }
                })
                .ok();
            }
        }));
    }

    pub fn set_view(&mut self, v: BookView, cx: &mut Context<Self>) {
        self.view = v;
        self.selected = None;
        self.detail = None;
        self.reload(cx);
    }

    fn patch(&mut self, id: EntryId, p: EntryPatch, done: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        self.menu_open = false;
        let pending = cb_ui_kit::core(cx).patch_entry(id, p);
        cx.spawn_in(window, async move |this, cx| {
            let r = pending.await;
            this.update_in(cx, |s, window, cx| {
                match r {
                    Ok(_) => set_status(window, cx, done),
                    Err(e) => set_status(window, cx, format!("Couldn't change the note: {}", e.title)),
                }
                s.reload(cx);
                if let Some(id) = s.selected {
                    s.load_detail(id, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn insert_in_essay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.detail.as_ref() else { return };
        let (id, kind) = (d.summary.id, d.summary.kind);
        let Some(essay) = last_essay(cx) else {
            set_status(window, cx, "Open an essay first");
            return;
        };
        let title = essay.read(cx).title();
        essay.update(cx, |e, cx| e.insert_note(id, kind, window, cx));
        set_status(window, cx, format!("Inserted in {title}"));
    }

    pub fn open_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu_open = false;
        let Some(d) = self.detail.clone() else { return };
        let me = cx.entity().downgrade();
        let dlg = cx.new(|cx| NoteHistory::new(d, me, window, cx));
        let focus = dlg.read(cx).focus.clone();
        with_workspace(window, cx, move |ws, window, cx| {
            ws.show_overlay(ScreenView { view: dlg.into(), focus: Some(focus) }, window, cx)
        });
        cx.notify();
    }

    /// Called by the Version history dialog after a restore.
    pub fn refresh_selected(&mut self, cx: &mut Context<Self>) {
        self.reload(cx);
        if let Some(id) = self.selected {
            self.load_detail(id, cx);
        }
    }

    fn render_menu(&self, s: &EntrySummary, cx: &mut Context<Self>) -> impl IntoElement {
        let (id, pinned, archived) = (s.id, s.pinned, s.archived);
        let text = s.display_text.clone();
        let item = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .h(px(28.))
                .px(px(10.))
                .flex()
                .items_center()
                .rounded(px(5.))
                .text_size(px(13.))
                .cursor_pointer()
                .hover(|s| s.bg(c(colors::HOVER)))
                .child(label)
        };
        div()
            .mx(px(12.))
            .p(px(4.))
            .flex()
            .flex_col()
            .rounded(px(8.))
            .border_1()
            .border_color(c(colors::BORDER))
            .bg(c(colors::POPOVER))
            .child(item("m-history", "Version history…").on_click(cx.listener(|b, _, window, cx| b.open_history(window, cx))))
            .child(item("m-copy", "Copy text").on_click(cx.listener(move |b, _, window, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                b.menu_open = false;
                set_status(window, cx, "Copied");
                cx.notify();
            })))
            .child(item("m-pin", if pinned { "Unpin" } else { "Pin" }).on_click(cx.listener(move |b, _, window, cx| {
                b.patch(id, EntryPatch { pinned: Some(!pinned), ..Default::default() }, "Updated", window, cx)
            })))
            .child(item("m-archive", if archived { "Unarchive" } else { "Archive" }).on_click(cx.listener(
                move |b, _, window, cx| {
                    let done = if archived { "Unarchived" } else { "Archived" };
                    b.patch(id, EntryPatch { archived: Some(!archived), ..Default::default() }, done, window, cx)
                },
            )))
    }

    fn render_detail(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let Some(d) = &self.detail else {
            return div().p(px(20.)).child(shell::muted("Select a note to see it here.")).into_any_element();
        };
        let prose = cb_ui_kit::families(cx).prose;
        let s = &d.summary;
        let id = s.id;
        let quote = matches!(s.kind, EntryKind::Quote | EntryKind::Excerpt);
        let date = relative_date(s.created_at, Timestamp::now());
        let essay_title = last_essay(cx).map(|e| e.read(cx).title());
        let headline = div()
            .font_family(prose.clone())
            .text_size(px(19.))
            .line_height(px(28.))
            .text_color(c(colors::TEXT_STRONG))
            .child(s.display_text.clone());
        let headline = if quote { headline.italic() } else { headline };
        let tags = s.tags.iter().take(5).enumerate().map(|(ix, t)| {
            let name = t.name.clone();
            let filter = self.filter.clone();
            div()
                .id(("tag", ix))
                .px(px(8.))
                .h(px(22.))
                .flex()
                .items_center()
                .rounded(px(6.))
                .bg(c(0x1D1E23))
                .text_size(px(12.))
                .text_color(c(colors::TEXT_NAV))
                .cursor_pointer()
                .child(format!("#{name}"))
                .on_click(cx.listener(move |b, _, window, cx| {
                    filter.update(cx, |f, cx| f.set_value(format!("#{name}"), window, cx));
                    b.reload(cx);
                }))
        });
        let tags: Vec<_> = tags.collect();
        let sources = d.resources.iter().take(3).map(source_row).collect::<Vec<_>>();
        let related = d.related.iter().take(3).enumerate().map(|(ix, r)| {
            let rid = r.id;
            div()
                .id(("related-note", ix))
                .py(px(4.))
                .flex()
                .flex_row()
                .gap(px(8.))
                .cursor_pointer()
                .hover(|s| s.bg(c(colors::HOVER)))
                .child(shell::icon(IconName::FileText, 14., colors::TEXT_MUTED))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(12.5))
                        .line_height(px(19.))
                        .text_color(c(0xD4D4DA))
                        .line_clamp(2)
                        .child(if r.excerpt.is_empty() { r.title.clone() } else { r.excerpt.clone() }),
                )
                .on_click(cx.listener(move |b, _, _, cx| b.select(rid, cx)))
        });
        let related: Vec<_> = related.collect();
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(44.))
                    .pl(px(20.))
                    .pr(px(10.))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .child(shell::icon(kind_icon(s.kind), 14., colors::TEXT_STATUS))
                    .child(div().text_size(px(12.5)).text_color(c(colors::TEXT_NAV)).child(kind_name(s.kind)))
                    .child(div().flex_1().text_size(px(12.5)).text_color(c(colors::TEXT_MUTED)).child(format!("· {date}")))
                    .child(
                        Button::new("more")
                            .icon(IconName::Ellipsis)
                            .xsmall()
                            .ghost()
                            .tooltip("More actions")
                            .on_click(cx.listener(|b, _, _, cx| {
                                b.menu_open = !b.menu_open;
                                cx.notify();
                            })),
                    ),
            )
            .children(self.menu_open.then(|| self.render_menu(s, cx)))
            .child(
                div()
                    .px(px(20.))
                    .pt(px(8.))
                    .pb(px(20.))
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .child(headline)
                    .children(s.author.clone().filter(|_| quote).map(|a| {
                        div().text_size(px(14.5)).text_color(c(colors::TEXT_STATUS)).child(format!("— {a}"))
                    }))
                    .children((!s.tags.is_empty()).then(|| div().flex().flex_row().flex_wrap().gap(px(6.)).children(tags)))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(6.))
                            .child(
                                Button::new("insert-in-essay")
                                    .icon(IconName::CornerDownLeft)
                                    .label("Insert in essay")
                                    .small()
                                    .primary()
                                    .tooltip(match &essay_title {
                                        Some(t) => format!("Insert in {t}"),
                                        None => "Open an essay first".to_string(),
                                    })
                                    .on_click(cx.listener(|b, _, window, cx| b.insert_in_essay(window, cx))),
                            )
                            .child(
                                Button::new("discuss")
                                    .icon(IconName::MessageCircle)
                                    .label("Discuss")
                                    .small()
                                    .outline()
                                    .on_click(move |_, window, cx| start_and_open(Seed::Entry(id), None, window, cx)),
                            ),
                    )
                    .children((!sources.is_empty()).then(|| {
                        div()
                            .pt(px(12.))
                            .border_t_1()
                            .border_color(c(colors::BORDER))
                            .flex()
                            .flex_col()
                            .gap(px(10.))
                            .child(section_label("Sources"))
                            .children(sources)
                    }))
                    .children((!related.is_empty()).then(|| {
                        div()
                            .pt(px(12.))
                            .border_t_1()
                            .border_color(c(colors::BORDER))
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(section_label("Related"))
                            .children(related)
                    })),
            )
            .into_any_element()
    }

    fn render_row(&self, ix: usize, e: &EntrySummary, now: Timestamp, cx: &mut Context<Self>) -> impl IntoElement {
        let prose = cb_ui_kit::families(cx).prose;
        let id = e.id;
        let on = Some(id) == self.selected;
        let quote = matches!(e.kind, EntryKind::Quote | EntryKind::Excerpt);
        let one_line = e.display_text.lines().next().unwrap_or_default().to_string();
        let text = div()
            .min_w_0()
            .truncate()
            .text_color(c(if on { colors::TEXT_STRONG } else { 0xD4D4DA }))
            .child(one_line);
        let text = if quote {
            text.font_family(prose).italic().text_size(px(15.))
        } else {
            text.text_size(px(13.5))
        };
        div()
            .id(("book-row", ix))
            .relative()
            .mx(px(8.))
            .h(px(44.))
            .px(px(12.))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(12.))
            .rounded(px(7.))
            .cursor_pointer()
            .hover(|s| s.bg(c(colors::HOVER)))
            .when_sel(on)
            .children(on.then(|| div().absolute().left_0().top(px(14.)).w(px(3.)).h(px(16.)).rounded(px(2.)).bg(c(0x7B79FF))))
            .child(shell::icon(kind_icon(e.kind), 15., if on { 0xA6A6B0 } else { colors::TEXT_MUTED }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_row()
                    .items_baseline()
                    .gap(px(6.))
                    .overflow_hidden()
                    .child(text)
                    .children(e.author.clone().filter(|_| quote).map(|a| {
                        div().flex_none().text_size(px(12.5)).text_color(c(colors::TEXT_MUTED)).child(format!("— {a}"))
                    })),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(px(12.))
                    .text_color(c(if on { colors::TEXT_STATUS } else { colors::TEXT_MUTED }))
                    .child(relative_date(e.created_at, now)),
            )
            .on_click(cx.listener(move |b, _, _, cx| b.select(id, cx)))
    }
}

fn section_label(text: &'static str) -> gpui_kit::Div {
    div().text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(c(colors::TEXT_STATUS)).child(text)
}

impl Render for BookScreen {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs = BookView::ALL.into_iter().map(|v| {
            let on = v == self.view;
            div()
                .id(v.label())
                .h(px(26.))
                .px(px(10.))
                .flex()
                .items_center()
                .rounded(px(6.))
                .text_size(px(12.5))
                .cursor_pointer()
                .text_color(c(if on { colors::TEXT_STRONG } else { colors::TEXT_NAV }))
                .hover(|s| s.bg(c(colors::HOVER)))
                .when_sel(on)
                .child(v.short())
                .on_click(cx.listener(move |b, _, _, cx| b.set_view(v, cx)))
        });
        let tabs: Vec<_> = tabs.collect();
        let now = Timestamp::now();
        let mut list: Vec<gpui_kit::AnyElement> = Vec::new();
        let mut group = "";
        for (ix, e) in self.entries.iter().enumerate() {
            let g = date_group(e.created_at, now);
            if g != group {
                group = g;
                list.push(
                    div()
                        .px(px(20.))
                        .pt(px(18.))
                        .pb(px(6.))
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(c(colors::TEXT_MUTED))
                        .child(g)
                        .into_any_element(),
                );
            }
            list.push(self.render_row(ix, e, now, cx).into_any_element());
        }
        if self.entries.is_empty() {
            list.push(div().p(px(20.)).child(shell::muted("No notes here yet.")).into_any_element());
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(shell::page_header(
                format!("Common Book  ›  {}", self.view.label()),
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .child(shell::muted(format!("{} notes", self.total)))
                    .child(div().w(px(300.)).child(Input::new(&self.filter).small().prefix(shell::icon(IconName::Search, 14., colors::TEXT_MUTED)))),
            ))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_row()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .h_full()
                            .flex()
                            .flex_col()
                            .child(div().px(px(16.)).py(px(8.)).flex().flex_row().gap(px(2.)).children(tabs))
                            .child(div().id("book-list").flex_1().overflow_y_scroll().pb(px(16.)).children(list)),
                    )
                    .child(
                        div()
                            .id("book-detail")
                            .w(px(360.))
                            .flex_none()
                            .h_full()
                            .overflow_y_scroll()
                            .bg(c(colors::RIGHT_PANEL))
                            .border_l_1()
                            .border_color(c(colors::BORDER))
                            .child(self.render_detail(cx)),
                    ),
            )
    }
}

trait SelExt: Sized {
    fn when_sel(self, on: bool) -> Self;
}
impl SelExt for gpui_kit::Stateful<gpui_kit::Div> {
    fn when_sel(self, on: bool) -> Self {
        if on { self.bg(c(0x1D1D31)) } else { self }
    }
}
