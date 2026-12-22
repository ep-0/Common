//! Two pages side by side (docs/design/side-by-side.md), with a simulated mouse and keys.
//!
//! A page is a letter, and what is open is written as in `a b*|c d'`: the tabs of the left side, those of the right,
//! the page in use with a star, the one in front on the other side with an apostrophe.

use std::sync::Arc;
use std::time::Duration;

use cb_api::CoreApi;
use cb_types::{SessionState, TabState};
use cb_ui_kit::workspace::DropTarget;
use cb_ui_kit::{Screen, ScreenView, Workspace};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, Point, Render,
    Role, ScrollDelta, ScrollEvent, ScrollHandle, StatefulInteractiveElement as _, Styled as _, TestAppContext,
    VisualTestContext, Window, div, point, px, size,
};

/// A page with a button, one that does not take the keyboard and lies over the page, a box for the keyboard besides its
/// own, and something to scroll.
struct Page {
    name: String,
    focus: FocusHandle,
    other: FocusHandle,
    scroll: ScrollHandle,
    pressed: usize,
    width: f32,
}

impl Render for Page {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ws = Workspace::global(cx).expect("the workspace");
        self.width = ws.read(cx).page_width(cx.entity_id(), window);
        let name = self.name.clone();
        let selector = |what: &str| format!("{what}-{name}");
        div()
            .id("self")
            .track_focus(&self.focus)
            .debug_selector(|| selector("page"))
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("button")
                    .role(Role::Button)
                    .aria_label(format!("Button of {name}"))
                    .debug_selector(|| selector("button"))
                    .size(px(40.))
                    .on_click(cx.listener(|page, _, _, _| page.pressed += 1)),
            )
            .child(
                div()
                    .id("shy")
                    .debug_selector(|| selector("shy"))
                    .size(px(40.))
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_click(cx.listener(|page, _, _, _| page.pressed += 1)),
            )
            .child(
                div()
                    .id("other")
                    .track_focus(&self.other.clone().tab_index(0).tab_stop(true))
                    .debug_selector(|| selector("other"))
                    .size(px(40.)),
            )
            .child(
                div()
                    .id("scrolls")
                    .debug_selector(|| selector("scrolls"))
                    .h(px(100.))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(div().h(px(1000.))),
            )
    }
}

fn screen(name: char) -> Screen {
    // The only kinds focus mode is for.
    if name == 'w' {
        return Screen::Dialogue { id: Some("0192f0c4-0000-7000-8000-0000000000ff".parse().expect("an id")) };
    }
    Screen::Lessons { id: Some(target(name).parse().expect("an id")) }
}

fn target(name: char) -> String {
    format!("0192f0c4-0000-7000-8000-{:012x}", name as u32)
}

fn name_of(screen: &Screen) -> String {
    let known = ('a'..='z').find(|name| self::screen(*name) == *screen);
    known.map_or_else(|| screen.default_title().to_string(), String::from)
}

struct Bench {
    cx: TestAppContext,
    any: AnyWindowHandle,
    ws: Entity<Workspace>,
    core: Arc<dyn CoreApi>,
}

const WIDE: (f32, f32) = (1440., 900.);

impl Bench {
    /// The pages of `names` are open, the last one in front.
    fn new(names: &str) -> Self {
        let mut script = cb_api::fake::sample_script();
        script.latency = Duration::ZERO;
        let mut b = Self::on(cb_api::fake::start(script), WIDE, |window, cx| Workspace::new(Screen::Book, window, cx));
        for name in names.chars() {
            b.open(name);
        }
        b.with(|ws, window, cx| ws.close_tab(0, window, cx));
        b
    }

    /// What was open when `session` was written.
    fn again(core: Arc<dyn CoreApi>, session: Option<SessionState>) -> Self {
        if let Some(session) = session {
            futures_block(core.save_session(session));
        }
        let mut b = Self::on(core, WIDE, Workspace::reopening);
        b.settle(|ws| !ws.tabs.is_empty());
        b
    }

    fn on(
        core: Arc<dyn CoreApi>,
        (width, height): (f32, f32),
        open: impl FnOnce(&mut Window, &mut Context<Workspace>) -> Workspace,
    ) -> Self {
        let mut cx = TestAppContext::single();
        cx.update(|cx| {
            cb_ui_kit::init(cx, core.clone());
            cb_ui_kit::set_screen_factory(cx, |screen, _, cx| {
                let page = cx.new(|cx| Page {
                    name: name_of(screen),
                    focus: cx.focus_handle(),
                    other: cx.focus_handle(),
                    scroll: ScrollHandle::new(),
                    pressed: 0,
                    width: 0.,
                });
                let focus = page.read(cx).focus.clone();
                ScreenView { view: page.into(), focus: Some(focus) }
            });
        });
        let win = cx.open_window(size(px(width), px(height)), open);
        let ws = win.update(&mut cx, |_, window, cx| {
            window.activate_window();
            cx.entity()
        });
        let mut b = Bench { any: win.into(), ws: ws.expect("a window"), cx, core };
        b.draw();
        b
    }

    fn draw(&mut self) {
        for _ in 0..2 {
            self.cx.update_window(self.any, |_, window, cx| window.render_frame(cx)).expect("a window");
            self.cx.run_until_parked();
        }
    }

