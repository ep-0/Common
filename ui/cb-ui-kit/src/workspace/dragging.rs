//! Tabs, and essays of the sidebar, on their way to a side (docs/design/side-by-side.md).

use gpui_kit::{AnyElement, MouseMoveEvent, Pixels, Point, anchored, relative};

use super::moving::DraggedEssay;
use super::sides::GAP;
use super::*;

/// Let go as near as this to where it was taken, it was a click with an unsteady hand.
const UNSTEADY: f32 = 8.;

/// A tab on its way. Its place may change meanwhile, so it is known by its page.
pub(super) struct DraggedTab(pub(super) EntityId);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum What {
    Tab(EntityId),
    Essay(DocId),
}

pub(super) struct Drag {
    what: What,
    over: Option<DropTarget>,
}

/// Where what is dragged would go if it was let go now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DropTarget {
    /// To this side.
    Page { right: bool },
    /// Among the tabs of this side, before one of them or at the end.
    Strip { right: bool, before: Option<EntityId> },
}

/// What hangs on the pointer.
pub(super) struct Chip {
    icon: IconName,
    title: SharedString,
    /// Where in the tab or the row it was taken hold of: gpui draws a view as if it was held there.
    grip: Point<Pixels>,
}

impl Chip {
    pub(super) fn new(icon: IconName, title: SharedString, grip: Point<Pixels>) -> Self {
        Chip { icon, title, grip }
    }
}

impl Render for Chip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Near the edge of the window it stays whole.
        let chip = anchored().snap_to_window_with_margin(gpui_kit::px(6.));
        div().pl(self.grip.x + px(10.)).pt(self.grip.y + px(12.)).flex().child(chip.child(
            div()
                .flex_none()
                .h(px(28.))
                .px(px(10.))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .rounded(px(7.))
                .border_1()
                .border_color(c(colors::BORDER_STRONG))
                .bg(c(colors::POPOVER))
                // It is drawn outside the workspace, which has the font otherwise.
                .font_family(crate::families(cx).ui)
                .text_size(px(12.5))
                .text_color(c(colors::TEXT))
                .child(shell::icon(self.icon.clone(), 14., colors::TEXT_STATUS).flex_none())
                .child(div().flex_none().max_w(px(220.)).truncate().child(self.title.clone())),
        ))
    }
}

impl Workspace {
    /// Where the dragged tab or essay would go now.
    pub fn drop_target(&self) -> Option<DropTarget> {
        self.sides.drag.as_ref().and_then(|d| d.over)
    }

    pub(super) fn take_hold(&mut self, what: What, window: &Window, cx: &mut Context<Self>) {
        self.sides.drag = Some(Drag { what, over: self.target_at(what, window.mouse_position()) });
        cx.notify();
    }

    pub(super) fn dragged_to(&mut self, e: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if e.pressed_button != Some(MouseButton::Left) {
            // It was let go where the window did not hear of it.
            cx.stop_active_drag(window);
            return;
        }
        let Some(what) = self.sides.drag.as_ref().map(|d| d.what) else { return };
        let over = self.target_at(what, e.position);
        if over == self.drop_target() {
            return;
        }
        if let Some(DropTarget::Strip { right, .. }) = over {
            // Tabs that are cut off come into sight one after the other.
            self.show_tab_at(right, e.position.x);
        }
        if let Some(drag) = &mut self.sides.drag {
            drag.over = over;
        }
        cx.notify();
    }

    /// What is dragged was let go over a page or the tabs.
    pub(super) fn let_go(&mut self, what: What, window: &mut Window, cx: &mut Context<Self>) {
        let at = window.mouse_position();
        let target = self.target_at(what, at);
        let unsteady = self.let_go_at_once(window);
        cx.notify();
        match (what, target) {
            (What::Tab(view), Some(DropTarget::Page { right })) => self.show_on_side(view, right, window, cx),
            (What::Tab(view), Some(DropTarget::Strip { right, before })) => {
                self.place_tab(view, right, before, window, cx);
            }
            (What::Tab(view), None) if unsteady => {
                if let Some(ix) = self.index_of(view) {
                    self.activate(ix, window, cx);
                }
            }
            (What::Essay(doc), Some(DropTarget::Page { right })) => self.open_essay_on(doc, right, window, cx),
            _ => {}
        }
    }

    /// Whether what is let go now has hardly been moved. It is not dragged any more.
    pub(super) fn let_go_at_once(&mut self, window: &Window) -> bool {
        self.sides.drag = None;
        (window.mouse_position() - self.sides.pressed_at).magnitude() < f64::from(UNSTEADY * crate::theme::scale())
    }

    fn open_essay_on(&mut self, doc: DocId, right: bool, window: &mut Window, cx: &mut Context<Self>) {
        let screen = Screen::Essay { doc: Some(doc) };
        match self.tabs.iter().position(|t| t.screen.same_tab(&screen)) {
            Some(ix) if self.beside.is_some() && self.tabs[ix].right == right => self.activate(ix, window, cx),
            Some(ix) => self.show_on_side(self.tabs[ix].id(), right, window, cx),
            None => self.open_on(screen, right, window, cx),
        }
    }

