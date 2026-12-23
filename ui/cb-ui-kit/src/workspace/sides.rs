//! Two pages side by side (docs/design/side-by-side.md): which tab is on which side, which page is in use, how wide the
//! pages are. `dragging.rs` is how they are arranged with the mouse.

use std::cell::Cell;
use std::collections::HashMap;

use gpui_kit::base::ElementExt as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    AnyElement, Bounds, ClickEvent, Div, DragMoveEvent, Empty, KeyDownEvent, MouseDownEvent, MouseMoveEvent,
    Orientation, Pixels, Point, ScrollHandle, Stateful, canvas, fill, linear_color_stop, linear_gradient,
    point, relative, size,
};

use super::dragging::{Chip, Drag, DraggedTab, What};
use super::moving::DraggedEssay;
use super::*;
use crate::palette::PageCommand;

actions!(studio, [ShowOnRight, ShowOnLeft, OtherSide, OnePage]);

/// Between the two pages, in pixels at a text size of 1. The divider fills it.
pub(super) const GAP: f32 = 8.;
/// Neither page gets narrower than this.
const LEAST: f32 = 360.;
/// A book comes beside an essay by itself when there is this much for each.
const WIDE_ENOUGH: f32 = 520.;
/// How far an arrow key moves the divider.
const STEP: f32 = 24.;
/// What stays free of tabs to drag the window by.
const FREE: f32 = 48.;
/// The same and the buttons of the window.
const OTHERS: f32 = FREE + 138.;
/// With less than this for each tab, only those in front have their cross.
const CROWDED: f32 = 120.;
/// How wide the edge of a strip is behind which there are more tabs.
const FADE: f32 = 20.;
/// The window narrower than this hides the sidebar while there are two pages.
const NARROW_FOR_TWO: f32 = 1280.;
/// So long a page that is opened again at the start does not take the keyboard by itself.
const LOADING: Duration = Duration::from_secs(10);

pub(super) fn keymap() -> Vec<KeyBinding> {
    let c = Some(CONTEXT);
    vec![
        KeyBinding::new("ctrl-alt-right", ShowOnRight, c),
        KeyBinding::new("ctrl-alt-left", ShowOnLeft, c),
        KeyBinding::new("f6", OtherSide, c),
    ]
}

/// The tabs of one side in the title strip.
#[derive(Default)]
pub(super) struct Strip {
    pub(super) scroll: ScrollHandle,
    /// Where the tabs and the empty rest after them are.
    pub(super) bounds: Rc<Cell<Bounds<Pixels>>>,
    /// There is little room for each tab.
    crowded: bool,
    /// The front tab when it was last scrolled into sight, and what can push it out of sight again.
    seen: Option<(EntityId, usize, usize, usize, u32)>,
}

/// The divider is being dragged.
struct Resizing {
    /// The share of the left side before.
    was: f32,
    /// Where in the divider the pointer holds it.
    grip: Pixels,
}

struct DraggedDivider;

/// How the two sides are drawn. Which tab is on which is in the tabs.
pub(super) struct Sides {
    /// How much of the width the left side has.
    pub(super) share: f32,
    /// The widths of both pages in the last frame, if it had two.
    pub(super) shown: Option<(f32, f32)>,
    pub(super) strips: [Strip; 2],
    /// Where the page is, or the two with the divider.
    pub(super) pages: Rc<Cell<Bounds<Pixels>>>,
    /// Where the mouse was pressed last. A drag begins a little later, and further on if the mouse is quick.
    pub(super) pressed_at: Point<Pixels>,
    pub(super) drag: Option<Drag>,
    resizing: Option<Resizing>,
    /// Tell when the keyboard comes to a page.
    heard: HashMap<EntityId, Subscription>,
    /// The pages that are opened again at the start and were not used yet.
    loading: Vec<EntityId>,
    _loaded: Option<Task<()>>,
}

impl Default for Sides {
    fn default() -> Self {
        Sides {
            share: 0.5,
            shown: None,
            strips: Default::default(),
            pages: Default::default(),
            pressed_at: Point::default(),
            drag: None,
            resizing: None,
            heard: HashMap::new(),
            loading: Vec::new(),
            _loaded: None,
        }
    }
}

impl Tab {
    pub(super) fn new(screen: Screen, view: ScreenView, cx: &App) -> Self {
        let title = screen.default_title();
        Tab { screen, title, view, right: false, status: SharedString::default(), here: cx.focus_handle() }
    }

    /// What the page is known by. Its index in the list changes with the list.
    pub fn id(&self) -> EntityId {
        self.view.view.entity_id()
    }
}