    fn settle(&mut self, done: impl Fn(&Workspace) -> bool) {
        for _ in 0..400 {
            self.cx.run_until_parked();
            let ws = self.ws.clone();
            if self.cx.update(|cx| done(ws.read(cx))) {
                return self.draw();
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("condition not reached");
    }

    fn with<R>(&mut self, f: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) -> R) -> R {
        let ws = self.ws.clone();
        let r = self.cx.update_window(self.any, |_, window, cx| ws.update(cx, |ws, cx| f(ws, window, cx)));
        self.draw();
        r.expect("a window")
    }

    fn open(&mut self, name: char) {
        self.with(|ws, window, cx| ws.open(screen(name), window, cx));
    }

    fn page(&mut self, name: char) -> Entity<Page> {
        let view = self.with(|ws, _, _| {
            let tab = ws.tabs.iter().find(|t| t.screen == screen(name)).expect("it is open");
            tab.view.view.clone()
        });
        view.downcast().expect("a page")
    }

    fn press(&mut self, key: &str) {
        VisualTestContext::from_window(self.any, &self.cx).simulate_keystrokes(key);
        self.draw();
    }

    fn resize(&mut self, width: f32) {
        self.cx.simulate_window_resize(self.any, size(px(width), px(900.)));
        self.draw();
    }

    fn find(&mut self, selector: &str) -> Option<Bounds<Pixels>> {
        let selector: &'static str = Box::leak(selector.to_owned().into_boxed_str());
        VisualTestContext::from_window(self.any, &self.cx).debug_bounds(selector)
    }

    fn bounds(&mut self, selector: &str) -> Bounds<Pixels> {
        self.find(selector).unwrap_or_else(|| panic!("{selector} is not there"))
    }

    fn center(&mut self, selector: &str) -> Point<Pixels> {
        self.bounds(selector).center()
    }

    fn tab(&mut self, name: char) -> Bounds<Pixels> {
        let ix = self.with(|ws, _, _| ws.tabs.iter().position(|t| t.screen == screen(name)));
        self.bounds(&format!("tab-{}", ix.expect("it is open")))
    }

    fn down(&mut self, at: Point<Pixels>, click_count: usize) {
        let mut cx = VisualTestContext::from_window(self.any, &self.cx);
        cx.simulate_mouse_move(at, None, Modifiers::none());
        let (button, modifiers) = (MouseButton::Left, Modifiers::none());
        cx.simulate_event(MouseDownEvent { position: at, button, modifiers, click_count, first_mouse: false });
        self.draw();
    }

    fn drag_to(&mut self, at: Point<Pixels>) {
        let mut cx = VisualTestContext::from_window(self.any, &self.cx);
        cx.simulate_event(MouseMoveEvent {
            position: at,
            pressed_button: Some(MouseButton::Left),
            modifiers: Modifiers::none(),
        });
        self.draw();
    }

    fn up(&mut self, at: Point<Pixels>, click_count: usize) {
        let mut cx = VisualTestContext::from_window(self.any, &self.cx);
        let (button, modifiers) = (MouseButton::Left, Modifiers::none());
        cx.simulate_event(MouseUpEvent { position: at, button, modifiers, click_count });
        self.draw();
    }

    fn click(&mut self, at: Point<Pixels>) {
        self.down(at, 1);
        self.up(at, 1);
    }

    /// Takes hold of what is at `from` and brings it to `to`, without letting go.
    fn take(&mut self, from: Point<Pixels>, to: Point<Pixels>) {
        self.down(from, 1);
        for step in 1..=4 {
            let part = |a: Pixels, b: Pixels| a + (b - a) * (step as f32 / 4.);
            self.drag_to(point(part(from.x, to.x), part(from.y, to.y)));
        }
    }

    fn drag(&mut self, from: Point<Pixels>, to: Point<Pixels>) {
        self.take(from, to);
        self.up(to, 1);
    }

    fn drag_tab(&mut self, name: char, to: Point<Pixels>) {
        let from = self.tab(name).center();
        self.drag(from, to);
    }

    fn target(&mut self) -> Option<DropTarget> {
        self.with(|ws, _, _| ws.drop_target())
    }

    fn sides(&mut self) -> String {
        self.with(|ws, _, _| {
            let side = |right: bool| {
                let tabs = ws.tabs.iter().enumerate().filter(|(_, t)| t.right == right);
                let names = tabs.map(|(ix, t)| {
                    let name = name_of(&t.screen);
                    match () {
                        () if ws.active == Some(ix) => format!("{name}*"),
                        () if ws.beside == Some(t.id()) => format!("{name}'"),
                        () => name,
                    }
                });
                names.collect::<Vec<_>>().join(" ")
            };
            format!("{}|{}", side(false), side(true))
        })
    }

    /// The page the keyboard is in, with a plus when it is in its other box.
    fn keyboard(&mut self) -> String {
        let pages: Vec<Entity<Page>> =
            self.with(|ws, _, _| ws.tabs.iter().filter_map(|t| t.view.view.clone().downcast().ok()).collect());
        let found = self.cx.update_window(self.any, |_, window, cx| {
            let of = |page: &Entity<Page>| {
                let page = page.read(cx);
                let other = if page.other.is_focused(window) { "+" } else { "" };
                page.focus.contains_focused(window, cx).then(|| format!("{}{other}", page.name))
            };
            pages.iter().find_map(of)
        });
        found.expect("a window").unwrap_or_default()
    }

    /// Everything a screen reader is told, as text.
    fn told(&mut self) -> String {
        VisualTestContext::from_window(self.any, &self.cx).simulate_accessibility_activation();
        self.draw();
        let tree = self.cx.update_window(self.any, |_, window, _| window.debug_a11y_tree_json());
        tree.expect("a window").expect("a tree").replace(' ', "")
    }

    /// What has to be so at every moment.
    fn check(&mut self, what: &str) {
        let sides = self.sides();
        let (two, narrow, widths) = self.with(|ws, window, _| {
            let is_right: Vec<bool> = ws.tabs.iter().map(|t| t.right).collect();
            assert!(is_right.is_sorted(), "{what}: {sides}: the left ones first");
            assert!(is_right.first() != Some(&true), "{what}: {sides}: one on the left");
            assert_eq!(ws.active.is_none(), ws.tabs.is_empty(), "{what}: {sides}: a page in use");
            let in_use = ws.active.map(|a| ws.tabs[a].right);
            let beside = ws.beside.map(|view| ws.tabs.iter().find(|t| t.id() == view).expect("a tab").right);
            assert_eq!(beside.is_some(), is_right.contains(&true), "{what}: {sides}: a page beside it");
            assert!(beside.is_none() || beside != in_use, "{what}: {sides}: on the other side");
            assert!(ws.drop_target().is_none(), "{what}: nothing is dragged");
            let mut ids: Vec<_> = ws.tabs.iter().map(cb_ui_kit::workspace::Tab::id).collect();
            ids.dedup();
            assert_eq!(ids.len(), ws.tabs.len(), "{what}: {sides}: each once");
            let widths: Vec<f32> = ws.tabs.iter().map(|t| ws.page_width(t.id(), window)).collect();
            (beside.is_some(), f32::from(window.viewport_size().width), widths)
        });
        assert!(self.find("drop-tint").is_none() && self.find("drop-line").is_none(), "{what}: {sides}: no marks");
        let shown = ["left-page", "right-page", "only-page"].map(|page| self.find(page).is_some());
        if two && narrow >= 736. {
            assert_eq!(shown, [true, true, false], "{what}: {sides} at {narrow}");
            assert!(widths.iter().all(|w| *w >= 360.), "{what}: {sides}: {widths:?}");
        } else {
            assert_eq!(shown, [false, false, true], "{what}: {sides} at {narrow}");
        }
    }
}

/// Waits for the core, which answers from a thread of its own.
fn futures_block<T>(pending: cb_api::Pending<T>) -> T {
    use std::task::{Context, Poll, Wake, Waker};
    struct Unpark(std::thread::Thread);
    impl Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Waker::from(Arc::new(Unpark(std::thread::current())));
    let mut pending = std::pin::pin!(pending);
    loop {
        match Future::poll(pending.as_mut(), &mut Context::from_waker(&waker)) {
            Poll::Ready(answer) => return answer.unwrap_or_else(|e| panic!("{e}")),
            Poll::Pending => std::thread::park(),
        }
    }
}

#[test]
fn a_tab_dropped_on_half_of_the_page_is_beside_the_others() {
    let mut b = Bench::new("abc");
    assert_eq!(b.sides(), "a b c*|");
    let only = b.bounds("only-page");
    assert!(b.find("divider").is_none(), "nothing hints at it");
    let told = b.told();
    assert!(told.contains("Opentabs") && !told.contains("Rightside") && !told.contains("Divider"), "{told}");

    // What is in the page stays in it.
    let page = b.page('a');
    let click_at = {
        b.with(|ws, window, cx| ws.activate(0, window, cx));
        b.center("button-a")
    };
    b.click(click_at);
    b.cx.update(|cx| page.read(cx).scroll.set_offset(point(px(0.), px(-300.))));
    b.with(|ws, window, cx| ws.activate(2, window, cx));

    let from = b.tab('a').center();
    let right_half = point(only.left() + only.size.width * 0.75, only.center().y);
    b.take(from, right_half);
    assert_eq!(b.target(), Some(DropTarget::Page { right: true }));
    let tint = b.bounds("drop-tint");
    assert_eq!((tint.left(), tint.right()), (only.center().x, only.right()));
    assert_eq!((tint.top(), tint.bottom()), (only.top(), only.bottom()));
    assert_eq!((b.sides(), b.keyboard()), ("a b c*|".into(), "c".into()), "a dragged tab is not in front yet");
    b.drag_to(point(only.left() + px(50.), only.center().y));
    assert_eq!(b.target(), Some(DropTarget::Page { right: false }));
    assert_eq!(b.bounds("drop-tint").left(), only.left());
    b.drag_to(right_half);
    b.up(right_half, 1);

    assert_eq!((b.sides(), b.keyboard()), ("b c'|a*".into(), "a".into()));
    b.check("dropped");
    assert_eq!(b.page('a').entity_id(), page.entity_id(), "it is the same page");
    b.cx.update(|cx| {
        let page = page.read(cx);
        assert_eq!((page.pressed, page.scroll.offset().y), (1, px(-300.)), "and nothing in it changed");
    });
    let (left, right) = (b.bounds("left-page"), b.bounds("right-page"));
    assert_eq!((left.left(), right.right()), (only.left(), only.right()));
    assert_eq!(right.left() - left.right(), px(8.));
    assert_eq!(left.size, right.size);
    let tabs = (b.tab('b').left(), b.tab('a').left());
    assert_eq!(tabs, (left.left(), right.left()), "the tabs begin where the pages do");
    b.cx.update(|cx| assert_eq!(px(page.read(cx).width), right.size.width, "the page knows how wide it is"));
    let told = b.told();
    for name in ["Leftside", "Rightside", "Tabsontheleftside", "Tabsontherightside", "Dividerbetweenthepages"] {
        assert!(told.contains(name), "{name} in {told}");
    }
    let selected = |node: &str| node.contains("\"role\":\"Tab\"") && node.contains("\"selected\":true");
    assert_eq!(told.split("accesskit_id").filter(|node| selected(node)).count(), 2, "the front one of each side");

    // The whole other side takes it, and over its own nothing happens. Alone on its side it changes places with the
    // others, and each page stays as wide as it is.
    let at = b.center("divider");
    b.drag(at, point(at.x - px(100.), at.y));
    let (left, right) = (b.bounds("left-page"), b.bounds("right-page"));
    let from = b.tab('a').center();
    b.take(from, right.center());
    assert_eq!((b.target(), b.find("drop-tint")), (None, None));
    b.drag_to(left.center());
    assert_eq!(b.bounds("drop-tint"), left);
    b.up(left.center(), 1);
    assert_eq!((b.sides(), b.keyboard()), ("a*|b c'".into(), "a".into()));
    b.check("changed places");
    assert!((b.bounds("left-page").size.width - right.size.width).abs() < px(0.5));
    assert!((b.bounds("right-page").size.width - left.size.width).abs() < px(0.5));

    // Among the other tabs there is one page again.
    let last = b.tab('c');
    b.drag_tab('a', point(last.right() - px(4.), last.center().y));
    assert_eq!((b.sides(), b.keyboard()), ("b c a*|".into(), "a".into()));
    b.check("back");
    b.cx.update(|cx| assert_eq!(page.read(cx).scroll.offset().y, px(-300.)));

    // The left half: the others make up the right side.
    b.drag_tab('b', point(only.left() + px(20.), only.center().y));
    assert_eq!(b.sides(), "b*|c a'");
    b.drag_tab('a', left.center());
    assert_eq!(b.sides(), "b a*|c'");
}

#[test]
fn a_tab_goes_where_the_line_in_the_strip_is() {
    let mut b = Bench::new("abcd");
    let (a, c) = (b.tab('a'), b.tab('c'));
    b.take(a.center(), point(c.right() - px(4.), c.center().y));
    let d = b.with(|ws, _, _| ws.tabs[3].id());
    assert_eq!(b.target(), Some(DropTarget::Strip { right: false, before: Some(d) }));
    let line = b.bounds("drop-line");
    assert_eq!((line.left(), line.size.width), (c.right(), px(2.)), "between the two");
    b.up(point(c.right() - px(4.), c.center().y), 1);
    assert_eq!((b.sides(), b.keyboard()), ("b c a* d|".into(), "a".into()));
    b.check("to the right");

    let b_tab = b.tab('b');
    b.drag_tab('d', point(b_tab.left() + px(3.), b_tab.center().y));
    assert_eq!(b.sides(), "d* b c a|");

    // Where it is already there is no line, and the empty rest is the end.
    let from = b.tab('b').center();
    let next = b.tab('c');
    b.take(from, point(next.left() + px(3.), next.center().y));
    assert_eq!((b.target(), b.find("drop-line")), (None, None));
    let rest = point(b.bounds("only-page").right() - px(180.), next.center().y);
    b.drag_to(rest);
    assert_eq!(b.target(), Some(DropTarget::Strip { right: false, before: None }));
    b.up(rest, 1);
    assert_eq!(b.sides(), "d c a b*|");

    // Among the tabs of the other side, and at their end.
    b.press("ctrl-alt-right");
    assert_eq!(b.sides(), "d' c a|b*");
    let left_of_b = b.tab('b').left();
    let y = b.tab('b').center().y;
    b.drag_tab('c', point(left_of_b + px(4.), y));
    assert_eq!(b.sides(), "d' a|c* b");
    let rest = point(b.bounds("right-tabs").right() - px(10.), y);
    b.drag_tab('d', rest);
    assert_eq!((b.sides(), b.keyboard()), ("a'|c b d*".into(), "d".into()));
    let rest = point(b.bounds("left-tabs").right() - px(10.), y);
    b.drag_tab('b', rest);
    assert_eq!(b.sides(), "a b*|c d'");
    b.check("in the strip");

    // The last one of a side.
    let left_of_a = b.tab('a').left();
    b.drag_tab('c', point(left_of_a + px(2.), y));
    b.drag_tab('d', rest);
    assert_eq!(b.sides(), "c a b d*|");
    b.check("one side again");
}

#[test]
fn letting_go_elsewhere_changes_nothing() {
    let mut b = Bench::new("abc");
    b.press("ctrl-alt-right");
    let was = b.sides();
    assert_eq!(was, "a b'|c*");
    let from = b.tab('a').center();
    let left = b.bounds("left-page").center();
    let right = b.bounds("right-page").center();
    for elsewhere in [point(px(100.), px(500.)), left, point(left.x, px(890.)), point(px(1600.), px(-40.))] {
        b.take(from, elsewhere);
        assert_eq!(b.target(), None, "{elsewhere:?}");
        b.up(elsewhere, 1);
        assert_eq!((b.sides(), b.keyboard()), (was.clone(), "c".into()), "{elsewhere:?}");
        b.check("let go elsewhere");
    }

    // Escape stops it, and only it: the dialog that could be closed by it, focus mode and the page hear nothing.
    b.take(from, right);
    assert_eq!(b.target(), Some(DropTarget::Page { right: true }));
    b.press("escape");
    assert_eq!((b.target(), b.find("drop-tint")), (None, None));
    b.drag_to(point(right.x + px(5.), right.y));
    assert_eq!(b.target(), None, "it is not taken hold of again");
    b.up(right, 1);
    assert_eq!((b.sides(), b.keyboard()), (was.clone(), "c".into()));

    // So does the right button, while the left one is still held.
    b.take(from, right);
    let mut cx = VisualTestContext::from_window(b.any, &b.cx);
    cx.simulate_mouse_down(right, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(right, MouseButton::Right, Modifiers::none());
    b.draw();
    assert_eq!((b.target(), b.find("drop-tint")), (None, None));
    b.drag_to(point(right.x + px(5.), right.y));
    b.up(right, 1);
    assert_eq!((b.sides(), b.keyboard()), (was.clone(), "c".into()));

    // The button was let go where the window did not hear of it.
    b.take(from, right);
    VisualTestContext::from_window(b.any, &b.cx).simulate_mouse_move(left, None, Modifiers::none());
    b.draw();
    assert!(!b.cx.update(|cx| cx.has_active_drag()));
    b.up(right, 1);
    assert_eq!(b.sides(), was);
    b.check("lost");

    // A tab cannot be dragged by its cross, and pressing it closes the tab.
    let tab = b.tab('a');
    let cross = point(tab.right() - px(15.), tab.center().y);
    b.take(cross, right);
    assert!(!b.cx.update(|cx| cx.has_active_drag()));
    b.up(right, 1);
    assert_eq!(b.sides(), was);
    b.click(cross);
    assert_eq!((b.sides(), b.keyboard()), ("b'|c*".into(), "c".into()), "a tab that is not in use");
}

#[test]
fn the_only_tab_has_nothing_to_be_beside_of() {
    let mut b = Bench::new("a");
    let page = b.bounds("only-page");
    let from = b.tab('a').center();
    b.take(from, page.center());
    assert_eq!((b.target(), b.find("drop-tint")), (None, None));
    b.up(page.center(), 1);
    b.press("ctrl-alt-right");
    b.press("ctrl-alt-left");
    assert_eq!((b.sides(), b.keyboard()), ("a*|".into(), "a".into()));
    // The way out of a text, where Tab is a letter like another.
    b.press("f6");
    assert_eq!((b.sides(), b.keyboard()), ("a*|".into(), "a+".into()), "on to the next control");
    b.press("ctrl-w");
    assert_eq!(b.sides(), "|");
    b.check("nothing open");
    b.press("f6");
    b.press("ctrl-tab");
    b.press("ctrl-alt-right");
    b.check("nothing to do");
}

#[test]
fn a_click_with_an_unsteady_hand_is_a_click() {
    let mut b = Bench::new("abc");
    let at = b.tab('a').center();
    b.take(at, point(at.x + px(5.), at.y + px(3.)));
    assert!(b.cx.update(|cx| cx.has_active_drag()));
    b.up(point(at.x + px(5.), at.y + px(3.)), 1);
    assert_eq!((b.sides(), b.keyboard()), ("a* b c|".into(), "a".into()));
    // Moved along its own place and let go there, it was not one.
    let at = b.tab('b');
    b.drag(point(at.left() + px(12.), at.center().y), point(at.left() + px(40.), at.center().y));
    assert_eq!(b.sides(), "a* b c|");
    b.click(at.center());
    assert_eq!(b.sides(), "a b* c|");
}

#[test]
fn the_divider_shares_the_width() {
    let mut b = Bench::new("ab");
    b.press("ctrl-alt-right");
    let widths = |b: &mut Bench| {
        let (left, right) = (b.bounds("left-page").size.width, b.bounds("right-page").size.width);
        (f32::from(left).round(), f32::from(right).round())
    };
    // 1440 without the sidebar, the margin and the gap.
    assert_eq!(widths(&mut b), (592., 592.));
    let at = b.center("divider");
    let grip = point(at.x + px(3.), at.y);
    b.drag(grip, point(grip.x + px(100.), px(20.)));
    assert_eq!(widths(&mut b), (692., 492.), "it stays where it is held, wherever the pointer goes up or down");
    assert_eq!(b.keyboard(), "b");
    b.check("resized");
    let at = b.center("divider");
    b.drag(at, point(px(1430.), at.y));
    assert_eq!(widths(&mut b), (824., 360.));
    let at = b.center("divider");
    b.drag(at, point(px(10.), at.y));
    assert_eq!(widths(&mut b), (360., 824.));

    // A part of the width, not a number of pixels.
    let at = b.center("divider");
    b.drag(at, point(at.x + px(88.), at.y));
    b.resize(1840.);
    let (left, right) = widths(&mut b);
    assert!((left / (left + right) - 448. / 1184.).abs() < 0.002, "{left} {right}");
    b.resize(1440.);
    assert_eq!(widths(&mut b), (448., 736.));

    let at = b.center("divider");
    b.take(at, point(px(900.), at.y));
    assert_ne!(widths(&mut b), (448., 736.));
    b.press("escape");
    assert_eq!(widths(&mut b), (448., 736.), "as before");
    b.up(point(px(900.), at.y), 1);
    assert_eq!(widths(&mut b), (448., 736.));
    b.take(at, point(px(900.), at.y));
    let mut cx = VisualTestContext::from_window(b.any, &b.cx);
    cx.simulate_mouse_down(point(px(900.), at.y), MouseButton::Right, Modifiers::none());
    b.draw();
    assert_eq!((widths(&mut b), b.keyboard()), ((448., 736.), "b".into()));
    b.up(point(px(900.), at.y), 1);

    let at = b.center("divider");
    b.click(at);
    assert_eq!(widths(&mut b), (448., 736.));
    b.down(at, 2);
    b.up(at, 2);
    assert_eq!((widths(&mut b), b.keyboard()), ((592., 592.), "b".into()));

    // With the keys: before the right page comes the divider.
    b.press("shift-tab");
    b.press("right");
    assert_eq!(widths(&mut b), (616., 568.));
    b.press("left left");
    assert_eq!(widths(&mut b), (568., 616.));
    b.cx.update_window(b.any, |_, window, cx| window.press("enter", cx)).unwrap();
    b.draw();
    assert_eq!(widths(&mut b), (592., 592.));
    b.press("tab");
    assert_eq!(b.keyboard(), "b+", "and it is no trap");
}

#[test]
fn a_press_in_the_other_page_does_what_it_does_and_makes_it_the_one_in_use() {
    let mut b = Bench::new("ab");
    b.press("ctrl-alt-right");
    let (a, c) = (b.page('a'), b.page('b'));
    let (a_id, b_id) = (a.entity_id(), c.entity_id());
    b.with(|ws, _, cx| {
        ws.set_page_status(a_id, "120 words", cx);
        ws.set_page_status(b_id, "Chapter 2", cx);
    });
    let said = |b: &mut Bench| b.with(|ws, _, _| ws.status_left.to_string());
    assert_eq!(said(&mut b), "Chapter 2");
    b.with(|ws, _, cx| ws.set_status("Copied", cx));
    assert_eq!(said(&mut b), "Copied");

    let button = b.center("button-a");
    b.click(button);
    assert_eq!(b.sides(), "a*|b'");
    b.cx.update(|cx| assert_eq!((a.read(cx).pressed, c.read(cx).pressed), (1, 0), "at the first click"));
    assert_eq!(said(&mut b), "120 words");
    let other = b.center("other-b");
    b.click(other);
    assert_eq!((b.sides(), b.keyboard()), ("a'|b*".into(), "b+".into()), "the keyboard is where the click was");
    assert_eq!(said(&mut b), "Chapter 2", "what was just done is gone");
    b.with(|ws, _, cx| {
        ws.set_status("Saved", cx);
        ws.set_status("", cx);
    });
    assert_eq!(said(&mut b), "Chapter 2");

    // The wheel only scrolls.
    let at = b.center("scrolls-a");
    VisualTestContext::from_window(b.any, &b.cx).simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(0.), px(-50.))),
        ..Default::default()
    });
    b.draw();
    assert_eq!((b.sides(), b.keyboard()), ("a'|b*".into(), "b+".into()));
    b.cx.update(|cx| assert_eq!(a.read(cx).scroll.offset().y, px(-50.)));

    // Most buttons leave the keyboard where it is, and some lie over their page. It must not be the other page that
    // hears what is typed next.
    let shy = b.center("shy-a");
    b.click(shy);
    assert_eq!((b.sides(), b.keyboard()), ("a*|b'".into(), "a".into()));
    b.cx.update(|cx| assert_eq!(a.read(cx).pressed, 2));
    b.click(other);

    // An empty place of the page.
    let page = b.bounds("left-page");
    b.click(point(page.center().x, page.bottom() - px(20.)));
    assert_eq!((b.sides(), b.keyboard()), ("a*|b'".into(), "a".into()));
    b.press("f6");
    assert_eq!((b.sides(), b.keyboard()), ("a'|b*".into(), "b".into()));
    // And a page that takes the keyboard by itself, because of something done in the other.
    b.cx.update_window(b.any, |_, window, cx| window.focus(&a.read(cx).other.clone(), cx)).unwrap();
    b.draw();
    assert_eq!((b.sides(), b.keyboard()), ("a*|b'".into(), "a+".into()));
}

