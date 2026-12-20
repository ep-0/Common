//! What scrolls: the bar at the right edge of a page or a list, and scrolling with the middle button of the mouse the way
//! Windows programs do it. A press shows a sign under the pointer; the further the pointer is from it, the faster it goes.
//! Held down, it ends with the button; after a click it goes on until the next click, a key or the wheel.
//!
//! Everything that scrolls goes through [`scrolls`] (an ordinary scrolling `div`) or [`around`] (anything else with a
//! scroll handle), so that all of it has both.

use std::time::{Duration, Instant};

use gpui_kit::assets::IconName;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarHandle, ScrollbarMode};
use gpui_kit::{
    AnyElement, App, Bounds, CursorStyle, Div, ElementId, Entity, InteractiveElement as _, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Overflow, ParentElement as _, Pixels, Point, RenderOnce, ScrollEvent,
    ScrollHandle, Size, Stateful, StatefulInteractiveElement as _, Styled as _, Subscription, Window, anchored, canvas, deferred,
    div, point,
};

use crate::shell;
use crate::theme::{c, colors, px};

/// The bar ends this far from the corners of the page, which are round.
const CORNER: f32 = 4.;
/// Nothing moves while the pointer is nearer than this to where it was pressed.
const STILL: f32 = 12.;
/// Pixels in a second at most: it can still be seen that it is text.
const FASTEST: f32 = 9000.;
/// The sign where the button was pressed.
const SIGN: f32 = 30.;

/// `area` scrolls up and down, with a bar and with the middle button. Where it is and how large goes to what is put around
/// it; its padding, ground and border stay its own. It needs an id.
pub fn scrolls(area: Stateful<Div>) -> Scrolls {
    Scrolls { area, handle: None }
}

#[derive(IntoElement)]
pub struct Scrolls {
    area: Stateful<Div>,
    handle: Option<ScrollHandle>,
}

impl Scrolls {
    /// For a page that has to know where it is, or goes to places by itself.
    pub fn tracked(mut self, handle: &ScrollHandle) -> Self {
        self.handle = Some(handle.clone());
        self
    }
}

impl RenderOnce for Scrolls {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = self.area.interactivity().element_id.clone().expect("what scrolls has an id");
        let handle = self.handle.unwrap_or_else(|| {
            let kept = window.use_keyed_state((id.clone(), "scroll"), cx, |_, _| ScrollHandle::new());
            kept.read(cx).clone()
        });
        let outside = outside_of(&mut self.area);
        let area = self.area.flex_grow(1.).min_h_0().overflow_y_scroll().track_scroll(&handle);
        around(id, &handle, outside.child(area))
    }
}

/// What takes the place of `area` beside its neighbours, for it to fill.
fn outside_of(area: &mut Stateful<Div>) -> Div {
    let mut outside = div().flex().flex_col();
    let (from, to) = (area.style(), outside.style());
    to.position = from.position.take();
    to.inset = std::mem::take(&mut from.inset);
    to.margin = std::mem::take(&mut from.margin);
    to.size = std::mem::take(&mut from.size);
    to.min_size = std::mem::take(&mut from.min_size);
    to.max_size = std::mem::take(&mut from.max_size);
    to.flex_grow = from.flex_grow.take();
    to.flex_shrink = from.flex_shrink.take();
    to.flex_basis = from.flex_basis.take();
    to.align_self = from.align_self.take();
    // It gives way to its neighbours, as what scrolls does.
    to.overflow.y = Some(Overflow::Hidden);
    outside
}

/// `page` holds something that scrolls by `handle` and fills it, but for its padding at the top. It gets the bar and the
/// middle button.
pub fn around<H: ScrollbarHandle + Clone>(id: impl Into<ElementId>, handle: &H, page: Div) -> Around<H> {
    Around { id: id.into(), handle: handle.clone(), page, free: Pixels::ZERO, shy: false }
}

#[derive(IntoElement)]
pub struct Around<H: ScrollbarHandle + Clone> {
    id: ElementId,
    handle: H,
    page: Div,
    free: Pixels,
    shy: bool,
}

impl<H: ScrollbarHandle + Clone> Around<H> {
    /// This much of the page stays free above what scrolls. The bar is as long as the page all the same.
    pub fn free(mut self, above: Pixels) -> Self {
        self.free = above;
        self
    }

    /// The bar is only there while something moves.
    pub fn shy(mut self, shy: bool) -> Self {
        self.shy = shy;
        self
    }
}