/// Which tabs and pages there are.
impl Workspace {
    pub(super) fn index_of(&self, view: EntityId) -> Option<usize> {
        self.tabs.iter().position(|t| t.id() == view)
    }

    pub(super) fn page_in_use(&self) -> Option<EntityId> {
        self.active.and_then(|a| self.tabs.get(a)).map(Tab::id)
    }

    /// Whether the side in use is the right one.
    pub(super) fn right_in_use(&self) -> bool {
        self.active.and_then(|a| self.tabs.get(a)).is_some_and(|t| t.right)
    }

    /// The page in front on a side.
    pub(super) fn in_front(&self, right: bool) -> Option<EntityId> {
        if right == self.right_in_use() { self.page_in_use() } else { self.beside }
    }

    /// Puts the list of tabs in order after a change: the left ones first, none on the right without one on the left,
    /// and a page in front on the other side exactly when it has tabs. `in_use` is the page in use.
    pub(super) fn keep_sides(&mut self, in_use: Option<EntityId>) {
        if self.tabs.iter().all(|t| t.right) {
            self.tabs.iter_mut().for_each(|t| t.right = false);
        }
        self.tabs.sort_by_key(|t| t.right);
        self.active = in_use.and_then(|view| self.index_of(view));
        let other = !self.right_in_use();
        let is_there = |view: &EntityId| self.tabs.iter().any(|t| t.right == other && t.id() == *view);
        self.beside = self.beside.filter(is_there).or_else(|| self.used_last(other, 0));
    }

    /// The page of a side that was used last. Without one the nearest to the index `near`.
    fn used_last(&self, right: bool, near: usize) -> Option<EntityId> {
        let side = || self.tabs.iter().enumerate().filter(|(_, t)| t.right == right).map(|(ix, t)| (ix, t.id()));
        let used = self.mru.iter().copied().find(|view| side().any(|(_, v)| v == *view));
        used.or_else(|| side().find(|(ix, _)| *ix >= near).or_else(|| side().last()).map(|(_, view)| view))
    }

    /// Adds a tab at the end of the side in use and returns its index. It is not in front yet.
    pub(super) fn add_tab(&mut self, mut tab: Tab, window: &mut Window, cx: &mut Context<Self>) -> usize {
        let (view, in_use) = (tab.id(), self.page_in_use());
        tab.right = self.right_in_use();
        self.listen_to(&tab, window, cx);
        self.tabs.push(tab);
        self.keep_sides(in_use);
        self.index_of(view).unwrap_or_default()
    }

    pub(super) fn listen_to(&mut self, tab: &Tab, window: &mut Window, cx: &mut Context<Self>) {
        let view = tab.id();
        let heard = cx.on_focus_in(&tab.here, window, move |ws, window, cx| ws.keyboard_came_to(view, window, cx));
        self.sides.heard.insert(view, heard);
    }

    /// Takes a tab out of the list. When its page was in use, the one used last on its side takes its place, or without
    /// one the page of the other side.
    pub(super) fn take_tab(&mut self, ix: usize) -> Tab {
        let in_use = self.page_in_use();
        let gone = self.tabs.remove(ix);
        let view = gone.id();
        self.mru.retain(|v| *v != view);
        self.places.remove(&view);
        self.sides.heard.remove(&view);
        self.sides.loading.retain(|v| *v != view);
        let next = in_use.filter(|v| *v != view).or_else(|| self.used_last(gone.right, ix)).or(self.beside);
        self.keep_sides(next);
        gone
    }

    /// Makes the page `ix` the one in use. The keyboard stays where it is.
    pub(super) fn use_tab(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(ix) else { return };
        let (view, right, status) = (tab.id(), tab.right, tab.status.clone());
        if right != self.right_in_use() {
            self.beside = self.page_in_use();
        }
        self.active = Some(ix);
        self.status_left = status;
        self.mru.retain(|v| *v != view);
        self.mru.insert(0, view);
        self.sides.loading.retain(|v| *v != view);
        self.keep_focus_mode_for_writing(window, cx);
        cx.notify();
    }

    /// Whether the tab of `view` can be put on a side. A tab that is alone has nothing to be beside of.
    fn can_go(&self, view: EntityId, right: bool) -> bool {
        let is_elsewhere = |ix: usize| self.beside.is_none() || self.tabs[ix].right != right;
        !self.in_focus_mode() && self.tabs.len() > 1 && self.index_of(view).is_some_and(is_elsewhere)
    }