#[test]
fn everything_goes_without_the_mouse() {
    let mut b = Bench::new("abcd");
    b.press("ctrl-alt-left");
    assert_eq!((b.sides(), b.keyboard()), ("d*|a b c'".into(), "d".into()));
    b.press("ctrl-tab");
    assert_eq!(b.sides(), "d*|a b c'", "the tabs of the side in use");
    b.press("f6");
    b.press("ctrl-tab");
    assert_eq!((b.sides(), b.keyboard()), ("d'|a* b c".into(), "a".into()));
    b.press("ctrl-shift-tab");
    b.press("ctrl-shift-tab");
    assert_eq!(b.sides(), "d'|a b* c");
    b.press("ctrl-alt-right");
    assert_eq!(b.sides(), "d'|a b* c", "it is there");
    b.press("ctrl-alt-left");
    assert_eq!(b.sides(), "d b*|a c'");
    // The one used last on the same side, not the neighbour and not the page of the other side.
    b.open('e');
    b.with(|ws, window, cx| ws.activate(0, window, cx));
    b.with(|ws, window, cx| ws.activate(2, window, cx));
    assert_eq!(b.sides(), "d b e*|a c'");
    b.press("ctrl-w");
    assert_eq!((b.sides(), b.keyboard()), ("d* b|a c'".into(), "d".into()));
    b.press("ctrl-w");
    b.press("ctrl-w");
    assert_eq!((b.sides(), b.keyboard()), ("a c*|".into(), "c".into()), "the other side has the whole width");
    b.check("closed");

    // Tab leads from one page into the other.
    b.press("ctrl-alt-right");
    b.press("f6");
    assert_eq!((b.sides(), b.keyboard()), ("a*|c'".into(), "a".into()));
    b.press("tab");
    assert_eq!(b.keyboard(), "a+");
    b.press("tab");
    assert_eq!(b.keyboard(), "", "the divider");
    assert_eq!(b.sides(), "a*|c'");
    b.press("tab");
    assert_eq!((b.sides(), b.keyboard()), ("a'|c*".into(), "c+".into()));

    // What the palette offers, while it can be done.
    let offered = |b: &mut Bench| {
        b.press("ctrl-shift-p");
        let palette = b.with(|ws, _, _| ws.overlay_view().cloned()).expect("the palette");
        let palette = palette.downcast::<cb_ui_kit::CommandPalette>().expect("the palette");
        let all = b.cx.update(|cx| palette.read(cx).labels(cx));
        b.press("escape");
        let ours = ["Show this page", "Go to the other", "Show one page"];
        all.into_iter().filter(|l| ours.iter().any(|o| l.starts_with(o))).map(|l| l.to_string()).collect::<Vec<_>>()
    };
    let run = |b: &mut Bench, what: &str| {
        b.press("ctrl-shift-p");
        VisualTestContext::from_window(b.any, &b.cx).simulate_input(what);
        b.press("enter");
    };
    assert_eq!(offered(&mut b), ["Show this page on the left side", "Go to the other side", "Show one page only"]);
    run(&mut b, "Go to the other side");
    assert_eq!((b.sides(), b.keyboard()), ("a*|c'".into(), "a".into()));
    run(&mut b, "Show one page only");
    assert_eq!((b.sides(), b.keyboard()), ("a* c|".into(), "a".into()));
    assert_eq!(offered(&mut b), ["Show this page on the right side", "Show this page on the left side"]);
    run(&mut b, "Show this page on the right side");
    assert_eq!((b.sides(), b.keyboard()), ("c'|a*".into(), "a".into()));
    b.press("ctrl-alt-left");
    assert_eq!((b.sides(), b.keyboard()), ("a*|c'".into(), "a".into()), "the two change places");
    b.press("ctrl-alt-right");
    assert_eq!((b.sides(), b.keyboard()), ("c'|a*".into(), "a".into()));
    b.press("ctrl-w");
    assert_eq!((offered(&mut b), b.sides()), (Vec::new(), "c*|".into()));

    // Nothing of it behind a dialog.
    b.open('a');
    b.press("ctrl-p");
    b.press("ctrl-alt-right");
    b.press("f6");
    b.press("escape");
    assert_eq!((b.sides(), b.keyboard()), ("c a*|".into(), "a".into()));
}