impl<H: ScrollbarHandle + Clone> RenderOnce for Around<H> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let panning = window.use_keyed_state((self.id.clone(), "middle-button"), cx, |_, _| None::<Pan>);
        let sign = go_on(&panning, &self.handle, window, cx);
        let corner = px(CORNER);
        let bar = Scrollbar::vertical(&Shorter { handle: self.handle.clone(), by: corner * 2. - self.free })
            .id((self.id, "bar"))
            .viewport_from_layout();
        let bar = if self.shy { bar.mode(ScrollbarMode::Scrolling) } else { bar };
        let (begins, clicked, handle) = (panning.clone(), panning, self.handle);
        self.page
            .on_mouse_down(MouseButton::Middle, move |e, window, cx| {
                // What fits is left to what is around it.
                if room(&handle) >= gpui_kit::px(1.) {
                    begin(&begins, e.position, window, cx);
                    cx.stop_propagation();
                }
            })
            // Does not come here when it opened a link.
            .on_mouse_up(MouseButton::Middle, move |_, _, cx| {
                clicked.update(cx, |pan, cx| {
                    if let Some(pan) = pan.as_mut().filter(|pan| !pan.went) {
                        pan.held = false;
                        cx.notify();
                    }
                });
            })
            .child(div().absolute().top(corner).bottom(corner).left_0().right_0().child(bar))
            .children(sign)
    }
}

/// A handle for a bar that is this much shorter than what scrolls, or longer.
#[derive(Clone)]
struct Shorter<H> {
    handle: H,
    by: Pixels,
}

impl<H: ScrollbarHandle> ScrollbarHandle for Shorter<H> {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.handle.viewport_bounds()
    }
    fn offset(&self) -> Point<Pixels> {
        self.handle.offset()
    }
    fn set_offset(&self, offset: Point<Pixels>) {
        self.handle.set_offset(offset);
    }
    fn content_size(&self) -> Size<Pixels> {
        let mut size = self.handle.content_size();
        size.height -= self.by;
        size
    }
    fn start_drag(&self) {
        self.handle.start_drag();
    }
    fn end_drag(&self) {
        self.handle.end_drag();
    }
}

/// How far it can be scrolled.
fn room(handle: &impl ScrollbarHandle) -> Pixels {
    handle.content_size().height - handle.viewport_bounds().size.height
}

/// Scrolling with the middle button, while it goes on.
struct Pan {
    from: Point<Pixels>,
    pointer: Point<Pixels>,
    /// The button is still down.
    held: bool,
    /// The pointer left the place where nothing moves.
    went: bool,
    /// Less than a pixel: too little to move by.
    rest: f32,
    /// When it last moved.
    last: Option<Instant>,
    /// It moves with the next frame.
    due: bool,
    /// The window was the one in use.
    in_front: bool,
    _keys: Subscription,
}

fn begin(panning: &Entity<Option<Pan>>, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    let (this, here) = (panning.downgrade(), window.window_handle());
    let keys = cx.intercept_keystrokes(move |ev, window, cx| {
        if window.window_handle() != here {
            return;
        }
        let ended = this.update(cx, end).unwrap_or(false);
        // Any other key does what it does.
        if ended && ev.keystroke.key == "escape" {
            cx.stop_propagation();
        }
    });
    let pan = Pan {
        from: at,
        pointer: at,
        held: true,
        went: false,
        rest: 0.,
        last: None,
        due: false,
        in_front: window.is_window_active(),
        _keys: keys,
    };
    panning.update(cx, |p, cx| {
        *p = Some(pan);
        cx.notify();
    });
}

/// Whether there was anything to end.
fn end(pan: &mut Option<Pan>, cx: &mut gpui_kit::Context<Option<Pan>>) -> bool {
    let was = pan.take().is_some();
    if was {
        cx.notify();
    }
    was
}

/// Pixels in a second, for a pointer this far from where it began: slow enough to read by at first, then faster and faster.
fn speed(away: f32) -> f32 {
    if away.abs() <= STILL {
        return 0.;
    }
    (away.signum() * away.abs().powf(2.2) * 0.008).clamp(-FASTEST, FASTEST)
}

/// Whether there is anything left in the direction of this speed.
fn can_go(handle: &impl ScrollbarHandle, speed: f32) -> bool {
    let offset = handle.offset().y;
    if speed < 0. { offset < Pixels::ZERO } else { -offset < room(handle) }
}

/// Sees to it that the page moves with the next frame. What is drawn over the window meanwhile, if it goes on.
fn go_on<H: ScrollbarHandle + Clone>(
    panning: &Entity<Option<Pan>>,
    handle: &H,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let pan = panning.read(cx).as_ref()?;
    if pan.in_front && !window.is_window_active() {
        panning.update(cx, |pan, _| *pan = None);
        return None;
    }
    let speed = pan.speed();
    let moves = speed != 0. && can_go(handle, speed);
    let begins = panning.update(cx, |pan, _| {
        let pan = pan.as_mut().expect("read above");
        if !moves {
            (pan.last, pan.rest) = (None, 0.);
            return false;
        }
        pan.last.get_or_insert_with(Instant::now);
        !std::mem::replace(&mut pan.due, true)
    });
    if begins {
        // Between two frames, as the wheel does it: a page that goes to places by itself sees where it is when it is drawn.
        let (this, handle) = (panning.downgrade(), handle.clone());
        window.on_next_frame(move |_, cx| {
            this.update(cx, |pan, cx| {
                if let Some(pan) = pan {
                    pan.step(&handle);
                    cx.notify();
                }
            })
            .ok();
        });
    }
    let pan = panning.read(cx).as_ref()?;
    let ways = [(can_go(handle, -1.), speed < 0.), (can_go(handle, 1.), speed > 0.)];
    Some(sign(panning, pan, ways, window))
}

