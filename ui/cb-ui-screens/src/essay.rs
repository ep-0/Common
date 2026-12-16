//! Write (essay) screen, studio-ui.md §4.1: breadcrumb header, formatting toolbar, prose column and
//! the inspector (Related | Sources | Discuss). Autosaves 1.5 s after the last edit.
//!
//! TODO(prototype): recovery prompt, external-change check, rename, export/print, find bar,
//! spell checking, citation hovers, focus mode, word-count goal, hide inspector, section-aware
//! "Related to {heading}", dialogues about this essay only (G7), prewarm/attention.

use std::path::PathBuf;
use std::time::Duration;

use cb_types::{
    Challenge, CiteStyle, DialogueId, DialogueMode, DialogueQuery, DialogueSummary, DocId, DocMeta, EntryKind,
    InsertFormat, InsertTarget, RankedResource, SaveReason, Seed, StartDialogue, Suggestion,
};
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors};
use cb_ui_kit::{Screen, ScreenView};
use cb_ui_richtext::{RichTextEvent, RichTextView, formatting_toolbar};
use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    AnyView, App, AppContext as _, Context, Entity, FontWeight, Global,  InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription,
    Task, WeakEntity, Window, div, px,
};

use crate::insert::InsertPicker;
use crate::{InsertFromBook, SaveEssay, kind_icon, set_status, thousands, with_workspace};

pub const CONTEXT: &str = "Essay";

/// The most recently focused/edited essay: target of "Insert in essay" from the Common Book.
struct LastEssay(WeakEntity<EssayScreen>);
impl Global for LastEssay {}

/// The essay "Insert in essay" goes to, if one is open.
pub fn last_essay(cx: &App) -> Option<Entity<EssayScreen>> {
    cx.try_global::<LastEssay>().and_then(|l| l.0.upgrade())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    Related,
    Sources,
    Discuss,
}