#[test]
fn the_menu_of_a_tab() {
    let mut b = Bench::new("abc");
    let offered = |b: &mut Bench, name: char| {
        let at = b.tab(name).center();
        let mut cx = VisualTestContext::from_window(b.any, &b.cx);
        cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
        cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
        b.draw();
        let told = b.told();
        let items = ["Showontherightside", "Showontheleftside", "Close\"", "Closetheothers"];
        items.map(|item| told.contains(&format!("\"{item}")))
    };
    assert_eq!(offered(&mut b, 'a'), [true, true, true, true]);
    b.press("down enter");
    assert_eq!((b.sides(), b.keyboard()), ("b c'|a*".into(), "a".into()));
    assert_eq!(offered(&mut b, 'a'), [false, true, true, false], "it is alone on its side");
    b.press("escape");
    assert_eq!((b.sides(), b.keyboard()), ("b c'|a*".into(), "a".into()));
    b.open('d');
    assert_eq!(offered(&mut b, 'b'), [true, false, true, true]);
    b.press("down down down enter");
    assert_eq!((b.sides(), b.keyboard()), ("b*|a d'".into(), "b".into()), "the others of its side");
    b.check("closed the others");
    offered(&mut b, 'a');
    b.press("down down enter");
    assert_eq!((b.sides(), b.keyboard()), ("b*|d'".into(), "b".into()));
    b.press("ctrl-w");
    assert_eq!(offered(&mut b, 'd'), [false, false, true, false]);
}