    /// Puts the tab of `view` at the end of a side, in front and with the keyboard. With one page the other tabs make
    /// up the other side, and a tab that is alone on its side changes places with them.
    pub fn show_on_side(&mut self, view: EntityId, right: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_go(view, right) {
            return;
        }
        match self.beside {
            // A sidebar that was asked for before could leave no room for the second page.
            None => self.sidebar_forced = false,
            // The pages stay as wide as they are.
            Some(_) if self.others(view).is_empty() => self.sides.share = 1. - self.sides.share,
            Some(_) => return self.place_tab(view, right, None, window, cx),
        }
        self.tabs.iter_mut().for_each(|t| t.right = !right);
        self.place_tab(view, right, None, window, cx);
    }

    /// Puts the tab of `view` before another one of a side, or at its end.
    pub(super) fn place_tab(
        &mut self,
        view: EntityId,
        right: bool,
        before: Option<EntityId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let in_use = self.page_in_use();
        let Some(from) = self.index_of(view) else { return };
        let mut tab = self.tabs.remove(from);
        tab.right = right;
        let to = before.and_then(|b| self.index_of(b)).unwrap_or(self.tabs.len());
        self.tabs.insert(to, tab);
        self.keep_sides(in_use);
        if let Some(ix) = self.index_of(view) {
            self.activate(ix, window, cx);
        }
    }

    fn show_in_use_on(&mut self, right: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(view) = self.page_in_use() {
            self.show_on_side(view, right, window, cx);
        }
    }

    /// The tabs of both sides become one row. The page in use stays in front.
    pub fn show_one_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let in_use = self.page_in_use();
        self.tabs.iter_mut().for_each(|t| t.right = false);
        self.keep_sides(in_use);
        self.focus_page(window, cx);
        cx.notify();
    }

    /// The keyboard goes to the page in front on the other side. With one page only it goes on to the next control: in an
    /// essay Tab is for the text, and this is the way out of it.
    pub fn go_to_other_side(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.beside.and_then(|view| self.index_of(view)) {
            Some(ix) => self.activate(ix, window, cx),
            None => self.step_focus(true, window, cx),
        }
    }

    /// The next tab of the side in use, or the one before.
    pub(super) fn step_tab(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let right = self.right_in_use();
        let side: Vec<usize> = (0..self.tabs.len()).filter(|ix| self.tabs[*ix].right == right).collect();
        let Some(at) = side.iter().position(|ix| Some(*ix) == self.active) else { return };
        let next = (at + if forward { 1 } else { side.len() - 1 }) % side.len();
        self.activate(side[next], window, cx);
    }

    fn close_page(&mut self, view: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.index_of(view) {
            self.close_tab(ix, window, cx);
        }
    }

    /// The other tabs on the side of `view`.
    fn others(&self, view: EntityId) -> Vec<EntityId> {
        let Some(right) = self.index_of(view).map(|ix| self.tabs[ix].right) else { return Vec::new() };
        self.tabs.iter().filter(|t| t.right == right && t.id() != view).map(Tab::id).collect()
    }

    fn close_others(&mut self, view: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.index_of(view) else { return };
        self.activate(ix, window, cx);
        for other in self.others(view) {
            self.close_page(other, window, cx);
        }
    }

    /// Opens `screen` beside the page in use. If it is open already it is shown where it is; only a tab behind the page
    /// in use comes out to the other side.
    pub fn open_beside(&mut self, screen: Screen, window: &mut Window, cx: &mut Context<Self>) {
        let right = !self.right_in_use();
        match self.tabs.iter().position(|t| t.screen.same_tab(&screen)) {
            _ if screen.is_overlay() => self.open(screen, window, cx),
            Some(ix) if Some(ix) == self.active || self.tabs[ix].right == right => self.activate(ix, window, cx),
            Some(ix) => self.show_on_side(self.tabs[ix].id(), right, window, cx),
            None => self.open_on(screen, right, window, cx),
        }
    }

    /// Opens a book: on the other side of the essay in use if the window has room for both, or else in its place.
    pub fn open_to_read(&mut self, screen: Screen, window: &mut Window, cx: &mut Context<Self>) {
        let writing = matches!(self.active_screen(), Some(Screen::Essay { .. }));
        // With two pages the sidebar may go.
        let all = f32::from(window.viewport_size().width) / crate::theme::scale();
        if writing && !self.in_focus_mode() && all >= 2. * WIDE_ENOUGH {
            self.open_beside(screen, window, cx);
        } else {
            self.open(screen, window, cx);
        }
    }

    /// Opens something to watch or to read where the page in use is, and the notes on it on the other side, with the
    /// keyboard. Where there is room for one page only, the notes wait behind it.
    pub fn open_with_notes(&mut self, screen: Screen, notes: Screen, window: &mut Window, cx: &mut Context<Self>) {
        let all = f32::from(window.viewport_size().width) / crate::theme::scale();
        if self.in_focus_mode() || all < 2. * WIDE_ENOUGH {
            self.open(notes, window, cx);
            return self.open(screen, window, cx);
        }
        // Notes that stand on this side already would be covered.
        if let Some(ix) = self.tabs.iter().position(|t| t.screen.same_tab(&notes))
            && self.beside.is_some()
            && self.tabs[ix].right == self.right_in_use()
        {
            let (view, right) = (self.tabs[ix].id(), !self.right_in_use());
            self.show_on_side(view, right, window, cx);
            self.go_to_other_side(window, cx);
        }
        self.open(screen, window, cx);
        self.open_beside(notes, window, cx);
    }

    /// Whether the essay can be shown beside the page in use: there is one, and it is another.
    pub(super) fn can_open_beside(&self, doc: DocId) -> bool {
        self.active_screen().is_some_and(|s| *s != Screen::Essay { doc: Some(doc) }) && !self.in_focus_mode()
    }

    /// Opens a page that is not open yet, on a side.
    pub(super) fn open_on(&mut self, screen: Screen, right: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.open(screen, window, cx);
        self.show_in_use_on(right, window, cx);
    }

    /// The plus after the tabs of a side.
    fn new_essay_on(&mut self, right: bool, window: &mut Window, cx: &mut Context<Self>) {
        if right != self.right_in_use() {
            self.go_to_other_side(window, cx);
        }
        self.open(Screen::Essay { doc: None }, window, cx);
    }

    /// What the palette offers to do with the sides now.
    pub(super) fn side_commands(&self) -> Vec<PageCommand> {
        let can_go = |right| self.page_in_use().is_some_and(|view| self.can_go(view, right));
        let two = self.beside.is_some();
        let command = |can: bool, label, action: Rc<dyn Action>| {
            can.then_some(PageCommand { label, about: |_, _| true, action })
        };
        let all = [
            command(can_go(true), "Show this page on the right side", Rc::new(ShowOnRight)),
            command(can_go(false), "Show this page on the left side", Rc::new(ShowOnLeft)),
            command(two, "Go to the other side", Rc::new(OtherSide)),
            command(two && !self.in_focus_mode(), "Show one page only", Rc::new(OnePage)),
        ];
        all.into_iter().flatten().collect()
    }
}

