//! The same essay on the other side, to be read while it is written: section 1 beside section 5. It shows the text of the
//! page where the essay is written and follows every change as it is typed, with a scroll position of its own. Nothing
//! can be typed in it, so there are never two copies that could both be saved. A click in it selects there only: the
//! caret of the page where one writes stays where it was. It closes like any tab, and goes when the essay's own page is
//! closed. After a restart it is not opened again.

use cb_richtext::{Position, Selection};
use cb_types::DocId;
use cb_ui_kit::theme::{c, colors, px};
use cb_ui_kit::{ScreenView, Workspace, shell};
use cb_ui_richtext::{RichTextEvent, RichTextView};
use gpui_kit::{
    AnyView, App, AppContext as _, Context, Entity, Focusable as _, Global, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, WeakEntity, Window, div,
};

use super::EssayScreen;
use super::times::{self, Times};
use crate::{NARROW, essay_look, with_workspace};

/// The essay to be shown beside, handed to the screen factory: that cannot ask the workspace while it opens a page.
struct Lent(WeakEntity<EssayScreen>);
impl Global for Lent {}

pub struct SecondView {
    /// What is shown, which cannot be changed.
    pub editor: Entity<RichTextView>,
    /// The essay's own page, if it is still open.
    pub essay: Option<WeakEntity<EssayScreen>>,
    title: SharedString,
    _subs: Vec<Subscription>,
}

/// Makes the view for the screen factory.
pub(crate) fn build(doc: DocId, window: &mut Window, cx: &mut App) -> ScreenView {
    let essay = cx.try_global::<Lent>().and_then(|l| l.0.upgrade());
    let essay = essay.filter(|e| e.read(cx).doc.as_ref().is_some_and(|d| d.id == doc));
    let view = cx.new(|cx| SecondView::new(essay, window, cx));
    let (focus, title) = {
        let v = view.read(cx);
        (v.editor.focus_handle(cx), v.title.clone())
    };
    let any: AnyView = view.into();
    let named = any.clone();
    with_workspace(window, cx, move |ws, _, cx| ws.set_title_for(&named, title, cx));
    ScreenView { view: any, focus: Some(focus) }
}

impl SecondView {
    fn new(essay: Option<Entity<EssayScreen>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let prose = cb_ui_kit::families(cx).prose;
        let editor = cx.new(|cx| {
            let mut v = RichTextView::new("", window, cx);
            v.use_studio_style(prose);
            v.name = "The essay, to read".into();
            v.read_only = true;
            v
        });
        let mut subs = vec![essay_look::follow(&editor, cx)];
        let mut title = SharedString::from("Untitled");
        if let Some(essay) = &essay {
            let real = essay.read(cx).editor.clone();
            title = essay.read(cx).title();
            Self::copy(&real, &editor, cx);
            let ed = editor.clone();
            subs.push(cx.subscribe(&real, move |_, real, ev: &RichTextEvent, cx| {
                if let RichTextEvent::Changed { .. } | RichTextEvent::SelectionChanged = ev {
                    Self::copy(&real, &ed, cx);
                }
            }));
            // Renamed.
            subs.push(cx.observe(essay, |this: &mut Self, essay, cx| {
                let title = essay.read(cx).title();
                if title != this.title {
                    this.title = title.clone();
                    let me: AnyView = cx.entity().into();
                    if let Some(ws) = Workspace::global(cx) {
                        ws.update(cx, |ws, cx| ws.set_title_for(&me, title, cx));
                    }
                }
            }));
            // Its own page was closed: there is nothing more to follow.
            let handle = window.window_handle();
            subs.push(cx.observe_release(essay, move |_, _, cx| {
                let me = cx.entity_id();
                App::defer(cx, move |cx| {
                    handle
                        .update(cx, |_, window, cx| {
                            let Some(ws) = Workspace::global(cx) else { return };
                            ws.update(cx, |ws, cx| {
                                if let Some(ix) = ws.tabs.iter().position(|t| t.view.view.entity_id() == me) {
                                    ws.close_tab(ix, window, cx);
                                }
                            });
                        })
                        .ok();
                });
            }));
        }
        SecondView { editor, essay: essay.map(|e| e.downgrade()), title, _subs: subs }
    }