#[test]
fn a_middle_click_closes_a_tab_of_either_side() {
    let mut b = Bench::new("abc");
    b.press("ctrl-alt-right");
    assert_eq!(b.sides(), "a b'|c*");
    let click = |b: &mut Bench, name: char, button| {
        let at = b.tab(name).center();
        let mut cx = VisualTestContext::from_window(b.any, &b.cx);
        cx.simulate_mouse_down(at, button, Modifiers::none());
        cx.simulate_mouse_up(at, button, Modifiers::none());
        b.draw();
    };
    // Its menu was open before, and put away.
    click(&mut b, 'a', MouseButton::Right);
    b.press("escape");
    click(&mut b, 'a', MouseButton::Middle);
    assert_eq!((b.sides(), b.keyboard()), ("b'|c*".into(), "c".into()));
    click(&mut b, 'c', MouseButton::Middle);
    assert_eq!((b.sides(), b.keyboard()), ("b*|".into(), "b".into()));
    b.check("middle");
}

#[test]
fn pages_are_opened_on_the_side_in_use_and_shown_where_they_are() {
    let mut b = Bench::new("ab");
    b.press("ctrl-alt-right");
    b.open('c');
    assert_eq!(b.sides(), "a'|b c*");
    b.press("f6");
    b.open('d');
    assert_eq!(b.sides(), "a d*|b c'");
    b.open('b');
    assert_eq!((b.sides(), b.keyboard()), ("a d'|b* c".into(), "b".into()));
    // The plus of a side.
    let plus = b.center("new-tab");
    b.click(plus);
    assert_eq!((b.sides(), b.keyboard()), ("a d Untitled*|b' c".into(), "Untitled".into()));
    b.press("ctrl-w");
    let plus = b.center("new-tab-right");
    b.click(plus);
    assert_eq!(b.sides(), "a d'|b c Untitled*");
    b.press("ctrl-w");
    assert_eq!(b.sides(), "a d'|b* c");

    let beside = |b: &mut Bench, name| b.with(|ws, window, cx| ws.open_beside(screen(name), window, cx));
    beside(&mut b, 'e');
    assert_eq!((b.sides(), b.keyboard()), ("a d e*|b' c".into(), "e".into()));
    beside(&mut b, 'c');
    assert_eq!(b.sides(), "a d e'|b c*", "it is on the other side");
    beside(&mut b, 'b');
    assert_eq!(b.sides(), "a d e b*|c'", "behind the page it is to be beside of");
    beside(&mut b, 'b');
    assert_eq!(b.sides(), "a d e b*|c'", "that is the page in use");
    b.check("beside");

    let mut b = Bench::new("a");
    beside(&mut b, 'b');
    assert_eq!((b.sides(), b.keyboard()), ("a'|b*".into(), "b".into()));
    b.press("ctrl-w");
    b.press("ctrl-w");
    beside(&mut b, 'b');
    assert_eq!(b.sides(), "b*|", "there was no page to be beside of");
}