/// Which page is in use, and what pages ask the workspace.
impl Workspace {
    /// A press anywhere in a page makes it the one in use, before the press does there what it does anyway. The
    /// keyboard comes along: a button does not take it, so that what is typed next would still go to the other page.
    fn pressed_in(&mut self, view: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        if !self.in_use(view)
            && let Some(ix) = self.index_of(view)
        {
            self.activate(ix, window, cx);
        }
    }

    fn keyboard_came_to(&mut self, view: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        if self.in_use(view) {
            return;
        }
        if let Some(dialog) = &self.overlay {
            window.focus(dialog.focus.as_ref().unwrap_or(&self.overlay_body), cx);
        } else if self.sides.loading.contains(&view) {
            self.focus_page(window, cx);
        } else if let Some(ix) = self.index_of(view) {
            self.use_tab(ix, window, cx);
        }
    }

    /// Tab and Shift+Tab lead into every page, even one that does not take the keyboard by itself yet.
    pub(super) fn stepped(&mut self, window: &Window, cx: &App) {
        if let Some(view) = self.tabs.iter().find(|t| t.here.contains_focused(window, cx)).map(Tab::id) {
            self.sides.loading.retain(|v| *v != view);
        }
    }

    /// These pages are opened again, and none of them is the one in use.
    pub(super) fn still_loading(&mut self, views: Vec<EntityId>, cx: &mut Context<Self>) {
        self.sides.loading = views;
        self.sides._loaded = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LOADING).await;
            this.update(cx, |ws, _| ws.sides.loading.clear()).ok();
        }));
    }

    /// The standing line of the page `view` (how many words an essay has). The status bar shows it while the page is in
    /// use.
    pub fn set_page_status(&mut self, view: EntityId, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        let Some(ix) = self.index_of(view) else { return };
        let text = text.into();
        self.tabs[ix].status = text.clone();
        if self.active == Some(ix) && self.status_left != text {
            self.status_left = text;
            cx.notify();
        }
    }

    /// Whether the page `view` is the one the keyboard is in.
    pub fn in_use(&self, view: EntityId) -> bool {
        self.page_in_use() == Some(view)
    }

    /// Whether somebody sees the page `view`: it is in front, on either side (docs/design/side-by-side.md).
    pub fn in_sight(&self, view: EntityId) -> bool {
        self.in_use(view) || self.sides.shown.is_some() && self.beside == Some(view)
    }

    /// Whether somebody is moving the divider between the two pages.
    pub fn divider_is_held(&self) -> bool {
        self.sides.resizing.is_some()
    }

    /// How wide the page `view` is, in pixels at a text size of 1. Pages go by this, not by the width of the window.
    pub fn page_width(&self, view: EntityId, window: &Window) -> f32 {
        match (self.widths(window), self.index_of(view)) {
            (Some((_, right)), Some(ix)) if self.tabs[ix].right => right,
            (Some((left, _)), Some(_)) => left,
            _ => self.room(window),
        }
    }

    /// The width of one page alone.
    fn room(&self, window: &Window) -> f32 {
        let window = f32::from(window.viewport_size().width) / crate::theme::scale();
        if self.in_focus_mode() {
            return window;
        }
        window - if self.sidebar_shown { 240. } else { 0. } - 8.
    }

    /// Two pages are in sight, side by side: there is one beside the page in use, and room for both.
    pub fn both_in_sight(&self, window: &Window) -> bool {
        self.widths(window).is_some()
    }

    /// The widths of the left and the right page, if there are two and room for them.
    pub(super) fn widths(&self, window: &Window) -> Option<(f32, f32)> {
        let both = self.room(window) - GAP;
        if self.beside.is_none() || self.in_focus_mode() || both < 2. * LEAST {
            return None;
        }
        let left = (both * self.sides.share).clamp(LEAST, both - LEAST);
        Some((left, both - left))
    }

    /// The window narrower than this hides the sidebar by itself.
    pub(super) fn narrow(&self) -> f32 {
        if self.beside.is_some() { NARROW_FOR_TWO } else { NARROW }
    }
}