    /// Shows what the essay's own page has now. The paragraphs keep what they are known by, so this view stays where it
    /// was scrolled to; its footnotes and premises are numbered again.
    fn copy(real: &Entity<RichTextView>, shown: &Entity<RichTextView>, cx: &mut App) {
        let (doc, zoom) = {
            let r = real.read(cx);
            (r.editor.doc.clone(), r.zoom())
        };
        shown.update(cx, |v, cx| {
            v.show_document(doc, cx);
            let sel = v.editor.selection();
            let live = |p: Position| v.editor.doc.block(p.block).is_some();
            if live(sel.anchor) && live(sel.head) {
                v.editor.set_selection(sel);
            } else if let Some(first) = v.editor.doc.blocks.first().map(|b| b.id) {
                let at = Position { block: first, offset: 0 };
                v.editor.set_selection(Selection { anchor: at, head: at });
            }
            if v.zoom() != zoom {
                v.set_zoom(zoom, cx);
            }
            cx.notify();
        });
    }
}

impl Render for SecondView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let wide = crate::page_width(cx.entity_id(), window, cx);
        let narrow = wide < NARROW;
        let around = crate::around_text(wide);
        let mut times = Times::of(&self.editor, cx);
        let (width, free) = times::room(&self.editor, times.as_mut(), wide, around, cx);
        let above = if narrow { 16. } else { 40. };
        let top = px(above);
        let times = times.map(|t| t.lane(free, None, above, Vec::new(), cx));
        let name = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(10.))
            .child(div().min_w_0().truncate().text_color(c(colors::TEXT)).child(self.title.clone()))
            .child(shell::muted("To read"));
        let gone = self.essay.as_ref().is_none_or(|e| e.upgrade().is_none());
        let text = div()
            .relative()
            .on_scroll(cx.listener(|s, e, window, cx| s.editor.update(cx, |v, cx| v.wheel(e, window, cx))))
            .flex_1()
            .min_w_0()
            .h_full()
            .pt(top)
            .px(px(around))
            .flex()
            .justify_center()
            .child(div().w_full().max_w(px(width)).h_full().child(self.editor.clone()))
            // After the text: they look for its lines.
            .children(times);
        let text = cb_ui_kit::around("essay-beside-text", &self.editor.read(cx).scroll_handle(), text).free(top);
        div()
            .id("essay-beside")
            .size_full()
            .flex()
            .flex_col()
            .child(shell::page_header(name, div()))
            .children(gone.then(|| div().px(px(20.)).py(px(6.)).child(shell::muted("The essay is not open."))))
            .child(div().relative().flex_1().min_h_0().flex().flex_row().child(text))
    }
}

impl gpui_kit::Focusable for SecondView {
    fn focus_handle(&self, cx: &App) -> gpui_kit::FocusHandle {
        self.editor.focus_handle(cx)
    }
}

impl EssayScreen {
    /// A second view of this essay on the other side, to read while writing here. Without room for two pages it opens
    /// as a tab of its own, as a book does.
    pub fn show_beside(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.doc.as_ref().map(|d| d.id) else {
            return crate::set_status(window, cx, "Write something first.");
        };
        let me = cx.entity().downgrade();
        cx.set_global(Lent(me));
        let screen = cb_ui_kit::Screen::EssayBeside { doc };
        let (essay, text) = (cx.entity_id(), self.editor.read(cx).focus_handle(cx));
        with_workspace(window, cx, move |ws, window, cx| {
            ws.open_to_read(screen, window, cx);
            // Both are in sight: the writing goes on here, and the keyboard with it, for nothing can be typed there.
            if ws.beside == Some(essay)
                && ws.both_in_sight(window)
                && let Some(ix) = ws.tabs.iter().position(|t| t.id() == essay)
            {
                ws.activate(ix, window, cx);
                window.focus(&text, cx);
            }
        });
    }
}