#[test]
fn a_window_without_room_for_two_shows_the_one_in_use() {
    let mut b = Bench::new("ab");
    b.press("ctrl-alt-right");
    let (a, c) = (b.page('a').entity_id(), b.page('b').entity_id());
    let seen = |b: &mut Bench| b.with(|ws, _, _| (ws.in_sight(a), ws.in_sight(c), ws.sidebar_shown()));
    assert_eq!(seen(&mut b), (true, true, true));
    b.resize(1279.);
    assert_eq!(seen(&mut b), (true, true, false), "the sidebar leaves the room to the pages");
    b.check("without the sidebar");
    b.press("ctrl-\\");
    assert_eq!(seen(&mut b), (true, true, true), "until it is asked for");
    b.resize(1440.);

    b.resize(735.);
    assert_eq!(seen(&mut b), (false, true, false));
    assert!(b.find("page-b").is_some() && b.find("page-a").is_none() && b.find("divider").is_none());
    assert_eq!(b.with(|ws, window, _| ws.page_width(c, window)), 727.);
    b.check("too narrow");
    let tab = b.tab('a').center();
    b.click(tab);
    assert_eq!((b.sides(), b.keyboard(), seen(&mut b)), ("a*|b'".into(), "a".into(), (true, false, false)));
    b.press("f6");
    assert_eq!((b.sides(), seen(&mut b)), ("a'|b*".into(), (false, true, false)));
    // The halves stand for the sides.
    let page = b.bounds("only-page");
    let from = b.tab('a').center();
    b.take(from, point(page.right() - px(20.), page.center().y));
    assert_eq!(b.target(), Some(DropTarget::Page { right: true }));
    b.drag_to(point(page.left() + px(20.), page.center().y));
    assert_eq!(b.target(), None);
    b.press("escape");
    b.up(page.center(), 1);

    b.resize(736.);
    b.check("just wide enough");
    assert_eq!(b.with(|ws, window, _| (ws.page_width(a, window), ws.page_width(c, window))), (360., 360.));
    b.resize(1440.);
    assert_eq!((b.sides(), seen(&mut b)), ("a'|b*".into(), (true, true, true)));

    // Larger text needs more.
    b.cx.update(|cx| {
        let ui = cb_types::settings::UiSettings { ui_scale: 1.5, ..Default::default() };
        cb_ui_kit::theme::apply(&ui, cx);
    });
    b.resize(1400.);
    b.press("ctrl-\\");
    b.check("large text");
    let (left, right) = (b.bounds("left-page").size.width, b.bounds("right-page").size.width);
    assert!(left >= px(540.) && right >= px(540.), "{left:?} {right:?}");
    b.resize(1090.);
    assert!(b.find("only-page").is_some());
}

#[test]
fn a_sidebar_that_was_asked_for_makes_room_for_the_second_page() {
    let mut b = Bench::new("ab");
    b.cx.update(|cx| {
        let ui = cb_types::settings::UiSettings { ui_scale: 1.3, ..Default::default() };
        cb_ui_kit::theme::apply(&ui, cx);
    });
    b.resize(1000.);
    b.press("ctrl-\\");
    assert!(b.with(|ws, _, _| ws.sidebar_shown()));
    let page = b.bounds("only-page");
    b.drag_tab('b', point(page.right() - px(40.), page.center().y));
    assert_eq!((b.sides(), b.keyboard()), ("a'|b*".into(), "b".into()));
    assert!(b.find("left-page").is_some() && b.find("right-page").is_some(), "what the tint promised");
    b.press("ctrl-\\");
    assert!(b.with(|ws, _, _| ws.sidebar_shown()), "it can be asked for again");
}

#[test]
fn focus_mode_shows_the_page_in_use_and_then_both() {
    let mut b = Bench::new("aw");
    b.press("ctrl-alt-right");
    let (a, w) = (b.page('a').entity_id(), b.page('w').entity_id());
    b.press("f11");
    assert!(b.find("page-w").is_some() && b.find("page-a").is_none());
    assert!(b.with(|ws, window, _| ws.in_sight(w) && !ws.in_sight(a) && ws.page_width(w, window) == 1440.));
    b.press("ctrl-alt-left");
    assert_eq!(b.sides(), "a'|w*", "nobody would see it");
    b.press("escape");
    assert!(b.find("page-w").is_some() && b.find("page-a").is_some());
    assert_eq!((b.sides(), b.keyboard()), ("a'|w*".into(), "w".into()));
    b.press("f11");
    // The other page is not one for it.
    b.press("f6");
    assert!(!b.with(|ws, _, _| ws.in_focus_mode()));
    assert_eq!((b.sides(), b.keyboard()), ("a*|w'".into(), "a".into()));
}

#[test]
fn many_tabs_shrink_and_then_scroll() {
    for two in [false, true] {
        let mut b = Bench::new("abcdefghijklmnopqrstu");
        let strip = if two { "right-tabs" } else { "left-tabs" };
        if two {
            b.with(|ws, window, cx| ws.activate(0, window, cx));
            b.press("ctrl-alt-left f6");
            assert_eq!(b.sides(), "a'|b c d e f g h i j k l m n o p q r s t u*");
        }
        let group = b.bounds(strip);
        let plus = b.bounds(if two { "new-tab-right" } else { "new-tab" });
        assert!(plus.right() + px(48.) <= group.right(), "{plus:?} {group:?}");
        assert_eq!(group.right(), px(1440. - 138.), "the buttons of the window");
        let (first, last) = (b.tab('b'), b.tab('u'));
        assert!(first.size.width >= px(72.) && first.size.width < px(100.), "{first:?}");
        assert!(last.right() <= plus.left() && last.left() > group.left(), "{last:?}");
        if two {
            assert!(first.right() < group.left(), "{first:?} is scrolled away");
            // The wheel brings it back.
            VisualTestContext::from_window(b.any, &b.cx).simulate_event(ScrollEvent {
                position: last.center(),
                delta: ScrollDelta::Pixels(point(px(0.), px(5000.))),
                ..Default::default()
            });
            b.draw();
            assert_eq!(b.tab('b').left(), group.left());
            b.press("ctrl-shift-tab");
            let t = b.tab('t');
            assert!(t.left() >= group.left() && t.right() <= plus.left(), "the front tab is in sight");
        }
        b.check("many tabs");
        // Only the one in front has its cross; the others have a few letters more.
        let cross = |b: &mut Bench, name: char| {
            let tab = b.tab(name);
            b.click(point(tab.right() - px(14.), tab.center().y));
            b.sides()
        };
        let chosen = cross(&mut b, 's');
        assert!(chosen.contains("s*") && chosen.contains('t'), "{chosen}");
        let closed = cross(&mut b, 's');
        assert!(!closed.contains('s') && closed.contains('t'), "{closed}");
    }
}