/// Lies over the tabs of a strip: an edge fades out when there are more of them behind it.
fn faded_edges(tabs: ScrollHandle) -> impl IntoElement {
    let paint = move |strip: Bounds<Pixels>, _: (), window: &mut Window, _: &mut App| {
        let (before, most) = (-tabs.offset().x, tabs.max_offset().x);
        let edge = size(px(FADE), strip.size.height);
        let sides = [(before, strip.origin, 90.), (most - before, strip.top_right() - point(px(FADE), px(0.)), 270.)];
        for (_, at, angle) in sides.into_iter().filter(|(hidden, ..)| *hidden > px(1.)) {
            let ground = c(colors::APP_BG);
            let fade = linear_gradient(angle, linear_color_stop(ground, 0.), linear_color_stop(ground.opacity(0.), 1.));
            window.paint_quad(fill(Bounds::new(at, edge), fade));
        }
    };
    canvas(|_, _, _| (), paint).absolute().size_full()
}

/// How it is drawn.
impl Workspace {
    /// What changes by itself from one frame to the next: a drag is over, a page came into sight, a front tab is cut
    /// off.
    pub(super) fn before_sides(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !cx.has_active_drag() {
            (self.sides.drag, self.sides.resizing) = (None, None);
        }
        let widths = self.widths(window);
        if self.sides.shown.is_some() != widths.is_some() {
            // For the pages that go by `in_sight`: they listen to the workspace.
            cx.defer_in(window, |_, _, cx| cx.notify());
        }
        self.sides.shown = widths;
        for right in [false, true] {
            let Some(front) = self.in_front(right) else { continue };
            let side = || self.tabs.iter().filter(|t| t.right == right);
            let Some(at) = side().position(|t| t.id() == front) else { continue };
            let letters = side().map(|t| t.title.len()).sum();
            let (count, two) = (side().count(), self.beside.is_some());
            let alone = || self.room(window) / if two { 2. } else { 1. };
            let width = widths.map_or_else(alone, |(left, r)| if right { r } else { left });
            let seen = Some((front, at, count, letters, width as u32));
            let strip = &mut self.sides.strips[usize::from(right)];
            let others = if right || !two { OTHERS } else { 0. };
            strip.crowded = width - others < CROWDED * count as f32;
            if strip.seen != seen {
                strip.seen = seen;
                strip.scroll.scroll_to_item(at);
            }
        }
    }

    fn set_left_width(&mut self, left: f32, window: &Window, cx: &mut Context<Self>) {
        let both = self.room(window) - GAP;
        if both >= 2. * LEAST {
            self.sides.share = left.clamp(LEAST, both - LEAST) / both;
            cx.notify();
        }
    }

    fn divider_to(&mut self, e: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if e.pressed_button == Some(MouseButton::Left) {
            self.resize_to(e.position.x, window, cx);
        } else {
            // It was let go where the window did not hear of it.
            cx.stop_active_drag(window);
        }
    }

    /// The pointer is at `x` with the divider.
    fn resize_to(&mut self, x: Pixels, window: &Window, cx: &mut Context<Self>) {
        if let Some(held) = &self.sides.resizing {
            let left = f32::from(x - held.grip - self.sides.pages.get().left()) / crate::theme::scale();
            self.set_left_width(left, window, cx);
        }
    }