pub struct EssayScreen {
    pub editor: Entity<RichTextView>,
    pub doc: Option<DocMeta>,
    read_only: Option<String>,
    dirty: bool,
    error: Option<String>,
    pub pane: Pane,
    pub suggestions: Vec<Suggestion>,
    pub sources: Vec<RankedResource>,
    sources_busy: bool,
    discuss: Entity<InputState>,
    dialogues: Vec<DialogueSummary>,
    autosave: Option<Task<()>>,
    suggest: Option<Task<()>>,
    _sources: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

impl EssayScreen {
    pub fn new(doc: Option<DocId>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let prose = cb_ui_kit::families(cx).prose;
        let editor = cx.new(|cx| {
            let mut v = RichTextView::new("", window, cx);
            v.use_studio_style(prose);
            v
        });
        let sub = cx.subscribe_in(&editor, window, |this, _, ev: &RichTextEvent, window, cx| {
            if let RichTextEvent::Changed { composing: false } = ev {
                this.changed(window, cx);
            }
        });
        let discuss = cx.new(|cx| InputState::new(window, cx).placeholder("Ask about this section…"));
        let sub2 = cx.subscribe_in(&discuss, window, |this, _, ev: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { .. } = ev {
                this.discuss_section(window, cx);
            }
        });
        let me = cx.entity().downgrade();
        cx.set_global(LastEssay(me));
        let core = cb_ui_kit::core(cx);
        cx.spawn_in(window, async move |this, cx| {
            let opened = match doc {
                Some(id) => {
                    // TODO(prototype): open by id once the core has it (open_doc takes a path).
                    let path = core
                        .recent_docs(500)
                        .await
                        .ok()
                        .and_then(|r| r.into_iter().find(|d| d.meta.id == id))
                        .map(|d| d.meta.path)
                        .unwrap_or_else(PathBuf::new);
                    core.open_doc(path).await
                }
                None => core.new_doc(None, "Untitled".into()).await,
            };
            this.update_in(cx, |s, window, cx| match opened {
                Ok(o) => {
                    s.editor.update(cx, |v, cx| {
                        v.load_markdown(&o.text, window, cx);
                        v.read_only = o.read_only.is_some();
                    });
                    s.read_only = o.read_only;
                    // TODO(prototype): offer o.recovery (restore / discard).
                    s.set_doc(o.meta, window, cx);
                    s.refresh_suggestions(cx);
                }
                Err(e) => {
                    s.error = Some(e.to_string());
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        EssayScreen {
            editor,
            doc: None,
            read_only: None,
            dirty: false,
            error: None,
            pane: Pane::Related,
            suggestions: Vec::new(),
            sources: Vec::new(),
            sources_busy: false,
            discuss,
            dialogues: Vec::new(),
            autosave: None,
            suggest: None,
            _sources: None,
            _subs: vec![sub, sub2],
        }
    }

    fn set_doc(&mut self, meta: DocMeta, window: &mut Window, cx: &mut Context<Self>) {
        let view: AnyView = cx.entity().into();
        let (id, title) = (meta.id, meta.title.clone());
        self.doc = Some(meta);
        with_workspace(window, cx, move |ws, _, cx| {
            ws.set_title_for(&view, title, cx);
            ws.set_screen_for(&view, Screen::Essay { doc: Some(id) }, cx);
        });
        cx.notify();
    }

    fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dirty = true;
        let me = cx.entity().downgrade();
        cx.set_global(LastEssay(me));
        self.autosave = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(1500)).await;
            this.update_in(cx, |s, window, cx| s.save(SaveReason::Autosave, window, cx)).ok();
        }));
        self.suggest = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(1200)).await;
            this.update_in(cx, |s, _, cx| s.refresh_suggestions(cx)).ok();
        }));
        let words = self.editor.read(cx).word_count();
        set_status(window, cx, format!("Editing · {} words", thousands(words)));
        cx.notify();
    }

    pub fn save(&mut self, reason: SaveReason, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.doc.as_ref().map(|d| d.id) else { return };
        if self.read_only.is_some() {
            return;
        }
        let text = self.editor.read(cx).save_markdown();
        let words = self.editor.read(cx).word_count();
        let pending = cb_ui_kit::core(cx).save_doc(doc, text, reason);
        cx.spawn_in(window, async move |this, cx| {
            let r = pending.await;
            this.update_in(cx, |s, window, cx| match r {
                Ok(saved) => {
                    s.dirty = false;
                    s.error = None;
                    set_status(window, cx, format!("Saved · {} words", thousands(words)));
                    s.set_doc(saved.meta, window, cx);
                }
                Err(e) => {
                    set_status(window, cx, format!("Not saved: {}", e.title));
                    s.error = Some(e.to_string());
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// The paragraph the caret rests in, else the whole text (trimmed to a passage).
    fn passage(&self, cx: &App) -> String {
        let (_, para) = self.editor.read(cx).editor.caret_paragraph();
        if para.split_whitespace().count() >= 3 {
            return para;
        }
        let all = self.editor.read(cx).save_markdown();
        all.chars().take(1200).collect()
    }

    fn refresh_suggestions(&mut self, cx: &mut Context<Self>) {
        let passage = self.passage(cx);
        if passage.split_whitespace().count() < 3 {
            return;
        }
        let doc = self.doc.as_ref().map(|d| d.id);
        let pending = cb_ui_kit::core(cx).suggest_for_passage(doc, passage);
        self.suggest = Some(cx.spawn(async move |this, cx| {
            if let Ok(s) = pending.await {
                this.update(cx, |e, cx| {
                    e.suggestions = s;
                    cx.notify();
                })
                .ok();
            }
        }));
    }

    fn find_sources(&mut self, cx: &mut Context<Self>) {
        let passage = self.passage(cx);
        if passage.split_whitespace().count() < 3 {
            return;
        }
        self.sources_busy = true;
        let stream = cb_ui_kit::core(cx).find_sources_for_text(passage);
        self._sources = Some(cx.spawn(async move |this, cx| {
            while let Some(list) = stream.next().await {
                if this
                    .update(cx, |e, cx| {
                        e.sources = list;
                        cx.notify();
                    })
                    .is_err()
                {
                    return;
                }
            }
            this.update(cx, |e, cx| {
                e.sources_busy = false;
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn load_dialogues(&mut self, cx: &mut Context<Self>) {
        let q = DialogueQuery { text: None, include_archived: false, offset: 0, limit: 3 };
        let pending = cb_ui_kit::core(cx).list_dialogues(q);
        cx.spawn(async move |this, cx| {
            if let Ok(page) = pending.await {
                this.update(cx, |e, cx| {
                    e.dialogues = page.items;
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }

    pub fn set_pane(&mut self, pane: Pane, cx: &mut Context<Self>) {
        self.pane = pane;
        match pane {
            Pane::Related => self.refresh_suggestions(cx),
            Pane::Sources => self.find_sources(cx),
            Pane::Discuss => self.load_dialogues(cx),
        }
        cx.notify();
    }

    fn discuss_section(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let question = self.discuss.read(cx).value().trim().to_string();
        let passage = self.passage(cx);
        let seed = match self.doc.as_ref() {
            Some(d) => Seed::Selection { doc: d.id, text: passage, start: 0 },
            None => Seed::Text(passage),
        };
        self.discuss.update(cx, |i, cx| i.set_value("", window, cx));
        start_and_open(seed, (!question.is_empty()).then_some(question), window, cx);
    }

    pub fn open_insert_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.editor.clone();
        let doc = self.doc.as_ref().map(|d| d.id);
        let picker = cx.new(|cx| InsertPicker::new(editor, doc, window, cx));
        let focus = picker.read(cx).focus(cx);
        with_workspace(window, cx, move |ws, window, cx| {
            ws.show_overlay(ScreenView { view: picker.into(), focus: Some(focus) }, window, cx)
        });
    }

    /// Inserts a note at this essay's caret in the default format for its kind.
    pub fn insert_note(&mut self, id: cb_types::EntryId, kind: EntryKind, window: &mut Window, cx: &mut Context<Self>) {
        crate::insert::insert_entry(
            self.editor.clone(),
            self.doc.as_ref().map(|d| d.id),
            InsertTarget::Entry(id),
            default_format(kind),
            CiteStyle::Pandoc,
            window,
            cx,
        );
    }

    pub fn title(&self) -> SharedString {
        self.doc.as_ref().map(|d| d.title.clone()).unwrap_or_else(|| "Untitled".into()).into()
    }

    fn render_related(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let prose = cb_ui_kit::families(cx).prose;
        if self.suggestions.is_empty() {
            return shell::muted("Related notes appear here as you write.").into_any_element();
        }
        let items = self.suggestions.iter().take(4).enumerate().map(|(ix, s)| {
            let (id, kind) = (s.entry.id, s.entry.kind);
            let quote = matches!(kind, EntryKind::Quote | EntryKind::Excerpt);
            let group: SharedString = format!("related-{ix}").into();
            let text = div()
                .flex_1()
                .min_w_0()
                .line_clamp(4)
                .text_color(c(0xDCDCE1))
                .child(s.entry.display_text.clone());
            let text = if quote {
                text.font_family(prose.clone()).italic().text_size(px(15.)).line_height(px(22.))
            } else {
                text.text_size(px(13.)).line_height(px(19.))
            };
            div()
                .id(("related", ix))
                .group(group.clone())
                .p(px(8.))
                .rounded(px(7.))
                .hover(|s| s.bg(c(colors::HOVER)))
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(8.))
                        .child(shell::icon(kind_icon(kind), 14., colors::TEXT_MUTED))
                        .child(text),
                )
                .children(s.entry.author.clone().filter(|_| quote).map(|a| shell::muted(format!("— {a}")).pl(px(22.))))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(4.))
                        .pl(px(22.))
                        .invisible()
                        .group_hover(group, |s| s.visible())
                        .child(
                            Button::new(("rel-insert", ix))
                                .icon(IconName::CornerDownLeft)
                                .label("Insert")
                                .xsmall()
                                .ghost()
                                .on_click(cx.listener(move |e, _, window, cx| e.insert_note(id, kind, window, cx))),
                        )
                        .child(
                            Button::new(("rel-discuss", ix))
                                .icon(IconName::MessageCircle)
                                .label("Discuss")
                                .xsmall()
                                .ghost()
                                .on_click(cx.listener(move |_, _, window, cx| {
                                    start_and_open(Seed::Entry(id), None, window, cx)
                                })),
                        ),
                )
        });
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(div().pb(px(6.)).text_size(px(12.)).text_color(c(colors::TEXT_MUTED)).child("Related to this passage"))
            .children(items)
            .child(
                div()
                    .id("more-in-book")
                    .pt(px(8.))
                    .text_size(px(12.5))
                    .text_color(c(colors::ACCENT))
                    .cursor_pointer()
                    .child("More in Common Book →")
                    .on_click(|_, window, cx| with_workspace(window, cx, |ws, window, cx| ws.open(Screen::Book, window, cx))),
            )
            .into_any_element()
    }

    fn render_sources(&self) -> gpui_kit::AnyElement {
        if self.sources.is_empty() {
            let msg = if self.sources_busy { "Finding sources for this passage…" } else { "No sources found for this passage yet." };
            return shell::muted(msg).into_any_element();
        }
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .children(self.sources.iter().take(4).map(|r| source_row(r)))
            .children(self.sources_busy.then(|| shell::muted("Finding more…")))
            .into_any_element()
    }

    fn render_discuss(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let rows = self.dialogues.iter().enumerate().map(|(ix, d)| {
            let id: DialogueId = d.id;
            div()
                .id(("essay-dlg", ix))
                .p(px(8.))
                .rounded(px(7.))
                .cursor_pointer()
                .hover(|s| s.bg(c(colors::HOVER)))
                .flex()
                .flex_row()
                .gap(px(8.))
                .child(shell::icon(IconName::MessageCircle, 14., colors::TEXT_MUTED))
                .child(div().flex_1().min_w_0().truncate().text_size(px(13.)).child(d.title.clone()))
                .on_click(move |_, window, cx| {
                    with_workspace(window, cx, move |ws, window, cx| ws.open(Screen::Dialogue { id: Some(id) }, window, cx))
                })
        });
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(Input::new(&self.discuss))
            .child(
                Button::new("discuss-start")
                    .icon(IconName::MessageCircle)
                    .label("Discuss this passage")
                    .small()
                    .ghost()
                    .on_click(cx.listener(|e, _, window, cx| e.discuss_section(window, cx))),
            )
            .children((!self.dialogues.is_empty()).then(|| shell::section_title("RECENT DIALOGUES")))
            .children(rows)
            .into_any_element()
    }
}

/// One source: title + byline ("Sirois & Pychyl · 2013 · Article").
pub(crate) fn source_row(r: &RankedResource) -> gpui_kit::Div {
    let res = &r.resource;
    let mut by = Vec::new();
    if !res.authors.is_empty() {
        by.push(res.authors.iter().take(2).cloned().collect::<Vec<_>>().join(" & "));
    }
    if let Some(y) = res.year {
        by.push(y.to_string());
    }
    by.push(format!("{:?}", res.kind));
    div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(div().text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(c(colors::TEXT)).line_clamp(2).child(res.title.clone()))
        .child(shell::muted(by.join(" · ")))
}

pub(crate) fn default_format(kind: EntryKind) -> InsertFormat {
    if matches!(kind, EntryKind::Quote | EntryKind::Excerpt) {
        InsertFormat::BlockQuote
    } else {
        InsertFormat::OwnWords { force_original: false }
    }
}

/// Starts a dialogue in the recommended mode and opens it as a tab.
/// TODO(prototype): recommended mode (G13); always Open for now.
pub(crate) fn start_and_open(seed: Seed, first_message: Option<String>, window: &mut Window, cx: &mut App) {
    let pending = cb_ui_kit::core(cx).start_dialogue(StartDialogue {
        mode: DialogueMode::Open,
        seed,
        title: None,
        first_message,
        challenge: Challenge::Gentle,
        use_book: true,
        think_deeper: false,
    });
    window
        .spawn(cx, async move |cx| {
            let r = pending.await;
            cx.update(|window, cx| match r {
                Ok(d) => with_workspace(window, cx, move |ws, window, cx| {
                    ws.open(Screen::Dialogue { id: Some(d.id) }, window, cx)
                }),
                Err(e) => set_status(window, cx, format!("Couldn't start a dialogue: {}", e.title)),
            })
            .ok();
        })
        .detach();
}

impl Render for EssayScreen {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let header_actions = div()
            .flex()
            .flex_row()
            .gap(px(4.))
            .child(
                Button::new("essay-insert")
                    .icon(IconName::CornerDownLeft)
                    .label("Insert")
                    .tooltip("Insert from Common Book (Ctrl+;)")
                    .small()
                    .ghost()
                    .on_click(cx.listener(|s, _, window, cx| s.open_insert_picker(window, cx))),
            )
            .child(Button::new("essay-history").label("Version history").small().ghost().on_click(cx.listener(
                move |s, _, window, cx| {
                    if let Some(d) = s.doc.clone() {
                        s.save(SaveReason::Explicit, window, cx);
                        with_workspace(window, cx, move |ws, window, cx| {
                            ws.open(Screen::History { doc: d.id, title: d.title }, window, cx)
                        });
                    }
                },
            )))
            .child(
                Button::new("essay-save")
                    .label(if self.dirty { "Save" } else { "Saved" })
                    .small()
                    .ghost()
                    .on_click(cx.listener(|s, _, window, cx| s.save(SaveReason::Explicit, window, cx))),
            );
        let banner = self.read_only.clone().or_else(|| self.error.clone()).map(|msg| {
            div().px(px(20.)).py(px(6.)).text_size(px(12.)).text_color(c(colors::WARN)).child(msg)
        });
        let segs = [(Pane::Related, "Related"), (Pane::Sources, "Sources"), (Pane::Discuss, "Discuss")].map(|(p, label)| {
            let on = p == self.pane;
            div()
                .id(label)
                .flex_1()
                .h(px(24.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(5.))
                .text_size(px(12.5))
                .cursor_pointer()
                .text_color(c(if on { colors::TEXT } else { colors::TEXT_STATUS }))
                .when_on(on)
                .child(label)
                .on_click(cx.listener(move |e, _, _, cx| e.set_pane(p, cx)))
        });
        let pane = match self.pane {
            Pane::Related => self.render_related(cx),
            Pane::Sources => self.render_sources(),
            Pane::Discuss => self.render_discuss(cx),
        };
        div()
            .id("essay")
            .key_context(CONTEXT)
            .size_full()
            .flex()
            .flex_col()
            .on_action(cx.listener(|s, _: &SaveEssay, window, cx| s.save(SaveReason::Explicit, window, cx)))
            .on_action(cx.listener(|s, _: &InsertFromBook, window, cx| s.open_insert_picker(window, cx)))
            .child(shell::page_header(format!("Essays  ›  {}", self.title()), header_actions))
            .child(formatting_toolbar(&self.editor, cx))
            .children(banner)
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
                            .h_full()
                            .pt(px(40.))
                            .px(px(48.))
                            .flex()
                            .justify_center()
                            .child(div().w_full().max_w(px(700.)).h_full().child(self.editor.clone())),
                    )
                    .child(
                        div()
                            .id("inspector")
                            .w(px(320.))
                            .flex_none()
                            .h_full()
                            .overflow_y_scroll()
                            .bg(c(colors::RIGHT_PANEL))
                            .border_l_1()
                            .border_color(c(colors::BORDER))
                            .p(px(14.))
                            .flex()
                            .flex_col()
                            .gap(px(14.))
                            .child(
                                div()
                                    .p(px(2.))
                                    .flex()
                                    .flex_row()
                                    .rounded(px(7.))
                                    .bg(c(colors::POPOVER))
                                    .border_1()
                                    .border_color(c(0x222329))
                                    .children(segs),
                            )
                            .child(pane),
                    ),
            )
    }
}

trait OnExt: Sized {
    fn when_on(self, on: bool) -> Self;
}
impl OnExt for gpui_kit::Stateful<gpui_kit::Div> {
    fn when_on(self, on: bool) -> Self {
        if on { self.bg(c(0x2A2B31)).font_weight(FontWeight::MEDIUM) } else { self }
    }
}

impl gpui_kit::Focusable for EssayScreen {
    fn focus_handle(&self, cx: &App) -> gpui_kit::FocusHandle {
        self.editor.focus_handle(cx)
    }
}