#[test]
fn an_essay_of_the_sidebar_is_dropped_on_a_page() {
    let mut b = Bench::new("a");
    b.settle(|ws| ws.essays.iter().filter(|e| e.exists).count() > 2);
    b.with(|ws, _, cx| {
        let folders = ws.essays.iter().filter_map(|e| e.path.parent());
        for folder in folders.map(Into::into).collect::<Vec<std::path::PathBuf>>() {
            ws.show_folder(&folder, cx);
        }
    });
    let rows: Vec<String> = (0..9).map(|ix| format!("essay-{ix}")).filter(|row| b.find(row).is_some()).collect();
    let name = |b: &mut Bench, row: &str| {
        let ix: usize = row["essay-".len()..].parse().expect("a number");
        b.with(|ws, _, _| ws.essays[ix].id)
    };
    let (first, second) = (name(&mut b, &rows[0]), name(&mut b, &rows[1]));
    let shows = |b: &mut Bench, doc| {
        b.with(|ws, _, _| ws.active.is_some_and(|a| ws.tabs[a].screen == Screen::Essay { doc: Some(doc) }))
    };
    let only = b.bounds("only-page");
    let row = b.center(&rows[0]);
    b.take(row, point(only.right() - px(60.), only.center().y));
    assert_eq!(b.target(), Some(DropTarget::Page { right: true }));
    b.up(point(only.right() - px(60.), only.center().y), 1);
    assert_eq!((b.sides(), b.keyboard()), ("a'|Untitled*".into(), "Untitled".into()));
    assert!(shows(&mut b, first));
    b.check("an essay beside");

    // On the page in use, which nothing else can be dropped on.
    let right = b.bounds("right-page").center();
    let row = b.center(&rows[1]);
    b.drag(row, right);
    assert_eq!(b.sides(), "a'|Untitled Untitled*");
    assert!(shows(&mut b, second));
    // It is open there, but behind; and one that is in front stays where it is.
    let row = b.center(&rows[0]);
    b.drag(row, right);
    assert_eq!(b.sides(), "a'|Untitled* Untitled");
    b.take(row, right);
    assert_eq!(b.target(), None);
    b.press("escape");
    b.up(right, 1);
    let left = b.bounds("left-page").center();
    b.drag(row, left);
    assert_eq!(b.sides(), "a Untitled*|Untitled'");
    assert!(shows(&mut b, first));

    // Not among the tabs, and a click with an unsteady hand opens it.
    let strip = b.bounds("left-tabs");
    b.take(row, point(strip.right() - px(30.), strip.center().y));
    assert_eq!(b.target(), None);
    b.press("escape");
    b.up(row, 1);
    let row = b.center(&rows[1]);
    b.drag(row, point(row.x + px(4.), row.y + px(2.)));
    assert_eq!(b.sides(), "a Untitled'|Untitled*");
    assert!(shows(&mut b, second));

    // With nothing open it is simply opened.
    for _ in 0..3 {
        b.press("ctrl-w");
    }
    assert_eq!(b.sides(), "|");
    b.take(row, only.center());
    assert_eq!(b.bounds("drop-tint"), only);
    b.up(only.center(), 1);
    assert_eq!(b.sides(), "Untitled*|");

    // "Open beside" in its menu.
    let row = b.center(&rows[0]);
    let mut cx = VisualTestContext::from_window(b.any, &b.cx);
    cx.simulate_mouse_down(row, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(row, MouseButton::Right, Modifiers::none());
    b.draw();
    b.press("down enter");
    assert_eq!((b.sides(), b.keyboard()), ("Untitled'|Untitled*".into(), "Untitled".into()));
    assert!(shows(&mut b, first));
}

#[test]
fn an_essay_that_is_deleted_leaves_both_sides() {
    let mut b = Bench::new("a");
    b.settle(|ws| ws.essays.iter().any(|e| e.exists));
    let essay = b.with(|ws, _, _| ws.essays.iter().find(|e| e.exists).cloned()).expect("an essay");
    b.with(|ws, window, cx| ws.open(Screen::Essay { doc: Some(essay.id) }, window, cx));
    let history = Screen::History { doc: essay.id, title: essay.title.to_string() };
    b.with(|ws, window, cx| ws.open_beside(history, window, cx));
    b.press("f6");
    assert_eq!(b.with(|ws, _, _| ws.tabs.len()), 3);
    b.with(|ws, window, cx| ws.delete_essay(essay.id, essay.title.clone(), essay.path.clone(), window, cx));
    b.settle(|ws| ws.tabs.len() == 1);
    assert_eq!((b.sides(), b.keyboard()), ("a*|".into(), "a".into()));
    b.check("deleted");
    b.with(|ws, window, cx| ws.undo_delete(window, cx));
    b.settle(|ws| ws.tabs.len() == 2);
    b.check("brought back");
}

/// Lets the workspace write what is open, and reads it.
fn session_of(b: &mut Bench) -> SessionState {
    let written = b.with(|ws, _, cx| ws.remember_now(cx)).expect("written");
    futures_block(written);
    futures_block(b.core.session())
}

#[test]
fn it_is_there_again_at_the_next_start() {
    let mut b = Bench::new("abcd");
    b.drag_tab('a', point(px(300.), px(400.)));
    b.drag_tab('c', point(px(300.), px(400.)));
    b.press("f6");
    let at = b.center("divider");
    b.drag(at, point(at.x - px(100.), at.y));
    assert_eq!(b.sides(), "a c'|b d*");
    let left = b.bounds("left-page");
    let session = session_of(&mut b);
    assert_eq!((session.active, session.beside), (3, Some(1)));

    let mut again = Bench::again(b.core.clone(), None);
    assert_eq!((again.sides(), again.keyboard()), ("a c'|b d*".into(), "d".into()));
    assert!((again.bounds("left-page").size.width - left.size.width).abs() < px(0.5));
    again.check("again");
    assert_eq!(session_of(&mut again), session);
    // The one that was in front on the other side is the one used last there.
    again.press("f6");
    again.open('e');
    again.press("ctrl-w");
    assert_eq!(again.sides(), "a c*|b d'");
    let pages = again.with(|ws, _, _| ws.tabs.len());
    assert_eq!(pages, 4);

    // Pages are made in an order on purpose: the one in use last, the other that is in sight before it.
    let made = |b: &mut Bench, name| b.page(name).entity_id().as_u64() as u32;
    let mut third = Bench::again(b.core.clone(), Some(session));
    let order: Vec<u32> = "abcd".chars().map(|name| made(&mut third, name)).collect();
    assert!(order[0] < order[1] && order[1] < order[2] && order[2] < order[3], "{order:?}");
}

fn tab(name: char, right: bool) -> TabState {
    TabState { kind: TabState::LESSONS.into(), target: target(name), right, ..TabState::default() }
}

#[test]
fn a_session_that_makes_no_sense_loses_no_tab() {
    let core = Bench::new("a").core;
    let cases: [(&[(char, bool)], usize, Option<usize>, f32, &str); 8] = [
        (&[('a', false), ('b', false)], 1, None, 0.5, "a b*|"),
        (&[('a', false), ('b', false)], 0, Some(1), 0.5, "a* b|"),
        (&[('a', true), ('b', true)], 1, Some(0), 0.5, "a b*|"),
        (&[('a', true), ('b', false), ('c', true)], 2, Some(7), 0.5, "b'|a c*"),
        (&[('a', false), ('b', true)], 99, None, -3., "a'|b*"),
        (&[('a', false), ('b', true)], 0, Some(0), f32::INFINITY, "a*|b'"),
        (&[('a', false), ('a', true), ('b', true)], 1, Some(0), 0.0001, "a'|b*"),
        (&[], 4, Some(3), 0.5, "Welcome*|"),
    ];
    for (tabs, active, beside, left_share, sides) in cases {
        let tabs = tabs.iter().map(|(name, right)| tab(*name, *right)).collect();
        let session = SessionState { tabs, active, beside, left_share, ..SessionState::default() };
        let mut b = Bench::again(core.clone(), Some(session));
        assert_eq!(b.sides(), sides);
        b.check(sides);
    }
    // Tabs of a kind that nobody knows, in front on both sides.
    let odd = |right| TabState { kind: "map".into(), right, ..TabState::default() };
    let tabs = vec![tab('a', false), odd(false), odd(true)];
    let session = SessionState { tabs, active: 2, beside: Some(1), ..SessionState::default() };
    let mut b = Bench::again(core.clone(), Some(session));
    assert_eq!(b.sides(), "a*|");
    b.check("unknown kinds");
}

#[test]
fn what_was_opened_before_the_session_was_read_stays_in_front() {
    let core = Bench::new("a").core;
    let session = SessionState {
        tabs: vec![tab('a', false), tab('b', true), tab('c', true)],
        active: 1,
        beside: Some(0),
        ..SessionState::default()
    };
    futures_block(core.save_session(session));
    let mut b = Bench::on(core, WIDE, |window, cx| {
        let mut ws = Workspace::reopening(window, cx);
        ws.open(screen('x'), window, cx);
        ws
    });
    b.settle(|ws| ws.tabs.len() == 4);
    assert_eq!((b.sides(), b.keyboard()), ("a'|b c x*".into(), "x".into()));
    b.press("ctrl-w");
    assert_eq!(b.sides(), "a'|b* c");
}

#[test]
fn a_page_that_is_opened_again_does_not_take_the_keyboard() {
    let core = Bench::new("a").core;
    let session = || SessionState {
        tabs: vec![tab('a', false), tab('b', true)],
        active: 0,
        beside: Some(1),
        ..SessionState::default()
    };
    let wants = |b: &mut Bench| {
        let page = b.page('b');
        b.cx.update_window(b.any, |_, window, cx| window.focus(&page.read(cx).focus.clone(), cx)).unwrap();
        b.draw();
        (b.sides(), b.keyboard())
    };
    let mut b = Bench::again(core.clone(), Some(session()));
    assert_eq!(wants(&mut b), ("a*|b'".into(), "a".into()), "its text is there now");
    assert_eq!(wants(&mut b), ("a*|b'".into(), "a".into()));
    // Somebody goes there.
    b.press("tab tab tab");
    assert_eq!((b.sides(), b.keyboard()), ("a'|b*".into(), "b+".into()));
    b.press("f6");
    assert_eq!(wants(&mut b), ("a'|b*".into(), "b".into()));

    // After a while it has a reason.
    let mut b = Bench::again(core, Some(session()));
    b.cx.executor().advance_clock(Duration::from_secs(11));
    b.draw();
    assert_eq!(wants(&mut b), ("a'|b*".into(), "b".into()));
}

#[test]
fn a_finished_reply_is_seen_on_either_side() {
    use cb_types::{CoreEvent, DialogueEvent, TurnStatus, Working};
    let mut b = Bench::new("aw");
    b.press("ctrl-alt-right");
    b.press("f6");
    let Screen::Dialogue { id: Some(dialogue) } = screen('w') else { unreachable!() };
    let ended = |b: &mut Bench| {
        let turn = cb_types::TurnId::new();
        let hub = b.cx.update(|cx| cb_ui_kit::events::hub(cx));
        let now = Working { elapsed_ms: 60_000, ..Working::default() };
        let events = [
            DialogueEvent::Working { dialogue, turn, now },
            DialogueEvent::TurnFinished { dialogue, turn, status: TurnStatus::Complete, metrics: None },
        ];
        for ev in events {
            b.cx.update(|cx| hub.update(cx, |_, cx| cx.emit(CoreEvent::Dialogue(ev))));
        }
        b.draw();
        b.with(|ws, _, _| ws.told().is_some())
    };
    assert_eq!(b.sides(), "a*|w'");
    assert!(!ended(&mut b), "it is in sight");
    b.resize(700.);
    assert!(ended(&mut b), "it is open, but nobody sees it");
}

/// Small numbers that look random and are the same every time.
struct Dice(u64);
impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % sides
    }
}