    /// Lets go of what is dragged, and nothing comes of it. Whether there was something.
    fn give_up_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !cx.stop_active_drag(window) {
            return false;
        }
        self.sides.drag = None;
        if let Some(held) = self.sides.resizing.take() {
            self.sides.share = held.was;
        }
        cx.notify();
        true
    }

    /// Escape while something is dragged stops that, and nothing else: no dialog, no mode, no page hears of it.
    pub(super) fn give_up_drags(cx: &mut Context<Self>) -> Subscription {
        let me = cx.entity().downgrade();
        cx.intercept_keystrokes(move |e, window, cx| {
            if e.keystroke.key == "escape" && me.update(cx, |ws, cx| ws.give_up_drag(window, cx)).unwrap_or(false) {
                cx.stop_propagation();
            }
        })
    }

    /// The first to hear of a press, wherever it is: what lies over the pages during a drag keeps it from the window.
    fn hears_presses(cx: &mut Context<Self>) -> impl IntoElement {
        let hear = cx.listener(|ws, e: &MouseDownEvent, window, cx| {
            // As Escape does. Letting go of any button would drop what the left one still holds.
            if e.button != MouseButton::Left && ws.give_up_drag(window, cx) {
                return cx.stop_propagation();
            }
            ws.sides.pressed_at = e.position;
        });
        let paint = move |_: Bounds<Pixels>, _: (), window: &mut Window, _: &mut App| {
            window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                if phase.capture() {
                    hear(e, window, cx);
                }
            });
        };
        canvas(|_, _, _| (), paint).absolute()
    }

    /// The shortcuts and commands about the sides, and where things are dragged to.
    pub(super) fn hears_of_sides(root: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        root.child(Self::hears_presses(cx))
            .on_action(page(cx, |ws, _: &ShowOnRight, window, cx| ws.show_in_use_on(true, window, cx)))
            .on_action(page(cx, |ws, _: &ShowOnLeft, window, cx| ws.show_in_use_on(false, window, cx)))
            .on_action(page(cx, |ws, _: &OtherSide, window, cx| ws.go_to_other_side(window, cx)))
            .on_action(page(cx, |ws, _: &OnePage, window, cx| ws.show_one_page(window, cx)))
            .on_drag_move(cx.listener(|ws, e: &DragMoveEvent<DraggedTab>, window, cx| {
                ws.dragged_to(&e.event, window, cx)
            }))
            .on_drag_move(cx.listener(|ws, e: &DragMoveEvent<DraggedEssay>, window, cx| {
                ws.dragged_to(&e.event, window, cx)
            }))
            .on_drag_move(cx.listener(|ws, e: &DragMoveEvent<DraggedDivider>, window, cx| {
                ws.divider_to(&e.event, window, cx)
            }))
    }

    fn render_divider(&self, left: f32, right: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let percent = |width: f32| f64::from((width / (left + right) * 100.).round());
        let is_held = self.sides.resizing.is_some();
        let me = cx.entity().downgrade();
        shell::pressable(div().id("divider"), Role::Splitter, "Divider between the pages")
            .debug_selector(|| "divider".into())
            .aria_orientation(Orientation::Vertical)
            .aria_numeric_value(percent(left))
            .aria_min_numeric_value(percent(LEAST))
            .aria_max_numeric_value(percent(left + right - LEAST))
            .group("divider")
            .flex_none()
            .w(px(GAP))
            .h_full()
            .flex()
            .justify_center()
            .cursor_ew_resize()
            // The keyboard stays in the page.
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(cx.listener(|ws, e: &ClickEvent, _, cx| {
                if e.click_count() == 2 || matches!(e, ClickEvent::Keyboard(_)) {
                    ws.sides.share = 0.5;
                    cx.notify();
                }
            }))
            .on_key_down(cx.listener(move |ws, e: &KeyDownEvent, window, cx| {
                match e.keystroke.key.as_str() {
                    _ if e.keystroke.modifiers.modified() => return,
                    "left" => ws.set_left_width(left - STEP, window, cx),
                    "right" => ws.set_left_width(left + STEP, window, cx),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .on_drag(DraggedDivider, move |_, _, window, cx| {
                let held = me.update(cx, |ws, cx| {
                    let grip = ws.sides.pressed_at.x - ws.sides.pages.get().left() - px(left);
                    ws.sides.resizing = Some(Resizing { was: ws.sides.share, grip });
                    ws.resize_to(window.mouse_position().x, window, cx);
                });
                held.ok();
                cx.new(|_| Empty)
            })
            .child(
                div()
                    .w(px(2.))
                    .h_full()
                    .when_some_else(is_held, |d| d.bg(c(colors::BORDER_STRONG)))
                    .group_hover("divider", |s| s.bg(c(colors::BORDER_STRONG))),
            )
    }

    /// A page. On either side, alone and in focus mode it is the same element, known by its view, so what is scrolled,
    /// unfolded or half pressed in it stays.
    fn render_page(&self, tab: &Tab, name: Option<&'static str>, cx: &mut Context<Self>) -> AnyElement {
        let view = tab.id();
        let el = div()
            .id(("page", view))
            .size_full()
            .track_focus(&tab.here)
            // Nothing in an empty place takes the keyboard, so the page has it.
            .on_any_mouse_down(cx.listener(|ws, _, window, cx| {
                if !window.default_prevented() {
                    window.prevent_default();
                    ws.focus_page(window, cx);
                }
            }))
            .child(tab.view.view.clone())
            // In front of everything in the page, and in no one's way: a panel that lies over the page keeps presses
            // from what is behind it, also from the page.
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .capture_any_mouse_down(cx.listener(move |ws, _, window, cx| ws.pressed_in(view, window, cx))),
            );
        let el = match name {
            Some(name) => el.role(Role::Region).aria_label(name),
            None => el,
        };
        // What is selected with the mouse stays in the page where that began.
        el.contain_text_selection(("page-words", view)).into_any_element()
    }

    /// The page in use, alone.
    pub(super) fn render_page_in_use(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.active.and_then(|a| self.tabs.get(a)).map(|tab| self.render_page(tab, None, cx))
    }

    /// The card with the page in use, or with `nothing` when none is open, or two cards with a page each.
    pub(super) fn render_pages(&self, nothing: Option<AnyElement>, cx: &mut Context<Self>) -> AnyElement {
        let card = || {
            div()
                .h_full()
                .min_w_0()
                .overflow_hidden()
                .rounded(px(10.))
                .border_1()
                .border_color(c(colors::BORDER))
                .bg(c(colors::PANEL))
        };
        let at = self.sides.pages.clone();
        let all = div().relative().flex_1().min_h_0().mr(px(8.)).flex().flex_row();
        let all = all.on_prepaint(move |b, _, _| at.set(b));
        let all = if let Some((left, right)) = self.sides.shown {
            let on = |right: bool, cx: &mut Context<Self>| {
                let tab = self.in_front(right).and_then(|view| self.index_of(view)).map(|ix| &self.tabs[ix])?;
                Some(self.render_page(tab, Some(if right { "Right side" } else { "Left side" }), cx))
            };
            all.child(card().debug_selector(|| "left-page".into()).flex_none().w(px(left)).children(on(false, cx)))
                .child(self.render_divider(left, right, cx))
                .child(card().debug_selector(|| "right-page".into()).flex_1().children(on(true, cx)))
        } else {
            let content = self.render_page_in_use(cx).or(nothing);
            all.child(card().debug_selector(|| "only-page".into()).flex_1().children(content))
        };
        all.children(self.render_drop_layer(cx)).into_any_element()
    }

    /// In a `crowded` strip only a tab in front has its cross, and the others have room for a word.
    fn render_tab(&self, ix: usize, tab: &Tab, crowded: bool, cx: &mut Context<Self>) -> AnyElement {
        let view = tab.id();
        let is_in_use = self.active == Some(ix);
        let with_cross = !crowded || is_in_use || self.beside == Some(view);
        let (icon, title, whole) = (tab.screen.icon(), tab.title.clone(), tab.title.clone());
        let (me, taken) = (cx.entity().downgrade(), cx.entity().downgrade());
        let show = cx.listener(move |ws, _, window, cx| {
            if let Some(ix) = ws.index_of(view) {
                ws.activate(ix, window, cx);
            }
        });
        let close = cx.listener(move |ws, _, window, cx| ws.close_page(view, window, cx));
        shell::tab(("tab", ix), icon.clone(), title.clone(), is_in_use, with_cross, show, close)
            .debug_selector(|| format!("tab-{ix}"))
            .min_w(px(if with_cross { 96. } else { 72. }))
            .when_some_else(self.beside == Some(view), |d| d.bg(c(colors::HOVER)).aria_selected(true))
            // Not while something is dragged: it would still be there when another tab has taken this place.
            .when_some_else(self.sides.drag.is_none(), |d| {
                d.tooltip(move |window, cx| Tooltip::new(whole.clone()).max_w(px(360.)).build(window, cx))
            })
            .on_drag(DraggedTab(view), move |_, grip, window, cx| {
                taken.update(cx, |ws, cx| ws.take_hold(What::Tab(view), window, cx)).ok();
                cx.new(|_| Chip::new(icon.clone(), title.clone(), grip))
            })
            .context_menu(move |menu, _, cx| {
                let Some(ws) = me.upgrade() else { return menu };
                let ws = ws.read(cx);
                let item = |label, act: fn(&mut Workspace, EntityId, &mut Window, &mut Context<Workspace>)| {
                    let me = me.clone();
                    PopupMenuItem::new(label).on_click(move |_, window, cx| {
                        me.update(cx, |ws, cx| act(ws, view, window, cx)).ok();
                    })
                };
                let to_right = item("Show on the right side", |ws, view, w, cx| ws.show_on_side(view, true, w, cx));
                let to_left = item("Show on the left side", |ws, view, w, cx| ws.show_on_side(view, false, w, cx));
                let offered = [
                    (ws.can_go(view, true), to_right),
                    (ws.can_go(view, false), to_left),
                    (true, item("Close", Self::close_page)),
                    (!ws.others(view).is_empty(), item("Close the others", Self::close_others)),
                ];
                offered.into_iter().filter(|(can, _)| *can).fold(menu, |menu, (_, item)| menu.item(item))
            })
            .into_any_element()
    }

    /// The tabs of one side, the plus, and the empty rest by which the window is dragged.
    fn render_tabs(&self, right: bool, sidebar_shown: bool, cx: &mut Context<Self>) -> Div {
        let two = self.beside.is_some();
        let (tabs_id, plus_id, name) = match (two, right) {
            (false, _) => ("tabs", "new-tab", "Open tabs"),
            (true, false) => ("tabs", "new-tab", "Tabs on the left side"),
            (true, true) => ("tabs-right", "new-tab-right", "Tabs on the right side"),
        };
        let strip = &self.sides.strips[usize::from(right)];
        let at = strip.bounds.clone();
        let tabs = self.tabs.iter().enumerate().filter(|(_, t)| t.right == right);
        let tabs: Vec<_> = tabs.map(|(ix, t)| self.render_tab(ix, t, strip.crowded, cx)).collect();
        let rest = div().flex_1().min_w(px(if right || !two { FREE } else { 0. })).h_full();
        div()
            .debug_selector(|| if right { "right-tabs" } else { "left-tabs" }.into())
            .relative()
            .min_w_0()
            .h_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(2.))
            .on_prepaint(move |bounds, _, _| at.set(bounds))
            .on_drop(cx.listener(|ws, tab: &DraggedTab, window, cx| ws.let_go(What::Tab(tab.0), window, cx)))
            .when_some_else(!right && !sidebar_shown, |d| {
                let says = "Show the sidebar (Ctrl+\\)";
                d.child(
                    shell::icon_button("expand-sidebar", IconName::PanelLeft, 28., colors::TEXT_NAV, says)
                        .ml(px(6.))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(|ws, _, _, cx| ws.toggle_sidebar(cx))),
                )
            })
            .child(
                div()
                    .relative()
                    .min_w_0()
                    .flex()
                    .child(
                        div()
                            .id(tabs_id)
                            .role(Role::TabList)
                            .aria_label(name)
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(2.))
                            .min_w_0()
                            .overflow_x_scroll()
                            .track_scroll(&strip.scroll)
                            .children(tabs),
                    )
                    .child(faded_edges(strip.scroll.clone())),
            )
            .child(
                shell::icon_button(plus_id, IconName::Plus, 26., colors::TEXT_NAV, "New essay (Ctrl+N)")
                    .debug_selector(|| plus_id.into())
                    .ml(px(2.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |ws, _, window, cx| ws.new_essay_on(right, window, cx))),
            )
            // A tab is dropped there too. Windows would take the mouse for itself.
            .child(if self.sides.drag.is_some() { rest } else { rest.window_control_area(WindowControlArea::Drag) })
    }

    pub(super) fn render_title_strip(&self, sidebar_shown: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let two = self.beside.is_some();
        let left = self.render_tabs(false, sidebar_shown, cx);
        let left = match self.sides.shown {
            // The tabs of the right side begin where its page begins.
            Some((width, _)) => left.flex_none().w(px(width + GAP)),
            // There is room for one page only, but the tabs of both are here.
            None if two => left.flex_initial().max_w(relative(0.5)),
            None => left.flex_1(),
        };
        div()
            .id("title-strip")
            .relative()
            .h(px(40.))
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .bg(c(colors::APP_BG))
            .child(left)
            .children(two.then(|| self.render_tabs(true, sidebar_shown, cx).flex_1()))
            .child(div().flex_none().h_full().child(shell::caption_buttons()))
            .children(self.render_drop_line())
    }
}