    /// Where `what` would go from `at`; `None` where nothing would come of it.
    fn target_at(&self, what: What, at: Point<Pixels>) -> Option<DropTarget> {
        let two = self.beside.is_some();
        let ix = match what {
            What::Tab(view) => Some(self.index_of(view)?),
            What::Essay(doc) => self.tabs.iter().position(|t| t.screen == Screen::Essay { doc: Some(doc) }),
        };
        if let What::Tab(view) = what {
            let over = |right: &bool| self.sides.strips[usize::from(*right)].bounds.get().contains(&at);
            if let Some(right) = [false, true].into_iter().take(if two { 2 } else { 1 }).find(over) {
                return self.place_among(view, right, at.x);
            }
        }
        let pages = self.sides.pages.get();
        if !pages.contains(&at) {
            return None;
        }
        let middle = match self.sides.shown {
            Some((left, _)) => pages.left() + px(left + GAP / 2.),
            None => pages.center().x,
        };
        let right = at.x >= middle;
        let goes = match ix {
            None => true,
            // It is there already, but another page may be in front of it.
            Some(ix) if two && self.tabs[ix].right == right => {
                matches!(what, What::Essay(_)) && self.in_front(right) != Some(self.tabs[ix].id())
            }
            Some(_) => self.tabs.len() > 1,
        };
        goes.then_some(DropTarget::Page { right: right && !self.tabs.is_empty() })
    }

    /// The place among the tabs of a side nearest to `x`, unless `view` is there.
    fn place_among(&self, view: EntityId, right: bool, x: Pixels) -> Option<DropTarget> {
        let side: Vec<EntityId> = self.tabs.iter().filter(|t| t.right == right).map(Tab::id).collect();
        let to = (0..side.len()).find(|at| self.tab_bounds(right, *at).is_some_and(|b| x < b.center().x));
        let to = to.unwrap_or(side.len());
        let is_there = side.iter().position(|v| *v == view).is_some_and(|at| to == at || to == at + 1);
        (!is_there).then(|| DropTarget::Strip { right, before: side.get(to).copied() })
    }

    /// Where the tab at `at` on a side was drawn.
    fn tab_bounds(&self, right: bool, at: usize) -> Option<gpui_kit::Bounds<Pixels>> {
        let scroll = &self.sides.strips[usize::from(right)].scroll;
        scroll.bounds_for_item(at).map(|b| b + scroll.offset())
    }

    fn show_tab_at(&self, right: bool, x: Pixels) {
        let count = self.tabs.iter().filter(|t| t.right == right).count();
        let under = |at: &usize| self.tab_bounds(right, *at).is_some_and(|b| b.left() <= x && x < b.right());
        if let Some(at) = (0..count).find(under) {
            self.sides.strips[usize::from(right)].scroll.scroll_to_item(at);
        }
    }

    /// The line between two tabs where the dragged one would go.
    pub(super) fn render_drop_line(&self) -> Option<AnyElement> {
        let Some(DropTarget::Strip { right, before }) = self.drop_target() else { return None };
        let strip = &self.sides.strips[usize::from(right)];
        let side: Vec<EntityId> = self.tabs.iter().filter(|t| t.right == right).map(Tab::id).collect();
        let before = before.and_then(|view| side.iter().position(|v| *v == view));
        // In the middle of the 2 px between two tabs, whatever part of them is in sight.
        let x = match before {
            Some(at) => self.tab_bounds(right, at)?.left() - px(2.),
            None => self.tab_bounds(right, side.len().checked_sub(1)?)?.right(),
        };
        let (seen, group) = (strip.scroll.bounds(), strip.bounds.get());
        let x = x.clamp(seen.left().max(group.left()), seen.right().max(group.left()));
        let line = div()
            .debug_selector(|| "drop-line".into())
            .absolute()
            .left(x - self.sides.strips[0].bounds.get().left())
            .top(px(6.))
            .w(px(2.))
            .h(px(28.))
            .rounded(px(1.))
            .bg(c(colors::SELECTED_BAR));
        Some(line.into_any_element())
    }

    /// What lies over the pages while something is dragged: it takes what is dropped, and the place is tinted.
    pub(super) fn render_drop_layer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.sides.drag.as_ref()?;
        let tint = match self.drop_target() {
            Some(DropTarget::Page { right }) => {
                let at = div().absolute().top_0().h_full();
                let at = match self.sides.shown {
                    _ if self.tabs.is_empty() => at.left_0().w_full(),
                    Some((left, width)) if right => at.left(px(left + GAP)).w(px(width)),
                    Some((left, _)) => at.left_0().w(px(left)),
                    None => at.left(relative(if right { 0.5 } else { 0. })).w(relative(0.5)),
                };
                Some(at.p(px(4.)).debug_selector(|| "drop-tint".into()).child(
                    div()
                        .size_full()
                        .rounded(px(10.))
                        .border_2()
                        .border_color(c(colors::SELECTED_BAR))
                        .bg(c(colors::SELECTED).opacity(0.5)),
                ))
            }
            _ => None,
        };
        let layer = div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .on_drop(cx.listener(|ws, tab: &DraggedTab, window, cx| ws.let_go(What::Tab(tab.0), window, cx)))
            .on_drop(cx.listener(|ws, essay: &DraggedEssay, window, cx| ws.let_go(What::Essay(essay.doc), window, cx)))
            .children(tint);
        Some(layer.into_any_element())
    }
}