impl Pan {
    fn speed(&self) -> f32 {
        speed(f32::from(self.pointer.y - self.from.y))
    }

    /// Moves by what has become due since the last time.
    fn step(&mut self, handle: &impl ScrollbarHandle) {
        self.due = false;
        let now = Instant::now();
        // After a frame that took long it goes on from there instead of jumping.
        let since = self.last.replace(now).map_or(Duration::ZERO, |last| now - last).min(Duration::from_millis(50));
        let way = self.rest + self.speed() * since.as_secs_f32();
        self.rest = way.fract();
        // Whole pixels: letters stay sharp, and a page that keeps its end in sight sees that it was left.
        let (by, offset) = (gpui_kit::px(way.trunc()), handle.offset());
        if by != Pixels::ZERO {
            handle.set_offset(point(offset.x, (offset.y - by).clamp(-room(handle).max(Pixels::ZERO), Pixels::ZERO)));
        }
    }
}

/// The sign where it began, over everything else; under it nothing answers the mouse. For up and down: whether it can go
/// there, and whether it does.
fn sign(panning: &Entity<Option<Pan>>, pan: &Pan, ways: [(bool, bool); 2], window: &Window) -> AnyElement {
    let takes_all = pan.went || !pan.held;
    let colour = |(can, does): (bool, bool)| match (can, does) {
        (true, true) => colors::TEXT_STRONG,
        (true, false) => colors::TEXT_MUTED,
        (false, _) => colors::SCROLL,
    };
    let ground = div()
        .w(px(SIGN))
        .h(px(SIGN))
        .absolute()
        .left(pan.from.x - px(SIGN / 2.))
        .top(pan.from.y - px(SIGN / 2.))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(c(colors::POPOVER))
        .border_1()
        .border_color(c(colors::SCROLL))
        .shadow_md()
        .child(shell::icon(IconName::ChevronUp, 12., colour(ways[0])))
        .child(shell::icon(IconName::ChevronDown, 12., colour(ways[1])));
    let window_size = window.viewport_size();
    let over = div().relative().w(window_size.width).h(window_size.height);
    // While it may still be a click on a link, the link has to hear of it.
    let over = if takes_all { over.block_mouse_except_scroll() } else { over };
    let panning = panning.clone();
    let mouse = canvas(
        |_, _, _| (),
        move |_, (), window, _| {
            if takes_all {
                window.set_window_cursor_style(CursorStyle::ResizeUpDown);
            }
            listen(&panning, window);
        },
    );
    let over = over.child(mouse.absolute().size_full()).child(ground);
    deferred(anchored().position(Point::default()).child(over)).with_priority(usize::MAX / 2).into_any_element()
}

/// The mouse, before anything else hears of it.
fn listen(panning: &Entity<Option<Pan>>, window: &mut Window) {
    let pan = panning.clone();
    window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
        if !phase.capture() {
            return;
        }
        let mine = pan.update(cx, |p, cx| {
            let Some(pan) = p else { return false };
            if pan.held && e.pressed_button != Some(MouseButton::Middle) {
                // It was let go where it could not be seen.
                return !end(p, cx);
            }
            pan.pointer = e.position;
            pan.went |= speed(f32::from(e.position.y - pan.from.y)) != 0.;
            cx.notify();
            pan.went || !pan.held
        });
        if mine {
            cx.stop_propagation();
        }
    });
    let pan = panning.clone();
    window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
        if !phase.capture() || e.button != MouseButton::Middle {
            return;
        }
        let Some(went) = pan.read(cx).as_ref().filter(|pan| pan.held).map(|pan| pan.went) else { return };
        if went {
            pan.update(cx, end);
            return cx.stop_propagation();
        }
        // A click: it goes on, unless something else took the click for itself.
        let pan = pan.clone();
        window.defer(cx, move |_, cx| {
            pan.update(cx, |p, cx| p.as_ref().is_some_and(|pan| pan.held) && end(p, cx));
        });
    });
    let pan = panning.clone();
    window.on_mouse_event(move |_: &MouseDownEvent, phase, window, cx| {
        // The click that ends it does nothing else.
        if phase.capture() && pan.update(cx, end) {
            window.prevent_default();
            cx.stop_propagation();
        }
    });
    let pan = panning.clone();
    window.on_mouse_event(move |_: &ScrollEvent, phase, _, cx| {
        if phase.capture() {
            pan.update(cx, end);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_further_away_the_faster() {
        assert_eq!(speed(0.), 0.);
        assert_eq!(speed(STILL), 0.);
        assert_eq!(speed(-STILL), 0.);
        let at = |away| speed(away);
        assert!(at(20.) > 0. && at(20.) < 12., "one can read while it goes: {}", at(20.));
        assert!((150. ..300.).contains(&at(100.)), "{}", at(100.));
        assert!((1500. ..3500.).contains(&at(300.)), "{}", at(300.));
        assert_eq!(at(100_000.), FASTEST);
        for away in 1..600 {
            let away = away as f32;
            assert!(at(away + 1.) >= at(away));
            assert_eq!(at(-away), -at(away));
        }
    }
}