#[test]
fn whatever_is_done_the_sides_are_in_order() {
    for seed in 1..=3 {
        let mut dice = Dice(seed);
        let mut b = Bench::new("abc");
        let mut open: Vec<char> = "abc".chars().collect();
        for step in 0..150 {
            let was = b.sides();
            let name = (b'a' + dice.roll(8) as u8) as char;
            let is_open = open.contains(&name);
            let ix = b.with(|ws, _, _| ws.tabs.iter().position(|t| t.screen == screen(name)));
            let what = match dice.roll(13) {
                0 | 1 => {
                    b.open(name);
                    if !is_open {
                        open.push(name);
                    }
                    format!("open {name}")
                }
                2 => {
                    b.with(|ws, window, cx| ws.open_beside(screen(name), window, cx));
                    if !is_open {
                        open.push(name);
                    }
                    format!("{name} beside")
                }
                3 => {
                    if let Some(ix) = ix {
                        b.with(|ws, window, cx| ws.close_tab(ix, window, cx));
                        open.retain(|n| *n != name);
                    }
                    format!("close {name}")
                }
                4 => {
                    if let Some(ix) = ix {
                        b.with(|ws, window, cx| ws.activate(ix, window, cx));
                    }
                    format!("activate {name}")
                }
                5 | 6 => {
                    let right = dice.roll(2) == 1;
                    if let Some(ix) = ix {
                        b.with(|ws, window, cx| ws.show_on_side(ws.tabs[ix].id(), right, window, cx));
                    }
                    format!("{name} to the side {right}")
                }
                7 | 8 => {
                    let to = point(px(dice.roll(1500) as f32), px(dice.roll(920) as f32));
                    let to = if dice.roll(2) == 0 { point(to.x, px(20.)) } else { to };
                    if is_open {
                        b.drag_tab(name, to);
                    }
                    format!("drag {name} to {to:?}")
                }
                9 => {
                    let width = [500., 735., 760., 1000., 1300., 1440., 2000.][dice.roll(7)];
                    b.resize(width);
                    format!("{width} wide")
                }
                10 => {
                    b.with(|ws, window, cx| ws.show_one_page(window, cx));
                    "one page".into()
                }
                11 => {
                    let at = point(px(250. + dice.roll(1200) as f32), px(60. + dice.roll(700) as f32));
                    b.click(at);
                    format!("click at {at:?}")
                }
                _ => {
                    let key = ["f6", "ctrl-tab", "ctrl-shift-tab", "ctrl-alt-right", "ctrl-alt-left"][dice.roll(5)];
                    b.press(key);
                    key.into()
                }
            };
            let what = format!("{seed}.{step} {was}, {what}");
            b.check(&what);
            let sides = b.sides();
            let mut now: Vec<char> = sides.chars().filter(char::is_ascii_lowercase).collect();
            now.sort_unstable();
            open.sort_unstable();
            assert_eq!(now, open, "{what}: {sides}: no tab is lost");
            let in_use = sides.split(['|', ' ']).find_map(|t| t.strip_suffix('*')).unwrap_or_default().to_owned();
            let keyboard = b.keyboard();
            assert!(
                keyboard.trim_end_matches('+') == in_use || keyboard.is_empty(),
                "{what}: {sides}: the keyboard is in {keyboard}"
            );
        }
    }
}
