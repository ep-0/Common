//! Where the pages are, and how one looks: its picture, and over it what is marked, found and selected.

use std::ops::Range;

use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors};
use gpui_kit::{
    AnyElement, Context, Hsla, InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ObjectFit, ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, img, rgb,
};

use super::{GAP, ReaderScreen, SIDE};

/// What stays free under the last page, for the bar that stands under selected words.
const BELOW: f32 = 56.;

/// Where the pages are, in pixels from the top left of all of them.
#[derive(Default)]
pub(super) struct Laid {
    /// Pixels to a point.
    pub k: f32,
    /// The room there was for them.
    pub room: f32,
    pub tops: Vec<f32>,
    /// Each page as large as it is drawn.
    pub sizes: Vec<(f32, f32)>,
    pub width: f32,
    pub height: f32,
}

impl Laid {
    pub fn new(k: f32, room: f32, sizes: &[(f32, f32)]) -> Self {
        let sizes: Vec<_> = sizes.iter().map(|(w, h)| (w * k, h * k)).collect();
        let mut height = GAP;
        let mut tops = Vec::with_capacity(sizes.len());
        for (_, h) in &sizes {
            tops.push(height);
            height += h + GAP;
        }
        let widest = sizes.iter().map(|(w, _)| *w).fold(0., f32::max);
        Laid { k, room, tops, sizes, width: room.max(widest + 2. * SIDE), height: height + BELOW }
    }

    pub fn left(&self, page: usize) -> f32 {
        (self.width - self.sizes[page].0) / 2.
    }

    /// The page at this height, or the one above if it is between two.
    pub fn page_at(&self, y: f32) -> usize {
        self.tops.partition_point(|top| *top <= y).saturating_sub(1)
    }

    /// The pages of which something is between these heights.
    pub fn pages_in(&self, from: f32, to: f32) -> Range<usize> {
        self.page_at(from)..self.tops.partition_point(|top| *top < to)
    }
}

impl ReaderScreen {
    /// Where a page begins, from the top left of all of them, and how many pixels a point is.
    pub fn where_is(&self, page: usize) -> (f32, f32, f32) {
        (self.laid.left(page), self.laid.tops[page], self.laid.k)
    }

    /// The pages, in a page of the window that is this wide at text size 1.
    pub(super) fn render_pages(&mut self, width: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.lay_out(width * cb_ui_kit::theme::scale());
        self.leave_soon(cx);
        let high = match f32::from(self.scroll.bounds().size.height) {
            h if h > 0. => h,
            _ => f32::from(window.viewport_size().height),
        };
        let y = -f32::from(self.scroll.offset().y);
        let in_sight = self.laid.pages_in(y, y + high);
        let near = self.laid.pages_in(y - high, y + 2. * high);
        self.read_texts(near.clone(), cx);
        self.draw(in_sight, near.clone(), window, cx);

        let pages: Vec<AnyElement> = near.map(|page| self.render_page(page, cx)).collect();
        let bar = self.render_words_bar(cx);
        let down = cx.listener(|this, e: &MouseDownEvent, window, cx| this.mouse_down(e, window, cx));
        let moved = cx.listener(|this, e: &MouseMoveEvent, window, cx| this.mouse_moved(e, window, cx));
        let content = div()
            .id("book-pages")
            .relative()
            .flex_none()
            .w(gpui_kit::px(self.laid.width))
            .h(gpui_kit::px(self.laid.height))
            .cursor_text()
            .on_mouse_down(MouseButton::Left, down)
            .on_mouse_move(moved)
            .on_mouse_up(MouseButton::Left, cx.listener(|this, e: &MouseUpEvent, _, cx| this.mouse_up(e, cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, e: &MouseUpEvent, _, cx| this.mouse_up(e, cx)))
            .children(pages)
            .children(bar);
        let scrolled = div().id("book-scrolls").size_full().overflow_scroll().track_scroll(&self.scroll).child(content);
        let around = div().relative().flex_1().min_h_0().child(scrolled);
        cb_ui_kit::around("book-around", &self.scroll, around).into_any_element()
    }

    fn render_page(&self, page: usize, cx: &mut Context<Self>) -> AnyElement {
        let raw = gpui_kit::px;
        let (w, h) = self.laid.sizes[page];
        let picture = self.pictures.of(page).map(|p| img(p).size_full().object_fit(ObjectFit::Fill));
        // A white page is too bright beside a dark one.
        let dark = !cb_ui_kit::theme::is_light();
        let dimmed = dark.then(|| div().absolute().inset_0().bg(gpui_kit::black().opacity(0.16)));
        let k = self.laid.k;
        let boxes = |range: Range<usize>, color: Hsla| {
            let found = self.texts.get(&page).map(|t| t.boxes(range)).unwrap_or_default();
            found.into_iter().map(move |[x0, y0, x1, y1]| {
                let at = div().absolute().left(raw(x0 * k)).top(raw((y0 - 1.) * k));
                at.w(raw((x1 - x0) * k)).h(raw((y1 - y0 + 2.) * k)).bg(color)
            })
        };
        let mut over: Vec<AnyElement> = Vec::new();
        for (ix, m) in self.marks.iter().enumerate().filter(|(_, m)| m.page as usize == page) {
            let id = m.id;
            let strong = if self.chosen == Some(id) { 0.55 } else { 0.36 };
            let color = Hsla::from(rgb(0xFFC93C)).opacity(strong);
            for (line, b) in boxes(m.start as usize..m.end as usize, color).enumerate() {
                if line > 0 {
                    over.push(b.into_any_element());
                    continue;
                }
                // The keyboard comes to a mark at its first line.
                let first = shell::pressable(b.id(("book-mark", ix)), Role::Button, format!("Marked: {}", m.words));
                over.push(first.on_click(cx.listener(move |this, _, _, cx| this.choose(id, cx))).into_any_element());
            }
        }
        for (range, here) in self.finding.iter().flat_map(|f| f.on_page(page)) {
            let color = Hsla::from(rgb(0xFF8A3C)).opacity(if here { 0.6 } else { 0.28 });
            over.extend(boxes(range, color).map(IntoElement::into_any_element));
        }
        if let Some(range) = self.selected_on(page) {
            over.extend(boxes(range, c(colors::BRAND).opacity(0.3)).map(IntoElement::into_any_element));
        }
        div()
            .id(("book-page", page))
            .role(Role::Document)
            .aria_label(SharedString::from(format!("Page {}", self.label(page))))
            .absolute()
            .left(raw(self.laid.left(page)))
            .top(raw(self.laid.tops[page]))
            .w(raw(w))
            .h(raw(h))
            .bg(gpui_kit::white())
            .children(picture)
            .children(dimmed)
            .children(over)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_stand_one_under_another() {
        let laid = Laid::new(2., 500., &[(100., 200.), (150., 100.), (100., 200.)]);
        assert_eq!(laid.tops, [12., 424., 636.]);
        assert_eq!((laid.left(0), laid.left(1), laid.width), (150., 100., 500.));
        assert_eq!((laid.page_at(0.), laid.page_at(420.), laid.page_at(424.), laid.page_at(9000.)), (0, 0, 1, 2));
        assert_eq!(laid.pages_in(0., 424.), 0..1);
        assert_eq!(laid.pages_in(430., 640.), 1..3);
    }
}
